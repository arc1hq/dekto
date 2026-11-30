import { parseArgs } from "node:util";
import { isBundleVersion, VERSION_RULE } from "./macos-bundle.js";

/** What `tansy --help` prints. */
export const HELP = `Usage: tansy <command> [options]

Commands
  dev [entry]           run the app and reload it on every save
  build [entry]         write a production update package
  keygen                make a key pair for signing updates
  publish <package>     sign a package into an update source
  package               make the app a macOS app, dist/<Name>.app
  notarize <app>        have Apple notarize a Developer ID signed app
  native init           make the app's own runner crate, for native modules

Run tansy <command> --help for its options.`;

/** What `tansy dev --help` prints. */
export const DEV_HELP = `Usage: tansy dev [entry] [options]

Bundles the app, opens it in a window and reloads it on every save.

  entry                 module to start from (default: "tansy".entry in
                        package.json, else src/index.tsx)

Options
  --title <text>        window title
  --width <points>      window width
  --height <points>     window height
  --min-width <points>  narrowest the window can be made
  --min-height <points> shortest the window can be made
  --titlebar <style>    standard, transparent or transparent:<points>
  --runner <path>       runner binary (also TANSY_RUNNER)
  --help                print this text

Defaults for entry, title, width, height, minWidth, minHeight and titlebar
come from the "tansy" object in the app's package.json.

Keys while it runs: r reloads, q quits (Ctrl-C too).`;

/** What `tansy build --help` prints. */
export const BUILD_HELP = `Usage: tansy build [entry] --sequence <n> [options]

Bundles the app for production and writes it, with the files of its assets
directory, as an unsigned update package: bundle.js, assets/ and
manifest.json. The source map goes beside the package, in <out>.map/.

  entry                 module to start from (default: "tansy".entry in
                        package.json, else src/index.tsx)

Options
  --sequence <n>        the update's number, 1 to 2^53 - 1; each published
                        update needs a higher one
  --out <dir>           where to write the package (default: dist/update
                        in the app); it must not exist or be empty
  --help                print this text

The app id comes from "tansy".app in the app's package.json.`;

/** What `tansy keygen --help` prints. */
export const KEYGEN_HELP = `Usage: tansy keygen --out <file>

Makes an Ed25519 key pair for signing updates. Writes the private key to
<file>, readable by you only, and prints the public key, the text the runner
takes as its update key. Never replaces an existing file.

Options
  --out <file>          where to write the private key
  --help                print this text`;

/** What `tansy publish --help` prints. */
export const PUBLISH_HELP = `Usage: tansy publish <package> --key <file> --to <dir>

Checks the package tansy build wrote, signs its manifest and adds it to an
update source as <dir>/<sequence>/, then points <dir>/latest.json at it.

  package               the package directory tansy build wrote

Options
  --key <file>          the private key tansy keygen wrote
  --to <dir>            the update source; made if it does not exist
  --help                print this text`;

/** What `tansy package --help` prints. */
export const PACKAGE_HELP = `Usage: tansy package [options]

Bundles the app for production and makes it a macOS app, <Name>.app: the
runner, the bundle with the files of its assets directory, Info.plist and
launch.json, signed ad hoc unless an identity is given. An ad-hoc signed
app runs on this Mac; a copy downloaded onto another Mac is blocked by
Gatekeeper.

Options
  --out <dir>           where to write <Name>.app (default: dist in the
                        app); it must be inside the app
  --runner <path>       runner binary (also TANSY_RUNNER)
  --build <n>           the build number, CFBundleVersion (default: the
                        version): one to three dot-separated numbers
  --embed <dir>         a package tansy publish signed, to embed instead
                        of a new bundle; needed with "tansy".updates
  --sign <identity>     sign with this Developer ID Application identity,
                        its full name or SHA-1, with the hardened runtime
                        and a timestamp from Apple (default:
                        "tansy".signing.identity, else ad hoc); --sign -
                        signs ad hoc
  --zip                 also write <Name>.zip of the signed app, beside it
  --help                print this text

The app's name comes from "tansy".name in the app's package.json, else
"tansy".title; its id from "tansy".app, its version from "version" and
its icon, if any, from "tansy".icon (a .png or .icns file in the app).
With "tansy".updates (its key and an optional source) the app updates
over the air, and --embed names the package it starts with; packaging
never needs the private key.
A Developer ID signed app still needs notarizing before Gatekeeper lets
a downloaded copy run: tansy notarize <app> does it.
An existing <Name>.app or <Name>.zip is replaced only if tansy package
wrote it.`;

