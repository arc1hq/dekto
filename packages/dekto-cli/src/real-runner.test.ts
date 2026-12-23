import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { afterAll, beforeAll, expect, onTestFinished, test } from "vitest";
import { bundleOptions } from "./bundler.js";
import {
  DevRun,
  dektoFiles,
  type InstalledCli,
  installCli,
} from "./dev-run.test-helper.js";
import type { ScreenSourceLine } from "./error-screen/data.js";
import { fitExcerpt } from "./error-screen/excerpt-fit.js";
import { ErrorScreen } from "./error-screen.js";
import type { MappedError } from "./mapped-error.js";
import {
  loudRunner,
  missing,
  RUNNER,
  runScripts,
} from "./real-runner.test-helper.js";
import { startRunner } from "./runner-process.js";
import { screenData } from "./screen-data.js";
import type { SessionInput } from "./session.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// The built CLI with the real runner, real engines and the headless renderer in place of a
// window. Every wait is for printed text; the test asserts no time.

const ENTRY = "src/index.tsx";

let cli: InstalledCli;

beforeAll(async () => {
  cli = await installCli();
});

afterAll(() => cli.remove());

test("the error screen is drawn by the real runner until the app is fixed", async ({
  skip,
}) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const app = (row: string) => `
import { render, Text, View } from "@dekto/core";
function Row() {
  ${row}
}
render(<View><Row /></View>);
`;
  const run = await DevRun.start(cli, {
    files: { [ENTRY]: app("return <Text>one</Text>;") },
    // Every bundle is loaded, so each has a session of its own.
    args: ["--no-fast-refresh"],
    runner: loudRunner(),
    dekto: true,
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
  expect(run.output).not.toContain("Dekto React error");

  run.write(ENTRY, app("return <Text>two</Text>;"));
  await applied(4);
  await run.printed(`Reloaded ${ENTRY}.`);

  // An error of the script itself, a rejection, a rejected batch and a build error, with
  // whatever the app makes of them.
  const hostile = String.raw`"\0\ud800\u001b[31m" + "x".repeat(1 << 20)`;
  for (const [index, source] of [
    `throw new Error(${hostile});`,
    `Promise.reject(new Error(${hostile}));`,
    "globalThis.__dekto.commit({ nonsense: 1 });",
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

test("an error in React's own code names React's own lines", async ({
  skip,
}) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: `
import { render, Text } from "@dekto/core";
function Row() {
  const when = { year: 2026 };
  return <Text>{when as unknown as string}</Text>;
}
render(<Row />);
`,
    },
    runner: RUNNER,
    dekto: true,
  });
  onTestFinished(() => run.dispose());
  await run.printed(
    "  React component stack:\n    at Text\n    at Text\n    at Row",
  );
  const frames = [
    ...run.output.matchAll(
      /^ {4}at (\w+) \((.*react-reconciler\.development\.js):(\d+):(\d+)\)$/gm,
    ),
  ];
  expect(frames.map(([, name]) => name)).toEqual(
    expect.arrayContaining([
      "throwOnInvalidObjectTypeImpl",
      "reconcileChildFibersImpl",
      "performUnitOfWork",
    ]),
  );
  for (const [frame, name, file, line, column] of frames) {
    const source = readFileSync(join(run.app, file ?? ""), "utf8").split("\n");
    // At code, below the start of the function of that name.
    const above = source.slice(0, Number(line)).reverse();
    expect([
      frame,
      above.some((text) => text.includes(`function ${name}(`)),
    ]).toEqual([frame, true]);
    expect(source[Number(line) - 1]?.[Number(column) - 1]).toMatch(/\S/);
  }
  expect(run.output).toContain(`
  > 3887 |           "). If you meant to render a collection of children, use an array instead."
         |           ^
    3888 |       );
`);
});

test("a style the app gave that Dekto refuses is shown at the app's element", async ({
  skip,
}) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: `
import { render, Text } from "@dekto/core";
function Greeting() {
  return <Text style={{ fontFamily: "Georgai" }}>Hello</Text>;
}
render(<Greeting />);
`,
    },
    runner: RUNNER,
    dekto: true,
  });
  onTestFinished(() => run.dispose());
  // The code and the first frame are the app's, and the message says what it would take.
  await run.printed(`Uncaught exception: TypeError: Text style.fontFamily: invalid value Georgai; it takes "system", "monospace" or a family in assets/fonts, which has none

  ${ENTRY}:4:11
    3 | function Greeting() {
  > 4 |   return <Text style={{ fontFamily: "Georgai" }}>Hello</Text>;
      |           ^
    5 | }

    at Greeting (${ENTRY}:4:11)
`);
});

