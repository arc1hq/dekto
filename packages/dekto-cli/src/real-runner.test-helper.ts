import { chmodSync, existsSync, writeFileSync } from "node:fs";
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

/** The real runner, whose lines also go to the CLI's stderr as they are. */
export function loudRunner(): string {
  const path = join(temporaryDirectory(), "runner");
  writeFileSync(path, `#!/bin/sh\n"${RUNNER}" "$@" | tee /dev/stderr\n`);
  chmodSync(path, 0o755);
  return path;
}

/** What {@link runScripts} saw. */
export interface ScriptRun {
  /** The path of each script that was sent, which is its name in stacks. */
  readonly paths: readonly string[];
  /** The text of each `console` call, the `end`s left out. */
  readonly texts: readonly string[];
  /** Each exception, unhandled rejection, refused load and stop of a session, in order. */
  readonly problems: readonly string[];
  /** The value of each refresh script that ran to its end. */
  readonly refreshed: readonly string[];
}

/** A script that runs in the session of the one before. Its stacks call it `app.<n>.js`, too. */
export interface RefreshOf {
  readonly refresh: string;
}

/**
 * Runs scripts in the real engine, each in a session of its own that replaces the one before,
 * unless it is a {@link RefreshOf}. The next one starts, and after the last the runner quits,
 * once the running one logs `end` or cannot go on, or once a refresh has run. Rejects if the
 * runner does not end as a quit ends it.
 */
export async function runScripts(
  scripts: readonly (string | RefreshOf)[],
): Promise<ScriptRun> {
  const directory = temporaryDirectory();
  const paths: string[] = [];
  const texts: string[] = [];
  const problems: string[] = [];
  const refreshed: string[] = [];
  const ended = Promise.withResolvers<SessionInput>();
  let started = 0;
  let session = 0;
  const next = () => {
    const script = scripts[started];
    if (script === undefined) return runner.send({ type: "quit" });
    started += 1;
    const bundle = join(directory, `app.${started}.js`);
    paths.push(bundle);
    if (typeof script !== "string") {
      writeFileSync(bundle, script.refresh);
      runner.send({ type: "refresh", session, refresh: started, bundle });
      return;
    }
    session = started;
    writeFileSync(bundle, script);
    runner.send({ type: "load", session, bundle });
  };
  const runner = startRunner(RUNNER, ["--dev"], (input) => {
    if (input.type !== "runner_line") return ended.resolve(input);
    const line = JSON.parse(input.line);
    // A session that was replaced may still have said something.
    if (line.session !== session) return;
    if (line.type === "console" && line.text !== "end") texts.push(line.text);
    if (line.type === "refreshed") refreshed.push(line.result);
    const isProblem =
      ["exception", "load_failed", "stopped"].includes(line.type) ||
      // One that failed the session had its exception before.
      (line.type === "refresh_failed" && line.reason !== "failed");
    if (isProblem) problems.push(line.message ?? line.detail);
    // After an unhandled rejection a session goes on.
    if (
      line.text === "end" ||
      line.type === "refreshed" ||
      (isProblem && line.rejection !== true)
    )
      next();
  });
  onTestFinished(() => runner.kill());
  next();
  const exit = await ended.promise;
  if (exit.type !== "runner_exited" || exit.code !== 0)
    throw new Error(`the runner did not quit: ${JSON.stringify(exit)}`);
  return { paths, texts, problems, refreshed };
}
