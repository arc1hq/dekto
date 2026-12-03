import type { ToolStep } from "./icon.js";
import { PackageError } from "./macos-bundle.js";

// Who signs a packaged app, and how: ad hoc by default, or a Developer ID Application
// identity from the keychain with the hardened runtime. The keychain is only ever read by
// `security find-identity`, which lists identities and never their keys.

/** The start of every Developer ID Application identity's name. */
export const DEVELOPER_ID_PREFIX = "Developer ID Application: ";

/** `--sign -`: codesign's name for ad hoc, which overrides a configured identity. */
export const AD_HOC = "-";

/** The code signature flag of the hardened runtime, `CS_RUNTIME` in `cs_blobs.h`. */
const RUNTIME_FLAG = 0x10000;

/** The code signature flag of an ad-hoc signature, `CS_ADHOC` in `cs_blobs.h`. */
const AD_HOC_FLAG = 0x2;

/** What the developer asked to sign with, before the keychain is asked. */
export type SigningRequest =
  | { readonly type: "ad hoc" }
  | {
      readonly type: "identity";
      /** As given: a full identity name or a SHA-1. */
      readonly identity: string;
      /** Where it was given, for messages. */
      readonly source: string;
    };

/**
 * `--sign` wins over `"dekto".signing.identity`; `--sign -` is ad hoc even when an
 * identity is configured, and with neither the app is signed ad hoc.
 */
export function signingRequest(
  flag: string | undefined,
  configured: string | undefined,
): SigningRequest {
  if (flag === AD_HOC) return { type: "ad hoc" };
  if (flag !== undefined)
    return { type: "identity", identity: flag, source: "--sign" };
  if (configured !== undefined)
    return {
      type: "identity",
      identity: configured,
      source: 'package.json "dekto".signing.identity',
    };
  return { type: "ad hoc" };
}

/** One valid code-signing identity in the keychain. */
export interface SigningIdentity {
  /** The certificate's name, such as `Developer ID Application: Jane Doe (ABCDE12345)`. */
  readonly name: string;
  /** The certificate's SHA-1, 40 uppercase hex digits. */
  readonly sha1: string;
}

/** The run that lists the keychain's valid code-signing identities. */
export const FIND_IDENTITY: ToolStep = {
  program: "security",
  args: ["find-identity", "-v", "-p", "codesigning"],
  flags: "find-identity -v -p codesigning",
  subject: "the keychain's code-signing identities",
};

/** One identity line: `  1) <SHA-1> "<name>"`, with nothing after the closing quote. */
const IDENTITY_LINE = /^\s*\d+\)\s+([0-9A-Fa-f]{40})\s+"(.*)"\s*$/;

/**
 * The identities `security find-identity -v -p codesigning` printed, one per SHA-1. Any
 * other line, such as the count at the end or an identity with a status after its name,
 * is skipped.
 */
export function listedIdentities(output: string): SigningIdentity[] {
  const bySha1 = new Map<string, string>();
  for (const line of output.split("\n")) {
    const match = IDENTITY_LINE.exec(line);
    const [, sha1, name] = match ?? [];
    if (sha1 !== undefined && name !== undefined)
      bySha1.set(sha1.toUpperCase(), name);
  }
  return [...bySha1].map(([sha1, name]) => ({ name, sha1 }));
}

/**
 * The one listed identity `request` names, by its full name or its SHA-1 (any case),
 * refused unless exactly one does and it is a Developer ID Application identity.
 */