/** What `tansy notarize --help` prints. */
export const NOTARIZE_HELP = `Usage: tansy notarize <app> --keychain-profile <profile> [--zip]

Uploads an app tansy package signed with a Developer ID to Apple's notary
service, waits for Apple's answer and staples the ticket to the app, so
Gatekeeper lets a downloaded copy run. Nothing is uploaded unless the app
is signed with a Developer ID Application identity and the hardened
runtime, as tansy package --sign <identity> signs it.

  app                   the <Name>.app tansy package wrote

Options
  --keychain-profile <profile>
                        the notarytool credentials you stored once with
                        xcrun notarytool store-credentials <profile>
  --zip                 also write <Name>.zip of the stapled app, beside it
  --help                print this text

tansy never reads, asks for or stores your Apple ID, password or API key:
notarytool reads them from the keychain profile. An existing <Name>.zip is
replaced only if tansy wrote it.`;

/** What `tansy native --help` prints. */
export const NATIVE_HELP = `Usage: tansy native init --tansy-path <dir> [--crate <dir>]
       tansy native init --tansy-git <url> --tansy-rev <rev> [--crate <dir>]

Makes the app's own runner crate: Tansy's runner with the app's native
modules, which tansy dev and tansy package then build with cargo. Writes
Cargo.toml, src/main.rs with one module, greeting, Tansy's toolchain pin
and build settings, and .gitignore, and never replaces a file. Adds
"tansy".native to package.json if it has none, else prints it.

Options
  --crate <dir>         the crate's directory, relative to the app
                        (default: native)
  --tansy-path <dir>    a checkout of Tansy: the crate depends on its
                        crates by path and starts from its Cargo.lock
  --tansy-git <url>     a Tansy repository: the crate depends on its
                        crates by git, at --tansy-rev
  --tansy-rev <rev>     the commit of --tansy-git
  --help                print this text`;

/** Where an app's runner crate gets Tansy's crates from. */
export type TansySource =
  | { readonly type: "path"; readonly directory: string }
  | { readonly type: "git"; readonly url: string; readonly rev: string };

/** The flags of `tansy native init`. */
export interface NativeInitFlags {
  /** The crate's directory, relative to the app. */
  readonly crate?: string;
  readonly tansy: TansySource;
}

/** The flags of `tansy dev`, as typed. */
export interface DevFlags {
  readonly entry?: string;
  readonly title?: string;
  readonly width?: string;
  readonly height?: string;
  readonly "min-width"?: string;
  readonly "min-height"?: string;
  readonly titlebar?: string;
  readonly runner?: string;
}

/** The arguments of `tansy build`. */
export interface BuildFlags {
  readonly entry?: string;
  readonly sequence: number;
  readonly out?: string;
}

/** The flags of `tansy package`. */
export interface PackageFlags {
  readonly out?: string;
  readonly runner?: string;
  /** `CFBundleVersion`, by the version rule. */
  readonly build?: string;
  /** The directory of a signed update package to embed. */
  readonly embed?: string;
  /** The identity to sign with, as given; `-` is ad hoc. */
  readonly sign?: string;
  /** `--zip`: also write `<Name>.zip`. */
  readonly zip?: true;
}

/** The arguments of `tansy notarize`. */
export interface NotarizeFlags {
  /** The `<Name>.app`, as given. */
  readonly app: string;
  /** `--keychain-profile`: the name of notarytool's stored credentials. */
  readonly profile: string;
  /** `--zip`: also write `<Name>.zip` of the stapled app. */
  readonly zip?: true;
}

/** One parsed command line. */
export type Command =
  | { readonly type: "help"; readonly text: string }
  | { readonly type: "dev"; readonly flags: DevFlags }
  | { readonly type: "build"; readonly flags: BuildFlags }
  | { readonly type: "keygen"; readonly out: string }
  | { readonly type: "package"; readonly flags: PackageFlags }
  | { readonly type: "notarize"; readonly flags: NotarizeFlags }
  | { readonly type: "native_init"; readonly flags: NativeInitFlags }
  | {
      readonly type: "publish";
      readonly package: string;
      readonly key: string;
      readonly to: string;
    };

