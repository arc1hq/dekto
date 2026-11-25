import { chmodSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, onTestFinished, test } from "vitest";
import { type RunnerProcess, startRunner } from "./runner-process.js";
import type { SessionInput } from "./session.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

/** Runs a shell script as the runner until it has been reported as ended. */
async function run(
  script: string,
  onLine: (runner: RunnerProcess, line: string) => void = () => {},
): Promise<SessionInput[]> {
  const directory = temporaryDirectory();
  const path = join(directory, "runner");
  writeFileSync(path, `#!/bin/sh\n${script}\n`);
  chmodSync(path, 0o755);
  const inputs: SessionInput[] = [];
  const ended = Promise.withResolvers<void>();
  const runner = startRunner(path, ["--dev", "a b"], (input) => {
    inputs.push(input);
    if (input.type === "runner_line") onLine(runner, input.line);
    else ended.resolve();
  });
  onTestFinished(() => runner.kill());
  await ended.promise;
  return inputs;
}

describe.skipIf(process.platform === "win32")("startRunner", () => {
  test("reports arguments, lines, an unfinished last line and the exit code", async () => {
    expect(await run('echo "$1|$2"; printf "no newline"; exit 5')).toEqual([
      { type: "runner_line", line: "--dev|a b" },
      { type: "runner_line", line: "no newline" },
      { type: "runner_exited", code: 5, signal: null },
    ]);
  });

  test("reports the end only after the last line, even one written later", async () => {
    // The helper writes once Node has reaped the runner, so always after its exit.
    expect(
      await run(
        "(while kill -0 $$ 2>/dev/null; do :; done; echo late) & exit 5",
      ),
    ).toEqual([
      { type: "runner_line", line: "late" },
      { type: "runner_exited", code: 5, signal: null },
    ]);
  });

  test("a command for a runner that closed its input is dropped", async () => {
    const inputs = await run(
      "exec <&-; echo closed; exec tail -f /dev/null",
      (runner) => {
        runner.send({ type: "quit" });
        // The write has failed by the time its end is reported, which is before this.
        setImmediate(() => runner.kill());
      },
    );
    expect(inputs).toEqual([
      { type: "runner_line", line: "closed" },
      { type: "runner_exited", code: null, signal: "SIGKILL" },
    ]);
  });
});
