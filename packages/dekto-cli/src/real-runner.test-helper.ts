import { existsSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { onTestFinished } from "vitest";
import { startRunner } from "./runner-process.js";
import type { SessionInput } from "./session.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

/** What `cargo test` built: `dekto-runner --dev` without its window. */
export const RUNNER = resolve(
  fileURLToPath(new URL("../../..", import.meta.url)),
  process.env.CARGO_TARGET_DIR ?? "target",
  "debug/dekto-runner-headless",
);

/**
 * Whether a test has to skip. `pnpm check` runs cargo first, so there the runner must exist;
 * a TypeScript run alone may have no Rust build.
 */
export const missing =
  !existsSync(RUNNER) && process.env.npm_lifecycle_event !== "check";

/** What {@link runScripts} saw. */
export interface ScriptRun {
  /** The text of each `console` call, the `end`s left out. */
  readonly texts: readonly string[];
  /** Each exception, unhandled rejection, refused load and stop of a session, in order. */
  readonly problems: readonly string[];
}

/**
 * Runs scripts in the real engine, each in a session of its own that replaces the one before.
 * The next one loads, and after the last the runner quits, once the running one logs `end` or
 * cannot go on. Rejects if the runner does not end as a quit ends it.
 */
export async function runScripts(
  scripts: readonly string[],
): Promise<ScriptRun> {
  const directory = temporaryDirectory();
  const texts: string[] = [];
  const problems: string[] = [];
  const ended = Promise.withResolvers<SessionInput>();
  let session = 0;
  const next = () => {
    const script = scripts[session];
    if (script === undefined) return runner.send({ type: "quit" });
    session += 1;
    const bundle = join(directory, `app.${session}.js`);
    writeFileSync(bundle, script);
    runner.send({ type: "load", session, bundle });
  };
  const runner = startRunner(RUNNER, ["--dev"], (input) => {
    if (input.type !== "runner_line") return ended.resolve(input);
    const line = JSON.parse(input.line);
    // A session that was replaced may still have said something.
    if (line.session !== session) return;
    if (line.type === "console" && line.text !== "end") texts.push(line.text);
    const isProblem = ["exception", "load_failed", "stopped"].includes(
      line.type,
    );
    if (isProblem) problems.push(line.message ?? line.detail);
    // After an unhandled rejection a session goes on.
    if (line.text === "end" || (isProblem && line.rejection !== true)) next();
  });
  onTestFinished(() => runner.kill());
  next();
  const exit = await ended.promise;
  if (exit.type !== "runner_exited" || exit.code !== 0)
    throw new Error(`the runner did not quit: ${JSON.stringify(exit)}`);
  return { texts, problems };
}
