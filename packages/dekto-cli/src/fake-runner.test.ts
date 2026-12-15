import { spawn } from "node:child_process";
import { once } from "node:events";
import { writeFileSync } from "node:fs";
import { createServer, type Socket } from "node:net";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { expect, onTestFinished, test } from "vitest";
import {
  MODE_VARIABLE,
  type RefreshAnswer,
  type RunnerEvent,
  type RunnerOrder,
  SOCKET_VARIABLE,
} from "./fake-runner.test-helper.js";
import { formatCommand, parseRunnerLine } from "./lines.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// The fake runner on its own. The tests of `dekto dev` measure the CLI only if the fake speaks
// as the runner does, and if it survives that nobody reads its stdout: what a killed CLI
// leaves it.

const SCRIPT = fileURLToPath(
  new URL("./fake-runner.test-helper.ts", import.meta.url),
);

/** Starts the fake runner and waits until it has said `window`. */
async function start() {
  const directory = temporaryDirectory();
  const socketPath = join(directory, "runner.sock");
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(socketPath, resolve));
  const events: RunnerEvent[] = [];
  let changed = Promise.withResolvers<void>();
  let owner: Socket | null = null;
  const received = (event: RunnerEvent) => {
    events.push(event);
    changed.resolve();
    changed = Promise.withResolvers();
  };
  server.once("connection", (socket: Socket) => {
    owner = socket;
    socket.on("error", () => {});
    socket.on("close", () => received({ event: "gone" }));
    createInterface({ input: socket }).on("line", (line) =>
      received(JSON.parse(line)),
    );
  });
  const child = spawn(process.execPath, [SCRIPT], {
    env: { ...process.env, [SOCKET_VARIABLE]: socketPath, [MODE_VARIABLE]: "" },
    stdio: ["pipe", "pipe", "pipe"],
  });
  onTestFinished(() => {
    child.kill("SIGKILL");
    server.close();
  });
  // A write to the stdin of a fake that crashed fails; the assertions say why.
  child.stdin.on("error", () => {});
  let errorOutput = "";
  child.stderr.setEncoding("utf8").on("data", (text: string) => {
    errorOutput += text;
  });
  const exited = new Promise<number | null>((resolve) =>
    child.on("close", (code) => resolve(code)),
  );
  const lines: string[] = [];
  let printed = Promise.withResolvers<void>();
  createInterface({ input: child.stdout }).on("line", (line) => {
    lines.push(line);
    printed.resolve();
    printed = Promise.withResolvers();
  });
  /** The line at `index` of all the fake has written. */
  const written = async (index: number): Promise<string> => {
    for (;;) {
      const next = printed.promise;
      const line = lines[index];
      if (line !== undefined) return line;
      await Promise.race([
        next,
        exited.then(() => {
          throw new Error(`it ended before line ${index}:\n${errorOutput}`);
        }),
      ]);
    }
  };
  /** Gives the fake an order. */
  const order = (wanted: RunnerOrder) =>
    owner?.write(`${JSON.stringify(wanted)}\n`);

  const heard = async (
    kind: RunnerEvent["event"],
    times = 1,
  ): Promise<void> => {
    for (;;) {
      const next = changed.promise;
      if (events.filter(({ event }) => event === kind).length >= times) return;
      if (events.some(({ event }) => event === "gone"))
        throw new Error(
          `the fake runner went before ${kind}, after ${JSON.stringify(events.map(({ event }) => event))}:\n${errorOutput}`,
        );
      await next;
    }
  };
  const ending = async () => {
    child.stdin.end();
    await heard("eof");
    await heard("gone");
    return {
      events: events.map(({ event }) => event),
      code: await exited,
      errorOutput,
    };
  };
  return { directory, child, events, written, order, heard, ending };
}

/** [`start`], with the only reader of its stdout gone once it has said `window`. */
async function startUnread() {
  const fake = await start();
  expect(JSON.parse(await fake.written(1))).toEqual({ type: "window" });
  fake.child.stdout.destroy();
  await once(fake.child.stdout, "close");
  return fake;
}

test("a fake runner that cannot answer a load still hears the end of its input", async () => {
  const { directory, child, heard, ending } = await startUnread();
  const bundle = join(directory, "bundle.js");
  writeFileSync(bundle, "");
  child.stdin.write(
    `${JSON.stringify({ type: "load", session: 1, bundle })}\n`,
  );
  // Its answers to the load were written in the same turn as this event.
  await heard("load");
  expect(await ending()).toEqual({
    events: ["spawned", "load", "eof", "gone"],
    code: 0,
    errorOutput: "",
  });
});

test("a fake runner that cannot say bye still exits 0 after the end of its input", async () => {
  const { ending } = await startUnread();
  expect(await ending()).toEqual({
    events: ["spawned", "eof", "gone"],
    code: 0,
    errorOutput: "",
  });
});

test("a fake runner says it takes refreshes and answers each as it is told", async () => {
  const { directory, child, events, written, order, heard, ending } =
    await start();
  expect(parseRunnerLine(await written(0))).toMatchObject({
    type: "hello",
    takesRefreshes: true,
  });
  const answers: readonly RefreshAnswer[] = [
    { type: "refreshed", result: "{}" },
    { type: "refreshed" },
    { type: "refresh_failed", reason: "failed", message: "thrown" },
    { type: "refresh_failed", reason: "superseded", message: "a newer one" },
    { type: "refresh_failed", reason: "replaced", message: "a load" },
    { type: "refresh_failed", reason: "stopped", message: "gone" },
    { type: "refresh_failed", reason: "not_running", message: "not there" },
    { type: "refresh_failed", reason: "unreadable", message: "no file" },
  ];
  const asked = answers.map((_, index) => ({
    session: 4,
    refresh: index + 10,
    bundle: join(directory, `refresh.${index}.js`),
    source: `refresh(${index})`,
  }));
  for (const { source, ...refresh } of asked) {
    writeFileSync(refresh.bundle, source);
    child.stdin.write(formatCommand({ type: "refresh", ...refresh }));
  }
  expect(JSON.parse(await written(1))).toEqual({ type: "window" });
  await heard("refresh", asked.length);
  expect(events.slice(1)).toEqual(
    asked.map((refresh) => ({ event: "refresh", ...refresh })),
  );
  for (const answer of answers) order({ order: "answer_refresh", answer });
  for (const [index, answer] of answers.entries())
    expect(parseRunnerLine(await written(2 + index))).toEqual({
      session: 4,
      refresh: index + 10,
      ...(answer.type === "refreshed"
        ? { result: null }
        : { truncated: false }),
      ...answer,
    });
  expect((await ending()).code).toBe(0);
});
