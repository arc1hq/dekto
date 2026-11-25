import { spawn } from "node:child_process";
import { hash } from "node:crypto";
import { existsSync, readFileSync, statSync } from "node:fs";
import { findPackageJSON } from "node:module";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

// `scripts/build-runner.mjs` runs this file without a build step, so it imports no sibling
// module and uses only types Node can strip.

/** No usable runner binary; the message says what to do about it. */
export class RunnerError extends Error {
  override readonly name = "RunnerError";
}

/** Runs cargo to its end, with its progress on the terminal. */
export type RunCargo = (
  args: readonly string[],
  cwd: string,
) => Promise<{ readonly code: number | null; readonly stdout: string }>;

/** Where to look for the runner. */
export interface RunnerSearch {
  /** The value of `--runner`. */
  readonly flag: string | undefined;
  /** The value of `TANSY_RUNNER`. */
  readonly environment: string | undefined;
  readonly cwd: string;
  /** Where the runner is to run, as `<process.platform>-<process.arch>`. */
  readonly platform: string;
  /** The directory of the `tansy-cli` package. */
  readonly packageRoot: string;
  readonly runCargo: RunCargo;
  /** Says which runner this repository's checkout is about to build or use. */
  readonly report: (text: string) => void;
}

/** What {@link buildRunner} needs of the world. */
export type CargoBuild = Pick<RunnerSearch, "runCargo" | "report">;

/** The package that carries the runner of each supported platform. */
const RUNNER_PACKAGES: ReadonlyMap<string, string> = new Map([
  ["darwin-arm64", "tansy-runner-darwin-arm64"],
]);

const CARGO_ARGUMENTS = [
  "build",
  "--release",
  "-p",
  "tansy-runner",
  // Names the binary wherever the target directory is; errors still render as text.
  "--message-format=json-render-diagnostics",
] as const;

/**
 * The absolute path of the runner: `--runner`, `TANSY_RUNNER`, the platform's package, or
 * in this repository what cargo builds. Every failure is a {@link RunnerError}.
 */
export async function resolveRunner(search: RunnerSearch): Promise<string> {
  const { flag, environment, cwd, platform, packageRoot, report } = search;
  if (flag !== undefined)
    return runnerFile(
      flag,
      cwd,
      "--runner",
      "pass the path of a tansy-runner binary",
    );
  if (environment !== undefined && environment !== "")
    return runnerFile(
      environment,
      cwd,
      "TANSY_RUNNER",
      "set it to the path of a tansy-runner binary, or unset it",
    );
  const packageName = RUNNER_PACKAGES.get(platform);
  if (packageName === undefined)
    throw new RunnerError(
      `there is no runner for ${platform}, only for ${[...RUNNER_PACKAGES.keys()].join(", ")}; pass --runner <path> if you have built one`,
    );
  const workspace = resolve(packageRoot, "../..");
  const inRepository = existsSync(
    join(workspace, "crates/tansy-runner/Cargo.toml"),
  );
  const directory = packageDirectory(packageName, packageRoot);
  if (inRepository) {
    // Here the package is always present, but `bin` is not under version control.
    if (directory === null || !existsSync(join(directory, "bin")))
      return buildRunner(workspace, search);
    const runner = packagedRunner(directory, "run pnpm build:runner");
    report(
      `Using the prebuilt runner ${runner}; remove its directory to build one from this checkout.`,
    );
    return runner;
  }
  if (directory === null)
    throw new RunnerError(
      `no runner found: ${packageName} is not installed; install tansy-cli with its optional dependencies, pass --runner <path> or set TANSY_RUNNER`,
    );
  return packagedRunner(
    directory,
    `reinstall ${packageName}, pass --runner <path> or set TANSY_RUNNER`,
  );
}

function runnerFile(
  value: string,
  cwd: string,
  source: string,
  fix: string,
): string {
  const path = resolve(cwd, value);
  if (statSync(path, { throwIfNoEntry: false })?.isFile() !== true)
    throw new RunnerError(
      `${source} names ${path}, which is not a file; ${fix}`,
    );
  return path;
}

/** Where the package `name` is installed for the CLI; `null` if it is not. */
function packageDirectory(name: string, packageRoot: string): string | null {
  // Not `require.resolve`: that also looks in NODE_PATH, which pnpm's shims set.
  try {
    const manifest = findPackageJSON(
      name,
      pathToFileURL(join(packageRoot, "package.json")),
    );
    return manifest === undefined ? null : dirname(manifest);
  } catch (error) {
    if (isError(error) && error.code === "ERR_MODULE_NOT_FOUND") return null;
    throw error;
  }
}

/** The binary in a runner package, once its bytes are the ones its manifest names. */
function packagedRunner(directory: string, fix: string): string {
  const path = join(directory, "bin/tansy-runner");
  const manifestPath = join(directory, "bin/runner.json");
  let binary: Buffer;
  let manifest: unknown;
  try {
    binary = readFileSync(path);
    manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  } catch (error) {
    const reason = error instanceof Error ? error.message : `${error}`;
    throw new RunnerError(
      `cannot read the runner in ${directory} (${reason}); ${fix}`,
    );
  }
  if (hash("sha256", binary) !== manifestSha256(manifest))
    throw new RunnerError(
      `${path} is not the binary that ${manifestPath} describes; ${fix}`,
    );
  return path;
}

function manifestSha256(manifest: unknown): unknown {
  return typeof manifest === "object" &&
    manifest !== null &&
    "sha256" in manifest
    ? manifest.sha256
    : undefined;
}

function isError(error: unknown): error is NodeJS.ErrnoException {
  return error instanceof Error;
}

/** Builds the release runner of the repository at `workspace` and returns its path. */
export async function buildRunner(
  workspace: string,
  { runCargo, report }: CargoBuild,
): Promise<string> {
  report("Building the runner (cargo build --release -p tansy-runner).");
  const { code, stdout } = await runCargo(CARGO_ARGUMENTS, workspace);
  if (code !== 0)
    throw new RunnerError(
      `cargo could not build the runner (exit ${code}); fix what it reports, or pass --runner <path>`,
    );
  const executable = runnerExecutable(stdout);
  if (executable === null)
    throw new RunnerError(
      "cargo named no tansy-runner executable; pass --runner <path>",
    );
  return executable;
}

/** The runner's path in cargo's JSON messages. */
function runnerExecutable(messages: string): string | null {
  for (const line of messages.split("\n")) {
    if (!line.startsWith("{")) continue;
    const message: {
      reason?: unknown;
      target?: { name?: unknown };
      executable?: unknown;
    } = JSON.parse(line);
    if (
      message.reason === "compiler-artifact" &&
      message.target?.name === "tansy-runner" &&
      typeof message.executable === "string"
    )
      return message.executable;
  }
  return null;
}

/** Runs the cargo on `PATH`. */
export const runCargo: RunCargo = (args, cwd) =>
  new Promise((settle, fail) => {
    const child = spawn("cargo", args, {
      cwd,
      stdio: ["ignore", "pipe", "inherit"],
    });
    const chunks: Buffer[] = [];
    child.stdout.on("data", (chunk: Buffer) => chunks.push(chunk));
    child.on("error", (error) =>
      fail(
        new RunnerError(
          `cannot run cargo (${error.message}); pass --runner <path> or set TANSY_RUNNER`,
        ),
      ),
    );
    child.on("close", (code) =>
      settle({ code, stdout: Buffer.concat(chunks).toString("utf8") }),
    );
  });
