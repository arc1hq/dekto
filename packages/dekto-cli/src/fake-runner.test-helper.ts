import { chmodSync, readFileSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import type { RefreshFailure } from "./lines.js";

// A stand-in for `dekto-runner --dev`, run by Node as its own process. It speaks the line
// protocol on stdin and stdout, and tells the test what happened over a Unix socket the test
// owns, so the test still hears it when the CLI is dead. It ends with that socket. Asked
// `--module-types`, it prints the file the test names and exits, or without one answers as
// a runner older than the flag does. Asked `--version --json`, it says what a runner of this
// release does, as far as the CLI reads it. It answers a load by itself. A refresh can end in
// many ways, so in either mode it waits for the test to say which.

/** What the fake runner tells the test, one JSON object per line. */
export type RunnerEvent =
  | {
      readonly event: "spawned";
      readonly pid: number;
      readonly args: readonly string[];
      /** The path the fake was started by, which may be a symbolic link to it. */
      readonly executable: string;
    }
  | {
      readonly event: "load";
      readonly session: number;
      readonly bundle: string;
      readonly assets: string | null;
      /** The bundle as it was when the load arrived. */
      readonly source: string;
    }
  | {
      readonly event: "refresh";
      readonly session: number;
      readonly refresh: number;
      readonly bundle: string;
      /** The script as it was when the line arrived. */
      readonly source: string;
    }
  | { readonly event: "quit" }
  | { readonly event: "eof" }
  /** Reported by the test's end of the socket: the process is gone. */
  | { readonly event: "gone" };

/** What the test tells the fake runner, one JSON object per line. */
export type RunnerOrder =
  /** Write this line to stdout. */
  | { readonly order: "write"; readonly line: string }
  /** Answer the oldest refresh that has no answer. */
  | { readonly order: "answer_refresh"; readonly answer: RefreshAnswer }
  | { readonly order: "exit"; readonly code: number };

/** The answer to a refresh, whose session and number the fake adds. */
export type RefreshAnswer =
  | { readonly type: "refreshed"; readonly result?: string }
  | {
      readonly type: "refresh_failed";
      readonly reason: RefreshFailure;
      readonly message: string;
    };

/** The environment variable that names the test's socket. */
export const SOCKET_VARIABLE = "DEKTO_FAKE_RUNNER_SOCKET";

/** Set by the fake's executable to the path it was started by, its `$0`. */
const EXECUTABLE_VARIABLE = "DEKTO_FAKE_RUNNER_EXECUTABLE";

/** Set to `manual`, the fake writes and exits only on the test's orders. */
export const MODE_VARIABLE = "DEKTO_FAKE_RUNNER_MODE";

/**
 * The file whose bytes the fake prints for `--module-types`. Unset, the fake answers as a
 * runner older than the flag: a usage line on stderr and status 2.
 */
export const MODULE_TYPES_VARIABLE = "DEKTO_FAKE_RUNNER_MODULE_TYPES";

/**
 * Writes an executable that runs the fake runner into `directory` and returns its path.
 * With `moduleTypes`, the path of a file, the fake prints that file for `--module-types`;
 * without, it answers that flag as a runner older than it.
 */
export function writeFakeRunner(
  directory: string,
  moduleTypes?: string,
): string {
  const path = join(directory, "fake-runner");
  const script = fileURLToPath(import.meta.url);
  const variable =
    moduleTypes === undefined
      ? `unset ${MODULE_TYPES_VARIABLE}\n`
      : `export ${MODULE_TYPES_VARIABLE}=${shellQuoted(moduleTypes)}\n`;
  writeFileSync(
    path,
    `#!/bin/sh\n${variable}export ${EXECUTABLE_VARIABLE}="$0"\nexec ${shellQuoted(process.execPath)} ${shellQuoted(script)} "$@"\n`,
  );
  chmodSync(path, 0o755);
  return path;
}

/** `text` as one word of the shell, quoted. */
function shellQuoted(text: string): string {
  return `'${text.replaceAll("'", "'\\''")}'`;
}

/**
 * What this repository's `@dekto/core` needs of a runner, read here because Node runs this file on
 * its own and so cannot import the TypeScript helper that reads the same field.
 */
function needs(): {
  readonly protocol: number;
  readonly hostInterface: number;
} {
  return JSON.parse(
    readFileSync(new URL("../../dekto/package.json", import.meta.url), "utf8"),
  ).dektoRunner;
}

/** Answers `--version --json` and exits once the answer is written. */
function versions(): void {
  const { protocol, hostInterface } = needs();
  const report = {
    runner: "0.0.0",
    protocol,
    host_interface: hostInterface,
    modules: {},
    launch: { window: [], menuBarApp: true },
  };
  process.stdout.write(`${JSON.stringify(report)}\n`, () => process.exit(0));
}

/** Answers `--module-types` and exits once the answer is written. */
function moduleTypes(file: string | undefined): void {
  if (file === undefined) {
    process.stderr.write("usage: dekto-runner --dev\n", () => process.exit(2));
    return;
  }
  process.stdout.write(readFileSync(file), () => process.exit(0));
}

function run(socketPath: string, manual: boolean): void {
  const socket = createConnection(socketPath);
  socket.on("close", () => process.exit(3));
  socket.on("error", () => process.exit(3));
  const tell = (event: RunnerEvent) =>
    socket.write(`${JSON.stringify(event)}\n`);
  // A CLI that has gone fails the next write. The runner then writes nothing more and fails
  // nothing else (`write_to` in crates/dekto-runner/src/dev/output.rs); the fake does the
  // same, and goes on to hear the end of its input, which is what a test of a dead CLI
  // listens for. Later writes, `leave`'s too, still call back, with the failure.
  process.stdout.on("error", () => {});
  const write = (line: string) => process.stdout.write(`${line}\n`);
  const answer = (message: object) => write(JSON.stringify(message));
  // Leaves only once the test and the CLI have been told everything.
  const leave = (code: number) =>
    process.stdout.write("", () => socket.end(() => process.exit(code)));

  const refreshes: { readonly session: number; readonly refresh: number }[] =
    [];
  const answerRefresh = ({ type, ...rest }: RefreshAnswer) => {
    const oldest = refreshes.shift();
    if (oldest === undefined) throw new Error("no refresh waits for an answer");
    answer({ type, ...oldest, ...rest });
  };

  createInterface({ input: socket }).on("line", (text) => {
    const order: RunnerOrder = JSON.parse(text);
    switch (order.order) {
      case "write":
        return write(order.line);
      case "answer_refresh":
        return answerRefresh(order.answer);
      case "exit":
        return leave(order.code);
    }
  });

  let ending = false;
  const end = (event: RunnerEvent) => {
    tell(event);
    if (manual || ending) return;
    ending = true;
    answer({ type: "bye", code: 0 });
    leave(0);
  };
  const commands = createInterface({ input: process.stdin });
  commands.on("line", (text) => {
    const command = JSON.parse(text);
    if (command.type === "quit") return end({ event: "quit" });
    const { session, bundle, assets = null } = command;
    const source = readFileSync(bundle, "utf8");
    if (command.type === "refresh") {
      const { refresh } = command;
      refreshes.push({ session, refresh });
      tell({ event: "refresh", session, refresh, bundle, source });
      return;
    }
    tell({ event: "load", session, bundle, assets, source });
    if (manual) return;
    for (const type of ["started", "loaded", "applied"])
      answer({ type, session });
  });
  commands.on("close", () => {
    if (!ending) end({ event: "eof" });
  });

  tell({
    event: "spawned",
    pid: process.pid,
    args: process.argv.slice(2),
    executable: process.env[EXECUTABLE_VARIABLE] ?? "",
  });
  if (manual) return;
  const { protocol, hostInterface } = needs();
  answer({
    type: "hello",
    line_protocol: 1,
    runner: "0.0.0",
    protocol,
    host_interface: hostInterface,
    refresh: 1,
  });
  answer({ type: "window" });
}

const socketPath = process.env[SOCKET_VARIABLE];
// Only the process the executable starts has such a flag as its first argument.
if (process.argv[2] === "--module-types")
  moduleTypes(process.env[MODULE_TYPES_VARIABLE]);
else if (process.argv[2] === "--version") versions();
else if (socketPath !== undefined)
  run(socketPath, process.env[MODE_VARIABLE] === "manual");
