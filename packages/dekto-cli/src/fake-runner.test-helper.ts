import { readFileSync } from "node:fs";
import { createConnection } from "node:net";
import { createInterface } from "node:readline";

// A stand-in for `dekto-runner --dev`, run by Node as its own process. It speaks the line
// protocol on stdin and stdout, and tells the test what happened over a Unix socket the test
// owns, so the test still hears it when the CLI is dead. It ends with that socket.

/** What the fake runner tells the test, one JSON object per line. */
export type RunnerEvent =
  | {
      readonly event: "spawned";
      readonly pid: number;
      readonly args: readonly string[];
    }
  | {
      readonly event: "load";
      readonly session: number;
      readonly bundle: string;
      readonly assets: string | null;
      /** The bundle as it was when the load arrived. */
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
  | { readonly order: "exit"; readonly code: number };

/** The environment variable that names the test's socket. */
export const SOCKET_VARIABLE = "DEKTO_FAKE_RUNNER_SOCKET";

/** Set to `manual`, the fake writes and exits only on the test's orders. */
export const MODE_VARIABLE = "DEKTO_FAKE_RUNNER_MODE";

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

  createInterface({ input: socket }).on("line", (text) => {
    const order: RunnerOrder = JSON.parse(text);
    if (order.order === "write") write(order.line);
    else leave(order.code);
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
    tell({ event: "load", session, bundle, assets, source });
    if (manual) return;
    for (const type of ["started", "loaded", "applied"])
      answer({ type, session });
  });
  commands.on("close", () => {
    if (!ending) end({ event: "eof" });
  });

  tell({ event: "spawned", pid: process.pid, args: process.argv.slice(2) });
  if (manual) return;
  // It speaks what this repository's `dekto` needs, read here because Node runs this file
  // on its own and so cannot import the TypeScript helper that reads the same field.
  const { protocol, hostInterface } = JSON.parse(
    readFileSync(new URL("../../dekto/package.json", import.meta.url), "utf8"),
  ).dektoRunner;
  answer({
    type: "hello",
    line_protocol: 1,
    runner: "0.0.0",
    protocol,
    host_interface: hostInterface,
  });
  answer({ type: "window" });
}

const socketPath = process.env[SOCKET_VARIABLE];
if (socketPath !== undefined)
  run(socketPath, process.env[MODE_VARIABLE] === "manual");
