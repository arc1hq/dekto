import { realpathSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import {
  type BuildFlags,
  type Command,
  type NotarizeFlags,
  type PackageFlags,
  parseCommand,
  UsageError,
} from "./arguments.js";
import { CacheError } from "./bundle-files.js";
import {
  ConfigError,
  type DevSettings,
  findApp,
  readConfig,
  readManifest,
  resolveSettings,
} from "./config.js";
import { findDekto } from "./dekto-package.js";
import { dev } from "./dev.js";
import { formatError } from "./error-text.js";
import { PackageError } from "./macos-bundle.js";
import {
  generateModuleTypes,
  ModuleTypesFileError,
  moduleTypesLine,
  moduleTypesPath,
  requireNative,
} from "./module-types-file.js";
import {
  DEFAULT_CRATE,
  initNative,
  NativeInitError,
  readBuildSettings,
} from "./native-init.js";
import { type Notarized, notarizeApp } from "./notarize.js";
import {
  DEFAULT_PACKAGE_OUT,
  type PackageResult,
  packageApp,
  runProgram,
  runProgramOutput,
} from "./package.js";
import { RunnerError, resolveRunner, runCargo } from "./runner.js";
import { printable, styleFor, usesColor } from "./terminal.js";
import { buildUpdate, DEFAULT_OUT } from "./update-build.js";
import { generateKey, readSigningKey } from "./update-keys.js";
import { UpdateError } from "./update-manifest.js";
import { publish } from "./update-source.js";

/**
 * Runs one command line and resolves to the process exit code: 2 for a command line that
 * cannot be understood, 1 for anything else that failed.
 *
 * @param argv - the arguments after the executable name
 * @param packageRoot - the directory of the `dekto-cli` package
 */
export async function main(
  argv: readonly string[],
  packageRoot: string,
): Promise<number> {
  try {
    return await run(parseCommand(argv), packageRoot);
  } catch (error) {
    if (error instanceof UsageError) {
      console.error(
        `dekto: ${printable(error.message)}\nRun dekto --help for usage.`,
      );
      return 2;
    }
    if (
      error instanceof CacheError ||
      error instanceof ConfigError ||
      error instanceof ModuleTypesFileError ||
      error instanceof NativeInitError ||
      error instanceof PackageError ||
      error instanceof RunnerError ||
      error instanceof UpdateError
    ) {
      console.error(`dekto: ${printable(error.message)}`);
      return 1;
    }
    throw error;
  }
}

async function run(command: Command, packageRoot: string): Promise<number> {
  const cwd = process.cwd();
  switch (command.type) {
    case "help":
      console.log(command.text);
      return 0;
    case "dev": {
      const settings = appSettings(cwd, command.flags);
      const dekto = await findDekto(settings);
      const runner = await findRunner(
        cwd,
        command.flags.runner,
        packageRoot,
        settings,
      );
      return await dev(settings, runner, dekto);
    }
    case "package":
      return await packageCommand(cwd, command.flags, packageRoot);
    case "notarize":
      return notarize(cwd, command.flags);
    case "build":
      return await build(cwd, command.flags);
    case "keygen": {
      const out = resolve(cwd, command.out);
      const publicKey = generateKey(out);
      console.log(
        `Wrote the private key to ${shown(cwd, out)}; keep it secret, it signs your updates.`,
      );
      console.log(`Public key (the runner's update key): ${publicKey}`);
      return 0;
    }
    case "native_init": {
      const { crate = DEFAULT_CRATE, dekto } = command.flags;
      const made = initNative({
        app: findApp(cwd),
        crate,
        dekto:
          dekto.type === "path"
            ? { ...dekto, directory: resolve(cwd, dekto.directory) }
            : dekto,
        settings: readBuildSettings(packageRoot),
      });
      console.log(
        `Wrote the app's runner crate in ${shown(cwd, made.directory)}: ${made.files.join(", ")}.`,
      );
      console.log(
        made.added
          ? `Added "dekto".native to package.json, so dekto dev and dekto package build this runner: ${made.native}`
          : `package.json already has "dekto".native, which was left as it is; for this crate it would be ${made.native}`,
      );
      console.log(made.types);
      return 0;
    }
    case "native_types": {
      const app = findApp(cwd);
      const config = readConfig(app);
      // Every rule another command applies to the configuration, a minimum size too.
      resolveSettings(app, cwd, config, {});
      const native = requireNative(config);
      const path = moduleTypesPath(app, native);
      const runner = await findRunner(cwd, command.flags.runner, packageRoot, {
        app,
        native,
      });
      const { failed, text } = moduleTypesLine(
        cwd,
        generateModuleTypes({
          path,
          needs: native.modules,
          runner,
          check: command.flags.check === true,
        }),
      );
      if (failed) console.error(`dekto: ${text}`);
      else console.log(text);
      return failed ? 1 : 0;
    }
    case "publish": {
      const key = readSigningKey(resolve(cwd, command.key));
      const published = publish(
        resolve(cwd, command.package),
        key,
        resolve(cwd, command.to),
      );
      console.log(
        `Published update ${published.sequence} to ${shown(cwd, published.directory)}, signed by ${published.publicKey}.`,
      );
      return 0;
    }
  }
}

async function build(cwd: string, flags: BuildFlags): Promise<number> {
  const settings = appSettings(
    cwd,
    flags.entry === undefined ? {} : { entry: flags.entry },
  );
  const dekto = await findDekto(settings);
  const out =
    flags.out === undefined
      ? resolve(settings.app, DEFAULT_OUT)
      : resolve(cwd, flags.out);
  const result = await buildUpdate(settings, dekto, {
    sequence: flags.sequence,
    out,
  });
  const style = styleFor(
    usesColor(process.stderr, process.stdout, process.env),
  );
  const problems = result.type === "built" ? result.warnings : result.errors;
  for (const problem of problems) console.error(formatError(problem, style));
  if (result.type === "failed") return 1;
  const { manifest } = result;
  console.log(
    `Built update ${manifest.sequence} of ${manifest.app} in ${shown(cwd, result.out)}: a bundle of ${manifest.bundle.bytes} bytes and ${manifest.files.length} asset${manifest.files.length === 1 ? "" : "s"}. Source map: ${shown(cwd, result.map)}.`,
  );
  return 0;
}

async function packageCommand(
  cwd: string,
  flags: PackageFlags,
  packageRoot: string,
): Promise<number> {
  const settings = appSettings(cwd, {});
  const { version } = readManifest(join(settings.app, "package.json"));
  const result = await packageApp({
    settings,
    version,
    ...(flags.build === undefined ? {} : { build: flags.build }),
    ...(flags.embed === undefined ? {} : { embed: resolve(cwd, flags.embed) }),
    ...(flags.sign === undefined ? {} : { sign: flags.sign }),
    ...(flags.zip === undefined ? {} : { zip: true }),
    dekto: await findDekto(settings),
    out:
      flags.out === undefined
        ? resolve(settings.app, DEFAULT_PACKAGE_OUT)
        : resolve(cwd, flags.out),
    outName:
      flags.out === undefined ? DEFAULT_PACKAGE_OUT : `--out ${flags.out}`,
    platform: process.platform,
    runner: () => findRunner(cwd, flags.runner, packageRoot, settings),
    run: runProgram,
    runOutput: runProgramOutput,
  });
  const style = styleFor(
    usesColor(process.stderr, process.stdout, process.env),
  );
  const problems = result.type === "packaged" ? result.warnings : result.errors;
  for (const problem of problems) console.error(formatError(problem, style));
  if (result.type === "failed") return 1;
  for (const line of packagedLines(cwd, result)) console.log(line);
  return 0;
}

function notarize(cwd: string, flags: NotarizeFlags): number {
  const result = notarizeApp({
    app: resolve(cwd, flags.app),
    profile: flags.profile,
    ...(flags.zip === undefined ? {} : { zip: true }),
    platform: process.platform,
    run: runProgram,
    runOutput: runProgramOutput,
    report: (text) => console.log(printable(text)),
  });
  for (const line of notarizedLines(cwd, result)) console.log(line);
  return 0;
}

/** What a notarized app prints: the app and its submission, then with `--zip` the zip. */
export function notarizedLines(cwd: string, result: Notarized): string[] {
  const submission = result.id === null ? "" : ` (submission ${result.id})`;
  return [
    `Apple notarized ${shown(cwd, result.app)}${submission}, and its ticket is stapled to it, so Gatekeeper lets a downloaded copy run.`,
    ...(result.zip === undefined
      ? []
      : [`Zipped it as ${shown(cwd, result.zip)}.`]),
  ];
}

/**
 * What a packaged app prints: the app, how it is signed and what that means for handing it
 * out, then with `--zip` where the zip is.
 */
export function packagedLines(
  cwd: string,
  result: Extract<PackageResult, { readonly type: "packaged" }>,
): string[] {
  const embedded =
    result.embedded === undefined
      ? ""
      : ` with update ${result.embedded} embedded`;
  const signed =
    result.identity === undefined
      ? "signed ad hoc: it runs on this Mac, and a copy downloaded onto another Mac is blocked by Gatekeeper"
      : `signed by ${printable(result.identity.name)} with the hardened runtime: notarize it with dekto notarize before you hand it out, or Gatekeeper blocks a downloaded copy`;
  return [
    `Packaged ${printable(result.name)} ${result.version} (build ${result.build}) as ${shown(cwd, result.app)}${embedded}, ${signed}.`,
    ...(result.zip === undefined
      ? []
      : [`Zipped it as ${shown(cwd, result.zip)}.`]),
  ];
}

function findRunner(
  cwd: string,
  flag: string | undefined,
  packageRoot: string,
  { app, native }: Pick<DevSettings, "app" | "native">,
): Promise<string> {
  return resolveRunner({
    flag,
    environment: process.env.DEKTO_RUNNER,
    ...(native === undefined ? {} : { native: { app, crate: native.crate } }),
    cwd,
    platform: `${process.platform}-${process.arch}`,
    packageRoot,
    runCargo,
    cargoEnvironment: process.env,
    report: (text) => console.log(text),
  });
}

/**
 * `path`, which the command just wrote, safe to print and the shorter way: from `cwd`, or
 * as given, which a climb up to the root and down again is longer than. The way from `cwd`
 * goes between real paths, since the working directory is one already and a path through a
 * link, such as macOS's /tmp, would otherwise always climb to the root.
 */
function shown(cwd: string, path: string): string {
  const fromCwd = relative(realPath(cwd), realPath(path)) || ".";
  return printable(fromCwd.length <= path.length ? fromCwd : path);
}

function realPath(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    // Gone again, or never there: compared as it is.
    return path;
  }
}

function appSettings(
  cwd: string,
  flags: Parameters<typeof resolveSettings>[3],
): DevSettings {
  const app = findApp(cwd);
  const settings = resolveSettings(app, cwd, readConfig(app), flags);
  checkEntry(settings);
  return settings;
}

function checkEntry({ entry }: DevSettings): void {
  if (statSync(entry, { throwIfNoEntry: false })?.isFile() !== true)
    throw new ConfigError(
      `the entry ${entry} is not a file; name one on the command line or in package.json "dekto".entry`,
    );
}
