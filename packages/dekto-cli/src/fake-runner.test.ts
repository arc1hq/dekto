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
  type RunnerEvent,
  SOCKET_VARIABLE,
} from "./fake-runner.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// The fake runner on its own, with nobody reading its stdout: what a killed CLI leaves it.
// The tests of `dekto dev` measure the CLI only if the fake survives that.

const SCRIPT = fileURLToPath(
  new URL("./fake-runner.test-helper.ts", import.meta.url),
);

/** Starts the fake runner and closes the only reader of its stdout once it has said `window`. */
async function startUnread() {
  const directory = temporaryDirectory();
  const socketPath = join(directory, "runner.sock");
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(socketPath, resolve));
  const events: RunnerEvent[] = [];
  let changed = Promise.withResolvers<void>();
  const received = (event: RunnerEvent) => {
    events.push(event);
    changed.resolve();
    changed = Promise.withResolvers();
  };
  server.once("connection", (socket: Socket) => {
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
  await new Promise<void>((resolve, reject) => {
    createInterface({ input: child.stdout }).on("line", (line) => {
      if (JSON.parse(line).type === "window") resolve();
    });
    void exited.then(() => reject(new Error(`no window:\n${errorOutput}`)));
  });
  child.stdout.destroy();
  await once(child.stdout, "close");

  const heard = async (kind: RunnerEvent["event"]): Promise<void> => {
    for (;;) {
      const next = changed.promise;
      if (events.some(({ event }) => event === kind)) return;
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
  return { directory, child, heard, ending };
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
