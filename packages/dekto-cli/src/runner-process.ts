import { spawn } from "node:child_process";
import { errorMessage } from "./fs-errors.js";
import { formatCommand, LineSplitter, type RunnerCommand } from "./lines.js";
import type { SessionInput } from "./session.js";

/** The runner child of one `dekto dev` run. */
export interface RunnerProcess {
  send(command: RunnerCommand): void;
  /** Ends the runner's stdin, which asks it to quit. */
  closeInput(): void;
  /** Ends the runner without asking. Does nothing once it has exited. */
  kill(): void;
}

/**
 * Starts the runner and reports its lines, its exit (after its last line) or that it cannot
 * be started. Nothing is reported before this function returns.
 */
export function startRunner(
  path: string,
  args: readonly string[],
  report: (input: SessionInput) => void,
): RunnerProcess {
  const failed = (error: unknown) =>
    report({
      type: "runner_failed",
      message: errorMessage(error),
    });
  let child: ReturnType<typeof spawnRunner>;
  try {
    child = spawnRunner(path, args);
  } catch (error) {
    queueMicrotask(() => failed(error));
    return { send() {}, closeInput() {}, kill() {} };
  }
  const lines = new LineSplitter();
  const reportLines = (completed: readonly string[]) => {
    for (const line of completed) report({ type: "runner_line", line });
  };
  child.stdout.on("data", (chunk: Buffer) => reportLines(lines.push(chunk)));
  child.stdout.on("end", () => reportLines(lines.end()));
  // A runner that has gone closes its end of the pipe; `close` below reports that.
  child.stdin.on("error", () => {});
  child.on("error", (error) => {
    if (child.pid === undefined) failed(error);
  });
  // `exit` can come before the last lines are read; `close` cannot.
  child.on("close", (code, signal) =>
    report({ type: "runner_exited", code, signal }),
  );
  return {
    send: (command) => child.stdin.write(formatCommand(command)),
    closeInput: () => child.stdin.end(),
    kill: () => {
      child.kill("SIGKILL");
      // A program the runner started may still hold the pipe open.
      child.stdout.destroy();
    },
  };
}

function spawnRunner(path: string, args: readonly string[]) {
  return spawn(path, args, {
    stdio: ["pipe", "pipe", "inherit"],
    // Its own process group: a Ctrl-C that the terminal sends as a signal reaches only the
    // CLI, which then stops the runner in order.
    detached: true,
  });
}
