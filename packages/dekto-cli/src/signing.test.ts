import { execFileSync } from "node:child_process";
import {
  chmodSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { infoPlist } from "./info-plist.js";
import { PackageError } from "./macos-bundle.js";
import { runProgramOutput } from "./package.js";
import {
  DEVELOPMENT,
  IDENTITIES,
  JANE,
  RUNTIME_DESCRIPTION,
  SHA1,
  TWIN,
} from "./package.test-helper.js";
import {
  authorityStep,
  chooseIdentity,
  describeStep,
  hasHardenedRuntime,
  isSignedAdHoc,
  listedIdentities,
  signingAuthority,
  signingRequest,
  signingSteps,
} from "./signing.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

const CONFIGURED = 'package.json "dekto".signing.identity';

test.each<[string | undefined, string | undefined, object]>([
  [undefined, undefined, { type: "ad hoc" }],
  ["-", undefined, { type: "ad hoc" }],
  // --sign - overrides a configured identity.
  ["-", JANE, { type: "ad hoc" }],
  [JANE, undefined, { type: "identity", identity: JANE, source: "--sign" }],
  [undefined, JANE, { type: "identity", identity: JANE, source: CONFIGURED }],
  // The flag wins over the configuration.
  [
    SHA1.jane,
    TWIN,
    { type: "identity", identity: SHA1.jane, source: "--sign" },
  ],
])("--sign %j with %j configured is %j", (flag, configured, expected) => {
  expect(signingRequest(flag, configured)).toEqual(expected);
});

test("lists one identity per SHA-1 from security's output and skips every other line", () => {
  expect(listedIdentities(IDENTITIES)).toEqual([
    { name: JANE, sha1: SHA1.jane },
    { name: DEVELOPMENT, sha1: SHA1.development },
    { name: TWIN, sha1: SHA1.twinA },
    { name: TWIN, sha1: SHA1.twinB },
  ]);
  // The same certificate in two keychains is one identity; a SHA-1 in lowercase is
  // read in uppercase; a name may hold quotes.
  const output = [
    "",
    "Policy: Code Signing",
    "  Matching identities",
    `  1) ${SHA1.jane} "${JANE}"`,
    `  2) ${SHA1.jane} "${JANE}"`,
    `  3) ${SHA1.twinA.toLowerCase()} "Developer ID Application: "Q" Co (QQ)"`,
    // An identity with a status after its name is not valid: skipped.
    `  4) ${SHA1.twinB} "Developer ID Application: Old (OLD)" (CSSMERR_TP_CERT_EXPIRED)`,
    `  5) ${SHA1.development.slice(1)} "Short SHA-1"`,
    `  6) ${SHA1.development} Unquoted`,
    "garbage ) 1A2B",
    "     3 valid identities found",
    "",
  ].join("\n");
  expect(listedIdentities(output)).toEqual([
    { name: JANE, sha1: SHA1.jane },
    { name: 'Developer ID Application: "Q" Co (QQ)', sha1: SHA1.twinA },
  ]);
  expect(listedIdentities("")).toEqual([]);
  expect(listedIdentities("     0 valid identities found\n")).toEqual([]);
});

const LISTED = listedIdentities(IDENTITIES);

test.each([
  ["its full name", JANE],
  ["its SHA-1", SHA1.jane],
  ["its SHA-1 in lowercase", SHA1.jane.toLowerCase()],
])("a Developer ID identity is chosen by %s", (_, identity) => {
  expect(chooseIdentity(LISTED, { identity, source: "--sign" })).toEqual({
    name: JANE,
    sha1: SHA1.jane,
  });
});

test("a SHA-1 chooses one of two identities listed by the same name", () => {
  expect(
    chooseIdentity(LISTED, { identity: SHA1.twinB, source: CONFIGURED }),
  ).toEqual({ name: TWIN, sha1: SHA1.twinB });
});

test.each<[string, string, string]>([
  [
    "a name not listed",
    "Developer ID Application: Someone Else (ZZZZZ99999)",
    '--sign "Developer ID Application: Someone Else (ZZZZZ99999)" names no valid code-signing identity in the keychain; security find-identity -v -p codesigning lists the valid ones: give a Developer ID Application identity\'s full name, in quotes, or its SHA-1',
  ],
  [
    "part of a listed name",
    "Developer ID Application: Jane Doe",
    '--sign "Developer ID Application: Jane Doe" names no valid code-signing identity in the keychain; security find-identity -v -p codesigning lists the valid ones: give a Developer ID Application identity\'s full name, in quotes, or its SHA-1',
  ],
  [
    "a name in another case",
    JANE.toLowerCase(),
    `--sign ${JSON.stringify(JANE.toLowerCase())} names no valid code-signing identity in the keychain; security find-identity -v -p codesigning lists the valid ones: give a Developer ID Application identity's full name, in quotes, or its SHA-1`,
  ],
  [
    "a SHA-1 not listed",
    "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF",
    '--sign "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF" names no valid code-signing identity in the keychain; security find-identity -v -p codesigning lists the valid ones: give a Developer ID Application identity\'s full name, in quotes, or its SHA-1',
  ],
  [
    "a name listed twice",
    TWIN,
    `--sign ${JSON.stringify(TWIN)} names 2 valid code-signing identities in the keychain (${SHA1.twinA}, ${SHA1.twinB}); give the SHA-1 of the one to sign with, as security find-identity -v -p codesigning lists it`,
  ],
  [
    "the name of an identity that is not a Developer ID Application one",
    DEVELOPMENT,
    `--sign ${JSON.stringify(DEVELOPMENT)} is ${JSON.stringify(DEVELOPMENT)}, not a Developer ID Application identity, which an app needs to be handed out and notarized; to sign for this Mac only, leave the identity out (ad hoc is the default) or pass --sign -`,
  ],
  [
    "the SHA-1 of an identity that is not a Developer ID Application one",
    SHA1.development,
    `--sign "${SHA1.development}" is ${JSON.stringify(DEVELOPMENT)}, not a Developer ID Application identity, which an app needs to be handed out and notarized; to sign for this Mac only, leave the identity out (ad hoc is the default) or pass --sign -`,
  ],
])("%s is refused by name", (_, identity, message) => {
  expect(() => chooseIdentity(LISTED, { identity, source: "--sign" })).toThrow(
    new PackageError(message),
  );
});

test("a configured identity is named as the configuration in a refusal, and nothing listed refuses every identity", () => {
  expect(() =>
    chooseIdentity([], { identity: JANE, source: CONFIGURED }),
  ).toThrow(
    new PackageError(
      `${CONFIGURED} ${JSON.stringify(JANE)} names no valid code-signing identity in the keychain; security find-identity -v -p codesigning lists the valid ones: give a Developer ID Application identity's full name, in quotes, or its SHA-1`,
    ),
  );
});

test("signs ad hoc, or by SHA-1 with the hardened runtime and a timestamp, then verifies", () => {
  expect(signingSteps("/d/Notes.app", "Notes.app", undefined)).toEqual([
    {
      program: "codesign",
      args: ["--force", "--sign", "-", "/d/Notes.app"],
      flags: "--force --sign -",
      subject: "Notes.app",
    },
    {
      program: "codesign",
      args: ["--verify", "--strict", "/d/Notes.app"],
      flags: "--verify --strict",
      subject: "Notes.app",
    },
  ]);
  expect(
    signingSteps("/d/Notes.app", "Notes.app", { name: JANE, sha1: SHA1.jane }),
  ).toEqual([
    {
      program: "codesign",
      args: [
        "--force",
        "--sign",
        SHA1.jane,
        "--options",
        "runtime",
        "--timestamp",
        "/d/Notes.app",
      ],
      flags: `--force --sign ${SHA1.jane} --options runtime --timestamp`,
      subject: "Notes.app",
    },
    {
      program: "codesign",
      args: ["--verify", "--strict", "/d/Notes.app"],
      flags: "--verify --strict",
      subject: "Notes.app",
    },
  ]);
  expect(describeStep("/d/Notes.app", "Notes.app")).toEqual({
    program: "codesign",
    args: ["-dv", "/d/Notes.app"],
    flags: "-dv",
    subject: "Notes.app",
  });
});

test.each<[string, string, boolean]>([
  ["a Developer ID signature with the runtime", RUNTIME_DESCRIPTION, true],
  [
    "an ad-hoc signature with the runtime",
    "CodeDirectory v=20500 size=363 flags=0x10002(adhoc,runtime) hashes=5+2 location=embedded\n",
    true,
  ],
  [
    "a signature without it",
    "CodeDirectory v=20400 size=355 flags=0x2(adhoc) hashes=5+2 location=embedded\nRuntime Version=26.5.0\n",
    false,
  ],
  [
    "a Developer ID signature without it",
    RUNTIME_DESCRIPTION.replace("flags=0x10000(runtime)", "flags=0x0(none)"),
    false,
  ],
  [
    "the word without the bit",
    "CodeDirectory v=20500 size=363 flags=0x2(adhoc,runtime) hashes=5+2\n",
    false,
  ],
  [
    "no CodeDirectory line, only a runtime version",
    "Runtime Version=26.5.0\n",
    false,
  ],
  [
    "a CodeDirectory line without flags",
    "CodeDirectory v=20500 size=363\n",
    false,
  ],
  [
    "two CodeDirectory lines, one without it",
    "CodeDirectory v=20500 flags=0x10000(runtime) hashes=1\nCodeDirectory v=20500 flags=0x0(none) hashes=1\n",
    false,
  ],
  ["nothing", "", false],
])("the hardened runtime flag is read from %s", (_, description, expected) => {
  expect(hasHardenedRuntime(description)).toBe(expected);
});

test("the real codesign -dv, through the real runner, shows the runtime flag only when it was signed with it", ({
  skip,
}) => {
  skip(process.platform !== "darwin", "codesign is macOS only");
  // Ad hoc only: no identity, no keychain, no timestamp server.
  const directory = realpathSync(temporaryDirectory());
  const app = join(directory, "Notes.app");
  mkdirSync(join(app, "Contents/MacOS"), { recursive: true });
  writeFileSync(
    join(app, "Contents/Info.plist"),
    infoPlist({
      identifier: "com.example.notes",
      name: "Notes",
      version: "1.0",
      build: "1",
      minimumSystemVersion: "11.0",
    }),
  );
  const executable = join(app, "Contents/MacOS/Notes");
  writeFileSync(executable, readFileSync("/bin/ls"));
  chmodSync(executable, 0o755);
  const { program, args } = describeStep(app, "Notes.app");
  const sign = (options: readonly string[]) =>
    execFileSync("codesign", ["--force", "--sign", "-", ...options, app], {
      stdio: "pipe",
    });
  sign(["--options", "runtime"]);
  const hardened = runProgramOutput(program, args);
  expect(hardened.stdout).toBe("");
  expect(hardened.stderr).toMatch(/^CodeDirectory .*flags=0x1\d{4}\(/m);
  expect(hasHardenedRuntime(hardened.stderr)).toBe(true);
  sign([]);
  const plain = runProgramOutput(program, args).stderr;
  expect(plain).toContain("Signature=adhoc");
  expect(hasHardenedRuntime(plain)).toBe(false);
  // A failure is thrown with codesign's stderr, as Run's failures are.
  expect(() =>
    runProgramOutput(program, [...args.slice(0, -1), join(directory, "none")]),
  ).toThrow(
    expect.objectContaining({
      stderr: expect.stringContaining("No such file"),
    }),
  );
});

test.each<[string, string, boolean]>([
  [
    "an ad-hoc signature",
    "CodeDirectory v=20400 size=323 flags=0x2(adhoc) hashes=3+3 location=embedded\n",
    true,
  ],
  [
    "an ad-hoc signature with the runtime",
    "CodeDirectory v=20500 size=363 flags=0x10002(adhoc,runtime) hashes=5+2 location=embedded\n",
    true,
  ],
  ["a Developer ID signature with the runtime", RUNTIME_DESCRIPTION, false],
  [
    "the word without the bit",
    "CodeDirectory v=20500 flags=0x10000(adhoc,runtime) hashes=1\n",
    false,
  ],
  [
    "two CodeDirectory lines, one with the bit",
    "CodeDirectory v=20500 flags=0x10000(runtime) hashes=1\nCodeDirectory v=20500 flags=0x2(adhoc) hashes=1\n",
    true,
  ],
  ["only a Signature=adhoc line", "Signature=adhoc\n", false],
  ["nothing", "", false],
])("the ad-hoc flag is read from %s", (_, description, expected) => {
  expect(isSignedAdHoc(description)).toBe(expected);
});

test.each<[string, string, string | null]>([
  [
    "the first of its Authority lines, the certificate that signed",
    `${RUNTIME_DESCRIPTION}Authority=Developer ID Application: Jane Doe (ABCDE12345)\nAuthority=Developer ID Certification Authority\nAuthority=Apple Root CA\n`,
    "Developer ID Application: Jane Doe (ABCDE12345)",
  ],
  [
    "an Apple Development certificate",
    "Authority=Apple Development: jane@example.com (VWXYZ67890)\nAuthority=Apple Root CA\n",
    "Apple Development: jane@example.com (VWXYZ67890)",
  ],
  [
    "a description without one, as codesign -dv prints",
    RUNTIME_DESCRIPTION,
    null,
  ],
  [
    "a line that only contains the word",
    "x Authority=Developer ID Application: y\n",
    null,
  ],
])("the signing authority is %s", (_, description, expected) => {
  expect(signingAuthority(description)).toBe(expected);
});

test("the real codesign -dvv of an ad-hoc app shows the ad-hoc flag and no authority", ({
  skip,
}) => {
  skip(process.platform !== "darwin", "codesign is macOS only");
  const directory = realpathSync(temporaryDirectory());
  const app = join(directory, "Notes.app");
  mkdirSync(join(app, "Contents/MacOS"), { recursive: true });
  const executable = join(app, "Contents/MacOS/Notes");
  writeFileSync(executable, readFileSync("/bin/ls"));
  chmodSync(executable, 0o755);
  execFileSync(
    "codesign",
    ["--force", "--sign", "-", "--options", "runtime", app],
    {
      stdio: "pipe",
    },
  );
  const { program, args } = authorityStep(app, "Notes.app");
  expect([program, ...args]).toEqual(["codesign", "-dvv", app]);
  const { stderr } = runProgramOutput(program, args);
  expect(isSignedAdHoc(stderr)).toBe(true);
  expect(hasHardenedRuntime(stderr)).toBe(true);
  expect(signingAuthority(stderr)).toBeNull();
});