/** A command line that names something the CLI does not have. */
export class UsageError extends Error {
  override readonly name = "UsageError";
}

/** The largest sequence: JavaScript holds every whole number up to it exactly. */
const MAX_SEQUENCE = Number.MAX_SAFE_INTEGER;

type Options = Record<string, { readonly type: "string" | "boolean" }>;

const COMMANDS = {
  dev: {
    help: DEV_HELP,
    options: {
      title: { type: "string" },
      width: { type: "string" },
      height: { type: "string" },
      "min-width": { type: "string" },
      "min-height": { type: "string" },
      titlebar: { type: "string" },
      runner: { type: "string" },
    },
  },
  build: {
    help: BUILD_HELP,
    options: { sequence: { type: "string" }, out: { type: "string" } },
  },
  keygen: { help: KEYGEN_HELP, options: { out: { type: "string" } } },
  package: {
    help: PACKAGE_HELP,
    options: {
      out: { type: "string" },
      runner: { type: "string" },
      build: { type: "string" },
      embed: { type: "string" },
      sign: { type: "string" },
      zip: { type: "boolean" },
    },
  },
  notarize: {
    help: NOTARIZE_HELP,
    options: {
      "keychain-profile": { type: "string" },
      zip: { type: "boolean" },
    },
  },
  publish: {
    help: PUBLISH_HELP,
    options: { key: { type: "string" }, to: { type: "string" } },
  },
  native: {
    help: NATIVE_HELP,
    options: {
      crate: { type: "string" },
      "tansy-path": { type: "string" },
      "tansy-git": { type: "string" },
      "tansy-rev": { type: "string" },
    },
  },
} as const satisfies Record<
  string,
  { readonly help: string; readonly options: Options }
>;

type CommandName = keyof typeof COMMANDS;

/**
 * Parses the arguments after the executable name; the command comes first. Unknown
 * commands and flags, repeated flags, missing required flags and surplus arguments throw
 * a {@link UsageError}.
 */
export function parseCommand(argv: readonly string[]): Command {
  const [command, ...rest] = argv;
  if (command === undefined) throw new UsageError("no command given");
  if (command.startsWith("-")) {
    const { values } = parse(argv, {});
    if (values.help === true) return { type: "help", text: HELP };
    throw new UsageError("no command given");
  }
  if (!isCommandName(command))
    throw new UsageError(`unknown command ${command}`);
  const { help, options } = COMMANDS[command];
  const { values, positionals } = parse(rest, options);
  if (values.help === true) return { type: "help", text: help };
  const flags: Record<string, string> = {};
  for (const [name, value] of Object.entries(values))
    if (typeof value === "string") flags[name] = value;
  switch (command) {
    case "dev": {
      const entry = optionalPositional(positionals);
      return {
        type: "dev",
        flags: { ...flags, ...(entry === undefined ? {} : { entry }) },
      };
    }
    case "build": {
      const entry = optionalPositional(positionals);
      const { out } = flags;
      return {
        type: "build",
        flags: {
          sequence: sequence(required(flags, "sequence")),
          ...(entry === undefined ? {} : { entry }),
          ...(out === undefined ? {} : { out }),
        },
      };
    }
    case "keygen":
      noPositionals(positionals);
      return { type: "keygen", out: required(flags, "out") };
    case "package": {
      noPositionals(positionals);
      const { out, runner, build, embed, sign } = flags;
      if (build !== undefined && !isBundleVersion(build))
        throw new UsageError(`--build must be ${VERSION_RULE}`);
      if (embed === "") throw new UsageError("--embed must not be empty");
      if (sign === "") throw new UsageError("--sign must not be empty");
      return {
        type: "package",
        flags: {
          ...(out === undefined ? {} : { out }),
          ...(runner === undefined ? {} : { runner }),
          ...(build === undefined ? {} : { build }),
          ...(embed === undefined ? {} : { embed }),
          ...(sign === undefined ? {} : { sign }),
          ...(values.zip === true ? { zip: true } : {}),
        },
      };
    }
    case "notarize": {
      const [app, surplus] = positionals;
      if (app === undefined)
        throw new UsageError("name the <Name>.app to notarize");
      if (surplus !== undefined)
        throw new UsageError(`unexpected argument ${surplus}`);
      return {
        type: "notarize",
        flags: {
          app,
          profile: required(flags, "keychain-profile"),
          ...(values.zip === true ? { zip: true } : {}),
        },
      };
    }
    case "publish": {
      const [directory, surplus] = positionals;
      if (directory === undefined)
        throw new UsageError("name the package directory to publish");
      if (surplus !== undefined)
        throw new UsageError(`unexpected argument ${surplus}`);
      return {
        type: "publish",
        package: directory,
        key: required(flags, "key"),
        to: required(flags, "to"),
      };
    }
    case "native": {
      const [what, surplus] = positionals;
      if (what === undefined)
        throw new UsageError("name what tansy native is to do: init");
      if (what !== "init")
        throw new UsageError(
          `unknown command native ${what}; tansy native has init only`,
        );
      if (surplus !== undefined)
        throw new UsageError(`unexpected argument ${surplus}`);
      for (const [name, value] of Object.entries(flags))
        if (value === "") throw new UsageError(`--${name} must not be empty`);
      const { crate } = flags;
      return {
        type: "native_init",
        flags: {
          ...(crate === undefined ? {} : { crate }),
          tansy: tansySource(flags),
        },
      };
    }
  }
}