export function chooseIdentity(
  listed: readonly SigningIdentity[],
  { identity, source }: { readonly identity: string; readonly source: string },
): SigningIdentity {
  const named = `${source} ${JSON.stringify(identity)}`;
  const sha1 = /^[0-9A-Fa-f]{40}$/.test(identity)
    ? identity.toUpperCase()
    : null;
  const matches = listed.filter((listedIdentity) =>
    sha1 === null
      ? listedIdentity.name === identity
      : listedIdentity.sha1 === sha1,
  );
  const [only, second] = matches;
  if (only === undefined)
    throw new PackageError(
      `${named} names no valid code-signing identity in the keychain; security find-identity -v -p codesigning lists the valid ones: give a Developer ID Application identity's full name, in quotes, or its SHA-1`,
    );
  if (second !== undefined)
    throw new PackageError(
      `${named} names ${matches.length} valid code-signing identities in the keychain (${matches.map((match) => match.sha1).join(", ")}); give the SHA-1 of the one to sign with, as security find-identity -v -p codesigning lists it`,
    );
  if (!only.name.startsWith(DEVELOPER_ID_PREFIX))
    throw new PackageError(
      `${named} is ${JSON.stringify(only.name)}, not a Developer ID Application identity, which an app needs to be handed out and notarized; to sign for this Mac only, leave the identity out (ad hoc is the default) or pass --sign -`,
    );
  return only;
}

/**
 * The codesign runs that sign `app` and verify it: ad hoc without `identity`, else with
 * the identity's SHA-1, the hardened runtime and a secure timestamp, which contacts
 * Apple's timestamp server.
 */
export function signingSteps(
  app: string,
  subject: string,
  identity: SigningIdentity | undefined,
): ToolStep[] {
  const sign =
    identity === undefined
      ? ["--force", "--sign", AD_HOC]
      : [
          "--force",
          "--sign",
          identity.sha1,
          "--options",
          "runtime",
          "--timestamp",
        ];
  return [sign, ["--verify", "--strict"]].map((flags) => ({
    program: "codesign",
    args: [...flags, app],
    flags: flags.join(" "),
    subject,
  }));
}

/** The codesign run that describes `app`'s signature, on its stderr. */
export function describeStep(app: string, subject: string): ToolStep {
  return { program: "codesign", args: ["-dv", app], flags: "-dv", subject };
}

/**
 * The flags each `CodeDirectory` line of a `codesign -dv` description states, as in
 * `flags=0x10000(runtime)`; `null` for a line that states none.
 */
function codeDirectoryFlags(description: string): (number | null)[] {
  return description
    .split("\n")
    .filter((line) => line.startsWith("CodeDirectory "))
    .map((line) => {
      const hex = /\sflags=0x([0-9A-Fa-f]+)\(/.exec(line)?.[1];
      return hex === undefined ? null : Number.parseInt(hex, 16);
    });
}

/**
 * Whether the signature `codesign -dv` described (its stderr) has the hardened runtime:
 * it has a `CodeDirectory` line, and every one states flags with the runtime bit, as in
 * `flags=0x10000(runtime)`. A `Runtime Version=` line is not the flag.
 */
export function hasHardenedRuntime(description: string): boolean {
  const flags = codeDirectoryFlags(description);
  return (
    flags.length > 0 &&
    flags.every((bits) => bits !== null && (bits & RUNTIME_FLAG) !== 0)
  );
}

/**
 * Whether a `CodeDirectory` line of the signature `codesign -dv` described states the
 * ad-hoc bit, as in `flags=0x2(adhoc)`.
 */
export function isSignedAdHoc(description: string): boolean {
  return codeDirectoryFlags(description).some(
    (bits) => bits !== null && (bits & AD_HOC_FLAG) !== 0,
  );
}

/** The codesign run that describes `app`'s signature with its certificates, on stderr. */
export function authorityStep(app: string, subject: string): ToolStep {
  return { program: "codesign", args: ["-dvv", app], flags: "-dvv", subject };
}

/**
 * The name of the certificate that signed, from the first `Authority=` line of a
 * `codesign -dvv` description (the leaf; the lines after it are its issuers), or `null`
 * when there is none, as for an ad-hoc signature. `codesign -dv` prints no such line.
 */
export function signingAuthority(description: string): string | null {
  const line = description
    .split("\n")
    .find((text) => text.startsWith("Authority="));
  return line === undefined ? null : line.slice("Authority=".length).trim();
}