test("a commit over the operation limit is reported once, with how many it needed", async ({
  skip,
}) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: `
import { render, Text } from "@dekto/core";
render(<Text>{Array.from({ length: 50_000 }, () => "x")}</Text>);
`,
    },
    runner: RUNNER,
    dekto: true,
  });
  onTestFinished(() => run.dispose());
  // The renderer's own line would come before the stop.
  await run.printed(
    "JavaScript stopped: Dekto refused an update the app sent: one commit needs ",
  );
  expect(run.output).toMatch(
    /one commit needs 100\d{3} native operations; native takes 100000\. Use a windowed List/,
  );
  expect(run.output.split("native operations").length).toBe(2);
  expect(run.output).not.toContain("array entries");
  expect(run.output).not.toContain("Dekto commit failed");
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
      // The second is that of the place, which is cut.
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

test("the real engine cuts a source line as Node does, without Intl", async ({
  skip,
}) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const places = [
    "const total = orders.reduce((sum, order) => sum + order.lines.length, 0«;",
    `${" ".repeat(90)}return «thing;`,
    `${" ".repeat(60)}${"MWmw%@&Zz;'[]{}".repeat(8)}«name = \\;`,
    `${"日本語é\u{1F600}Ж".repeat(30)}«x`,
    `…${"\u{1F600}".repeat(60)}«`,
    "«",
  ];
  const excerpts = places.map((source): ScreenSourceLine[] => {
    const before = source.slice(0, source.indexOf("«"));
    const marked = source.slice(before.length + 1);
    const line = (text: string, mark: ScreenSourceLine["mark"]) => ({
      number: "1234",
      text,
      mark,
    });
    return [
      line(" ".repeat(60), null),
      line(before + marked, { before, marked: marked.slice(0, 4) }),
      line(`${" ".repeat(62)}}`, null),
    ];
  });
  const cases = [0, 320, 400, 640].flatMap((window) =>
    excerpts.map((lines) => ({ lines, window })),
  );
  const screenSource = fileURLToPath(
    new URL("./error-screen/excerpt-fit.ts", import.meta.url),
  );
  const { outputFiles } = await build({
    ...bundleOptions({
      entry: screenSource,
      outfile: "app.js",
      production: false,
      write: false,
    }),
    entryPoints: [],
    stdin: {
      contents: `
import { fitExcerpt } from ${JSON.stringify(screenSource)};
console.log(typeof Intl);
for (const { lines, window } of ${JSON.stringify(cases)})
  console.log(JSON.stringify(fitExcerpt(lines, window)));
setTimeout(() => console.log("end"), 0);`,
      resolveDir: temporaryDirectory(),
    },
    sourcemap: false,
  });
  const { texts, problems } = await runScripts([outputFiles?.[0]?.text ?? ""]);
  expect(problems).toEqual([]);
  expect(texts).toEqual([
    "undefined",
    ...cases.map(({ lines, window }) =>
      JSON.stringify(fitExcerpt(lines, window)),
    ),
  ]);
  // Some were cut and some were not, so both were compared.
  const whole = cases.map(
    ({ lines, window }) => fitExcerpt(lines, window) === lines,
  );
  expect(new Set(whole)).toEqual(new Set([true, false]));
});

test("dekto dev drives the real runner", async ({ skip }) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: 'console.log("first", process.env.NODE_ENV);',
      ...dektoFiles(),
    },
    args: ["--no-fast-refresh", "--title", "Real", "--width", "320"],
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

test("the real runner refuses another dekto", async ({ skip }) => {
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const run = await DevRun.start(cli, {
    files: {
      [ENTRY]: 'console.log("first");',
      ...dektoFiles({ protocol: 1, hostInterface: 2 }),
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
