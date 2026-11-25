import { spawn } from "node:child_process";
import { existsSync, statSync } from "node:fs";
import { join, resolve } from "node:path";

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
  /** The directory of the `tansy-cli` package. */
  readonly packageRoot: string;
  readonly runCargo: RunCargo;
  /** Says that a build is about to start. */
  readonly report: (text: string) => void;
}

const CARGO_ARGUMENTS = [
  "build",
  "--release",
  "-p",
  "tansy-runner",
  // Names the binary wherever the target directory is; errors still render as text.
  "--message-format=json-render-diagnostics",
] as const;

/** The absolute path of the runner: `--runner`, `TANSY_RUNNER`, or this repository's own. */
export async function resolveRunner(search: RunnerSearch): Promise<string> {
  if (search.flag !== undefined)
    return runnerFile("--runner", search.flag, search.cwd);
  if (search.environment !== undefined && search.environment !== "")
    return runnerFile("TANSY_RUNNER", search.environment, search.cwd);
  const workspace = resolve(search.packageRoot, "../..");
  if (existsSync(join(workspace, "crates/tansy-runner/Cargo.toml")))
    return buildRunner(workspace, search);
  throw new RunnerError(
    "no runner found; pass --runner <path> or set TANSY_RUNNER",
  );
}

function runnerFile(source: string, value: string, cwd: string): string {
  const path = resolve(cwd, value);
  if (statSync(path, { throwIfNoEntry: false })?.isFile() !== true)
    throw new RunnerError(`${source} names ${path}, which is not a file`);
  return path;
}

async function buildRunner(
  workspace: string,
  { runCargo, report }: RunnerSearch,
): Promise<string> {
  report("Building the runner (cargo build --release -p tansy-runner).");
  const { code, stdout } = await runCargo(CARGO_ARGUMENTS, workspace);
  if (code !== 0)
    throw new RunnerError(`cargo could not build the runner (exit ${code})`);
  const executable = runnerExecutable(stdout);
  if (executable === null)
    throw new RunnerError("cargo named no tansy-runner executable");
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
