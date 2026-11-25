import { chmodSync, existsSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, onTestFinished, test } from "vitest";
import {
  DevRun,
  type InstalledCli,
  installCli,
  tansyFiles,
} from "./dev-run.test-helper.js";
import { ErrorScreen } from "./error-screen.js";
import type { MappedError } from "./mapped-error.js";
import { startRunner } from "./runner-process.js";
import { screenData } from "./screen-data.js";
import type { SessionInput } from "./session.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// The built CLI with the real runner, real engines and the headless renderer in place of a
// window. Every wait is for printed text; the test asserts no time.

const ENTRY = "src/index.tsx";

/** What `cargo test` built: `tansy-runner --dev` without its window. */
const RUNNER = resolve(
  fileURLToPath(new URL("../../..", import.meta.url)),
  process.env.CARGO_TARGET_DIR ?? "target",
  "debug/tansy-runner-headless",
);

// `pnpm check` runs cargo first, so the runner must be there; a TypeScript run alone may
// have no Rust build.
const missing =
  !existsSync(RUNNER) && process.env.npm_lifecycle_event !== "check";

let cli: InstalledCli;

beforeAll(async () => {
  cli = await installCli();
});

afterAll(() => cli.remove());

/** The real runner, whose lines also go to the CLI's stderr as they are. */
function loudRunner(): string {
  const path = join(temporaryDirectory(), "runner");
  writeFileSync(path, `#!/bin/sh\n"${RUNNER}" "$@" | tee /dev/stderr\n`);
  chmodSync(path, 0o755);
  return path;
}

test("the error screen is drawn by the real runner until the app is fixed", async ({
  skip,
}) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const app = (row: string) => `
import { render, Text, View } from "tansy";
function Row() {
  ${row}
}
render(<View><Row /></View>);
`;
  const run = await DevRun.start(cli, {
    files: { [ENTRY]: app("return <Text>one</Text>;") },
    runner: loudRunner(),
    tansy: true,
  });
  onTestFinished(() => run.dispose());
  const applied = (session: number) =>
    run.printed(`{"type":"applied","session":${session}}`);
  await applied(1);
  await run.printed(`Loaded ${ENTRY}.`);

  // An uncaught React error: reported once, with its name.
  run.write(ENTRY, app('throw new TypeError("row 2");'));
  await run.printed(`Uncaught exception: TypeError: row 2

  ${ENTRY}:4:`);
  await run.printed("  React component stack:\n    at Row ");
  await applied(3);
  expect(run.output).not.toContain("Tansy React error");

  run.write(ENTRY, app("return <Text>two</Text>;"));
  await applied(4);
  await run.printed(`Reloaded ${ENTRY}.`);

  // An error of the script itself, a rejection, a rejected batch and a build error, with
  // whatever the app makes of them.
  const hostile = String.raw`"\0\ud800\u001b[31m" + "x".repeat(1 << 20)`;
  for (const [index, source] of [
    `throw new Error(${hostile});`,
    `Promise.reject(new Error(${hostile}));`,
    "globalThis.__tansy.commit({ nonsense: 1 });",
    "const broken: number = ;",
  ].entries()) {
    const isBuild = source.startsWith("const");
    const session = 4 + index * 2 + (isBuild ? 1 : 2);
    run.write(ENTRY, source);
    await applied(session);
  }
  run.write(ENTRY, app("return <Text>three</Text>;"));
  await applied(12);
  expect(run.output).not.toContain("The error screen");
  expect(run.output).not.toContain("[runner]");

  run.signal("SIGINT");
  expect(await run.ended).toEqual({ code: 130, signal: null });
});

test("no data makes the real runner refuse the error screen", async ({
  skip,
}) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const hostile = "\0\u001b]0;x\u0007\ud800\u202e\u2028 </script> \udc00\r";
  const wide = `${hostile}${"\uFFFD".repeat(20_000)}`;
  const location = { file: wide, line: 2, column: 5 };
  const frames = Array.from({ length: 10_000 }, () => ({
    name: wide,
    location,
    note: null,
    framework: false,
  }));
  const error: MappedError = {
    kind: "exception",
    title: wide,
    message: `${hostile}${"m".repeat(1 << 20)}`,
    frames,
    excerpt: {
      location,
      firstLine: 1,
      lines: Array.from({ length: 100 }, () => wide),
      caret: 4_000,
    },
    componentStack: frames,
    truncated: true,
  };
  const app = fileURLToPath(
    new URL("../../../examples/counter", import.meta.url),
  );
  const screen = new ErrorScreen({ app, entry: join(app, ENTRY) });
  onTestFinished(() => screen.dispose());
  const bundle = join(temporaryDirectory(), "error.1.js");
  const errors = Array.from({ length: 100 }, () => error);
  writeFileSync(bundle, await screen.build(screenData(errors)));

  const lines: string[] = [];
  const ended = Promise.withResolvers<SessionInput>();
  const runner = startRunner(RUNNER, ["--dev"], (input) => {
    if (input.type !== "runner_line") return ended.resolve(input);
    lines.push(JSON.parse(input.line).type);
    if (lines.at(-1) === "applied") runner.send({ type: "quit" });
    if (lines.at(-1) === "stopped") runner.send({ type: "quit" });
  });
  onTestFinished(() => runner.kill());
  runner.send({ type: "load", session: 1, bundle });
  expect(await ended.promise).toEqual({
    type: "runner_exited",
    code: 0,
    signal: null,
  });
  expect(lines).toEqual([
    "hello",
    "window",
    "started",
    "loaded",
    "applied",
    "bye",
  ]);
});

test("tansy dev drives the real runner", async ({ skip }) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: 'console.log("first", process.env.NODE_ENV);',
      ...tansyFiles(),
    },
    args: ["--title", "Real", "--width", "320"],
    runner: RUNNER,
  });
  onTestFinished(() => run.dispose());
  await run.printed("[log] first development");
  await run.printed(`Loaded ${ENTRY}.`);

  run.write(ENTRY, 'setInterval(() => {}, 1);\nconsole.warn("second");');
  await run.printed("[warn] second");
  await run.printed(`Reloaded ${ENTRY}.`);

  run.write(
    ENTRY,
    'function fail() {\n  throw new TypeError("row 2");\n}\nfail();',
  );
  await run.printed("Uncaught exception");
  await run.printed("TypeError: row 2");
  await run.printed(`at fail (${ENTRY}:2:`);

  run.write(ENTRY, "for (;;) {}");
  run.write(ENTRY, 'console.log("fixed");');
  await run.printed("[log] fixed");
  expect(run.output).not.toContain("[runner]");

  run.signal("SIGINT");
  expect(await run.ended).toEqual({ code: 130, signal: null });
});

test("the real runner refuses another tansy", async ({ skip }) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: 'console.log("first");',
      ...tansyFiles({ protocol: 1, hostInterface: 2 }),
    },
    runner: RUNNER,
  });
  onTestFinished(() => run.dispose());
  expect(await run.ended).toEqual({ code: 1, signal: null });
  expect(run.errorOutput).toContain(
    "needs protocol 1 with host interface 2; install",
  );
  expect(run.output).not.toContain("first");
});