/** `--tansy-path`, or `--tansy-git` with `--tansy-rev`; anything else is refused by name. */
function tansySource(flags: Readonly<Record<string, string>>): TansySource {
  const { "tansy-path": directory, "tansy-git": url, "tansy-rev": rev } = flags;
  if (directory !== undefined) {
    if (url !== undefined)
      throw new UsageError(
        "--tansy-path and --tansy-git are both given; pass one: where the crate gets Tansy's crates",
      );
    if (rev !== undefined)
      throw new UsageError(
        "--tansy-rev goes with --tansy-git, not with --tansy-path",
      );
    return { type: "path", directory };
  }
  if (url !== undefined) {
    if (rev === undefined)
      throw new UsageError(
        "--tansy-git needs --tansy-rev <rev>: the commit to build with",
      );
    return { type: "git", url, rev };
  }
  if (rev !== undefined)
    throw new UsageError("--tansy-rev needs --tansy-git <url>");
  throw new UsageError(
    "--tansy-path <dir> or --tansy-git <url> with --tansy-rev <rev> is required: where the crate gets Tansy's crates",
  );
}

function isCommandName(name: string): name is CommandName {
  return Object.hasOwn(COMMANDS, name);
}

function optionalPositional(
  positionals: readonly string[],
): string | undefined {
  const [entry, surplus] = positionals;
  if (surplus !== undefined)
    throw new UsageError(`unexpected argument ${surplus}`);
  return entry;
}

function noPositionals(positionals: readonly string[]): void {
  const [surplus] = positionals;
  if (surplus !== undefined)
    throw new UsageError(`unexpected argument ${surplus}`);
}

function required(
  flags: Readonly<Record<string, string>>,
  name: string,
): string {
  const value = flags[name];
  if (value === undefined) throw new UsageError(`--${name} is required`);
  if (value === "") throw new UsageError(`--${name} must not be empty`);
  return value;
}

function sequence(text: string): number {
  const value = /^[1-9]\d*$/.test(text) ? Number(text) : Number.NaN;
  if (!(value <= MAX_SEQUENCE))
    throw new UsageError(
      `--sequence must be a whole number from 1 to ${MAX_SEQUENCE}`,
    );
  return value;
}

function parse(argv: readonly string[], options: Options) {
  let parsed: ReturnType<typeof parseArgs>;
  try {
    parsed = parseArgs({
      args: [...argv],
      allowPositionals: true,
      strict: true,
      tokens: true,
      options: { help: { type: "boolean" }, ...options },
    });
  } catch (error) {
    // Node reports an unknown flag or a missing value as an error with a readable message.
    throw new UsageError(error instanceof Error ? error.message : `${error}`);
  }
  const seen = new Set<string>();
  for (const token of parsed.tokens ?? []) {
    if (token.kind !== "option") continue;
    if (seen.has(token.name))
      throw new UsageError(`--${token.name} is given twice`);
    seen.add(token.name);
  }
  return parsed;
}
