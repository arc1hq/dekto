import {
  existsSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  afterAll,
  beforeAll,
  describe,
  expect,
  onTestFinished,
  test,
} from "vitest";
import {
  DevRun,
  type DevRunOptions,
  dektoFiles,
  type InstalledCli,
  installCli,
} from "./dev-run.test-helper.js";
import { writeFakeRunner } from "./fake-runner.test-helper.js";
import { DEKTO_RUNNER, DEKTO_VERSION } from "./package.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// Real processes: the built CLI, esbuild's watcher and a fake runner. Every wait is for an
// observed event; the tests assert no time.

const ENTRY = "src/index.tsx";
const CACHE = "node_modules/.cache/dekto/dev";

/** Where the module types go by default, relative to the app. */
const TYPES = "src/native-modules.d.ts";

/** What a runner with the modules of fixtures/module-types prints for `--module-types`. */
const EXAMPLE_TYPES = fileURLToPath(
  new URL("../../../fixtures/module-types/example.json", import.meta.url),
);

/** The declaration file rendered from `EXAMPLE_TYPES`: files 2, settings 1, legacy 3. */
const GOLDEN_TYPES = readFileSync(
  new URL(
    "../../../fixtures/module-types/example.d.ts.golden",
    import.meta.url,
  ),
  "utf8",
);

/** The modules the example's runner states in its `hello`. */
const EXAMPLE_MODULES = { files: 2, settings: 1, legacy: 3 };

/** A package.json whose `"dekto".native` needs `modules`. */
function nativeApp(modules: Readonly<Record<string, number>>): string {
  return JSON.stringify({ dekto: { native: { crate: "native", modules } } });
}

/** The fake runner, answering `--module-types` with the example's types, or as an older runner. */
function typesRunner(answers = true): string {
  const directory = temporaryDirectory();
  return answers
    ? writeFakeRunner(directory, EXAMPLE_TYPES)
    : writeFakeRunner(directory);
}

/** The warning for files 2 when package.json needs files 1. */
const NEWER_FILES = `The app's runner has files 2, but package.json "dekto".native needs only files 1; the types in ${TYPES} are files 2's, so a bundle that uses what files 2 added fails on a runner with files 1. Raise "dekto".native.modules.files to 2, or use only what files 1 has.\n`;

let cli: InstalledCli;

beforeAll(async () => {
  cli = await installCli();
});

afterAll(() => cli.remove());

/**
 * Every save loads the app: the fake runner answers that by itself. What Fast Refresh does with
 * saves is in fast-refresh.test.ts.
 */
async function start(options: DevRunOptions): Promise<DevRun> {
  const run = await DevRun.start(cli, {
    ...options,
    args: ["--no-fast-refresh", ...(options.args ?? [])],
  });
  onTestFinished(() => run.dispose());
  return run;
}

// The fake runner is a shell script and a Unix socket; `dekto dev` supports macOS only.
describe.skipIf(process.platform === "win32")("dekto dev", () => {
  test("loads the app, reloads each edit and keeps only bundles that are in use", async () => {
    const run = await start({
      files: {
        [ENTRY]:
          'import { text } from "./text.js"; console.log(text, process.env.NODE_ENV);',
        "src/text.ts": 'export const text: string = "first";',
        "package.json": JSON.stringify({
          dekto: { title: "From config", width: 640 },
        }),
      },
      args: ["--title", "From flag", "--titlebar", "transparent:40"],
    });
    expect((await run.event("spawned")).args).toEqual([
      "--dev",
      "--title",
      "From flag",
      "--width",
      "640",
      "--titlebar",
      "transparent:40",
    ]);
    const first = await run.loadWith('"first"');
    expect(first).toMatchObject({
      session: 1,
      bundle: join(run.app, CACHE, `run-${run.pid}`, "app.1.js"),
      assets: null,
      source: expect.stringContaining('"development"'),
    });
    // With --no-fast-refresh it is a bundle as before, and nobody is told that it is off.
    expect(first.source).not.toContain("__dektoHot");
    expect(run.output).not.toContain("Fast Refresh");
    await run.printed(`Loaded ${ENTRY}.`);
    expect(run.output).toMatch(/^Built src\/index\.tsx in \d+ ms\.$/m);

    run.write("src/text.ts", 'export const text: string = "second";');
    const second = await run.loadWith('"second"');
    expect(second.session).toBe(2);
    await run.printed(`Reloaded ${ENTRY}.`);

    run.write("src/text.ts", 'export const text: string = "third";');
    await run.loadWith('"third"');
    run.write("src/text.ts", 'export const text: string = "fourth";');
    const fourth = await run.loadWith('"fourth"');
    expect(fourth.session).toBe(4);
    // The fifth load is sent only after the answers to the fourth, so by then the runner
    // has left the first two behind.
    run.write("src/text.ts", 'export const text: string = "fifth";');
    const fifth = await run.loadWith('"fifth"');
    expect(existsSync(first.bundle)).toBe(false);
    expect(existsSync(second.bundle)).toBe(false);
    expect(existsSync(fourth.bundle)).toBe(true);
    expect(existsSync(fifth.bundle)).toBe(true);

    run.signal("SIGTERM");
    await run.event("quit");
    expect(await run.ended).toEqual({ code: 143, signal: null });
    expect(readdirSync(join(run.app, CACHE))).toEqual([]);
  });

  test("a first build that fails says where, and its fix loads", async () => {
    const run = await start({
      files: { [ENTRY]: "const broken: number = ;\n" },
    });
    await run.printed("The build failed. Waiting for a fix.");
    expect(run.output).toContain('Unexpected ";"');
    expect(run.output).toContain("src/index.tsx:1:24");
    expect(run.output).not.toContain("Built");
    run.write(ENTRY, 'console.log("fixed");');
    expect((await run.loadWith('"fixed"')).session).toBe(1);
  });

  test("without a dekto for the error screen, errors are shown in the terminal only", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("one");' } });
    await run.loadWith('"one"');
    run.write(ENTRY, "console.log(");
    await run.printed("The build failed. Waiting for a fix.");
    await run.printed("The error screen cannot be built (Could not resolve");
    await run.printed("; errors are shown in the terminal only.");
    run.write(ENTRY, 'console.log("two");');
    expect((await run.loadWith('"two"')).session).toBe(2);
    rmSync(join(run.app, ENTRY));
    await run.printed("The build failed. Waiting for a fix.", 2);
    run.write(ENTRY, 'console.log("three");');
    expect((await run.loadWith('"three"')).session).toBe(3);
    expect(run.output.split("The error screen")).toHaveLength(2);
  });

  test("the error screen replaces the app until a fix, for a build and for a failure", async () => {
    const run = await start({
      files: { [ENTRY]: 'console.log("one");' },
      dekto: true,
    });
    await run.loadWith('"one"');
    await run.printed(`Loaded ${ENTRY}.`);

    run.write(ENTRY, "const broken: number = ;\n");
    const build = await run.loadWith("Build error");
    expect(build).toMatchObject({
      session: 2,
      bundle: join(run.app, CACHE, `run-${run.pid}`, "error.1.js"),
      assets: null,
    });
    expect(build.source.includes('Unexpected ";"')).toBe(true);
    expect(build.source.includes("src/index.tsx:1:24")).toBe(true);
    expect(build.source.includes('"one"')).toBe(false);
    run.write(ENTRY, 'console.log("two");');
    const fixed = await run.loadWith('"two"');
    expect(fixed.session).toBe(3);
    await run.printed(`Reloaded ${ENTRY}.`);

    const fail = (session: number, message: string) =>
      run.order({
        order: "write",
        line: JSON.stringify({
          type: "exception",
          session,
          message,
          stack: `    at global code (${fixed.bundle}:3:11)\n`,
          rejection: false,
        }),
      });
    fail(3, "Error: first");
    fail(3, "Error: second");
    const failure = await run.loadWith("Uncaught exception");
    expect(failure).toMatchObject({
      session: 4,
      bundle: join(run.app, CACHE, `run-${run.pid}`, "error.2.js"),
    });
    expect(failure.source.includes("Error: first")).toBe(true);
    expect(failure.source.includes("Error: second")).toBe(false);
    expect(failure.source.includes("src/index.tsx:1")).toBe(true);
    await run.printed("Error: second");

    // A screen that fails is one sentence, and no screen follows.
    fail(4, "Error: of the screen");
    await run.printed(
      "The error screen failed (Error: of the screen); errors are shown in the terminal only.\n",
    );
    run.write(ENTRY, 'console.log("three");');
    expect((await run.loadWith('"three"')).session).toBe(5);
    expect(existsSync(build.bundle)).toBe(false);
    run.signal("SIGTERM");
    expect(await run.ended).toEqual({ code: 143, signal: null });
    expect(readdirSync(join(run.app, CACHE))).toEqual([]);
  });

  test("a first build that fails is on the error screen too", async () => {
    const run = await start({
      files: { [ENTRY]: "console.log(" },
      dekto: true,
    });
    expect((await run.loadWith("Build error")).session).toBe(1);
    run.write(ENTRY, 'console.log("fixed");');
    expect((await run.loadWith('"fixed"')).session).toBe(2);
    await run.printed(`Loaded ${ENTRY}.`);
  });

  test("removes the bundles of an earlier run and nothing else", async () => {
    // No process has this number: macOS stops below 100,000, Linux at 2^22.
    const stale = `${CACHE}/run-999999999`;
    const run = await start({
      files: {
        [ENTRY]: 'console.log("app");',
        [`${stale}/app.7.js`]: "stale",
        [`${CACHE}/notes.txt`]: "kept",
      },
    });
    await run.event("load");
    expect(readdirSync(join(run.app, CACHE)).sort()).toEqual([
      "notes.txt",
      `run-${run.pid}`,
    ]);
  });

  test("two runs of one app leave each other's bundles alone", async () => {
    const first = await start({ files: { [ENTRY]: 'console.log("app");' } });
    const { bundle } = await first.event("load");
    const second = await start({ files: {}, beside: first });
    const other = await second.event("load");
    expect(other.bundle).not.toBe(bundle);
    expect(readFileSync(bundle, "utf8")).toContain('"app"');
    second.signal("SIGTERM");
    expect(await second.ended).toEqual({ code: 143, signal: null });
    expect(existsSync(other.bundle)).toBe(false);
    expect(readFileSync(bundle, "utf8")).toContain('"app"');
  });

  test("a cache directory that cannot be written to is one sentence", async () => {
    const run = await start({
      files: { [ENTRY]: 'console.log("app");', "node_modules/.cache": "" },
    });
    expect(await run.ended).toEqual({ code: 1, signal: null });
    const cache = join(run.app, CACHE);
    expect(run.output).toBe(
      `dekto: cannot create ${cache}/run-${run.pid} for the bundles (ENOTDIR); make ${cache} a directory you can write to\n`,
    );
  });

  test("a failure names the author's source, also one of the bundle before", async () => {
    const run = await start({
      files: {
        [ENTRY]: `function boom(): never {
  throw new Error("no");
}
console.log("first", boom);
`,
      },
    });
    const first = await run.loadWith('"first"');
    /** A frame in the engine's format at the first `code` in a bundle. */
    const frame = (load: typeof first, code: string) => {
      const before = load.source.slice(0, load.source.indexOf(code));
      const column = before.length - before.lastIndexOf("\n");
      return `    at boom (${load.bundle}:${before.split("\n").length}:${column})\n`;
    };
    const fail = (load: typeof first, message: string) =>
      run.order({
        order: "write",
        line: JSON.stringify({
          type: "exception",
          session: load.session,
          message,
          stack: frame(load, 'Error("no")'),
          rejection: false,
        }),
      });
    fail(first, "early");
    await run.printed("at boom (src/index.tsx:2:13)");
    run.write(
      ENTRY,
      `// One line more.
function boom(): never {
  throw new Error("no");
}
console.log("second", boom);
`,
    );
    const second = await run.loadWith('"second"');
    await run.printed("Reloaded");
    fail(second, "later");
    await run.printed("at boom (src/index.tsx:3:13)");
    fail(first, "late");
    await run.printed("at boom (src/index.tsx:2:13)\n", 2);
    const late = run.output.slice(run.output.indexOf(": late\n"));
    expect(late).toBe(`\
: late

  src/index.tsx:2:13
    1 | function boom(): never {
  > 2 |   throw new Error("no");
      |             ^
    3 | }

    at boom (src/index.tsx:2:13)
`);
    const text = `caught: Error: no\n${frame(second, 'Error("no")')}`;
    run.order({
      order: "write",
      line: JSON.stringify({
        type: "console",
        session: 2,
        level: "warn",
        text,
      }),
    });
    run.order({
      order: "write",
      line: JSON.stringify({
        type: "console",
        session: 2,
        level: "warn",
        text: "next",
      }),
    });
    await run.printed(
      "[warn] caught: Error: no\n    at boom (src/index.tsx:3:13)\n[warn] next\n",
    );
  });

  test("text from the app and the runner cannot drive the terminal", async () => {
    const evil = "\u001b]0;title\u0007\u009b2J";
    const entry = `src/${evil}.tsx`;
    const run = await start({
      files: { [entry]: 'console.log("app");' },
      args: [entry],
    });
    await run.event("load");
    await run.printed("Loaded");
    for (const message of [
      { type: "console", session: 1, level: "log", text: evil },
      { type: "console", session: 1, level: "error", text: evil },
      { type: "diagnostic", text: evil },
      { type: "stopped", session: 1, reason: "engine", detail: evil },
      {
        type: "exception",
        session: 1,
        message: evil,
        stack: `    at ${evil} (${evil}:1:2)`,
        rejection: false,
      },
      { type: "load_failed", session: 1, message: evil },
    ])
      run.order({ order: "write", line: JSON.stringify(message) });
    run.order({ order: "write", line: `${evil} free text` });
    run.order({ order: "write", line: "\u001bend" });
    await run.printed("end\n");
    // What went to stderr may arrive after it.
    await run.printed("]0;title2J", 9);
    expect(run.output).not.toMatch(/(?![\n\t])\p{Cc}/u);
    run.write(entry, "broken(");
    await run.printed("The build failed.");
    expect(run.output).not.toMatch(/(?![\n\t])\p{Cc}/u);
  });

  test("names the assets directory and reloads when an asset changes", async () => {
    const run = await start({
      files: {
        [ENTRY]: 'console.log("app");',
        "assets/icons/logo.png": "before",
      },
    });
    const first = await run.event("load");
    expect(first.assets).toBe(join(run.app, "assets"));
    run.write("assets/icons/logo.png", "after the change");
    expect((await run.event("load")).session).toBe(2);
    run.write("assets/second.png", "new");
    expect((await run.event("load")).session).toBe(3);
  });

  test("follows every way to save a file, and files that come and go", async () => {
    const run = await start({
      files: {
        [ENTRY]: 'import { text } from "./parts/text.js"; console.log(text);',
        "src/parts/text.ts": 'export const text: string = "first";',
      },
    });
    await run.loadWith('"first"');
    const text = join(run.app, "src/parts/text.ts");
    // In place, and in place of the file.
    writeFileSync(text, 'export const text: string = "in place";');
    await run.loadWith('"in place"');
    run.write("src/parts/text.ts", 'export const text: string = "renamed";');
    await run.loadWith('"renamed"');

    rmSync(text);
    await run.printed("The build failed. Waiting for a fix.");
    run.write("src/parts/text.ts", 'export const text: string = "again";');
    await run.loadWith('"again"');

    // A directory that moves is one event for the system.
    const moved = join(run.app, "src/moved");
    renameSync(join(run.app, "src/parts"), moved);
    await run.printed("The build failed. Waiting for a fix.", 2);
    writeFileSync(
      join(moved, "text.ts"),
      'export const text: string = "back";',
    );
    renameSync(moved, join(run.app, "src/parts"));
    await run.loadWith('"back"');

    // A file that an import adds, before and after the import is there.
    run.write("src/early.ts", 'export const early: string = "early";');
    run.write(ENTRY, 'import { early } from "./early.js"; console.log(early);');
    await run.loadWith('"early"');
    run.write("src/early.ts", 'export const early: string = "edited";');
    await run.loadWith('"edited"');
    run.write(ENTRY, 'import { late } from "./late.js"; console.log(late);');
    await run.printed("The build failed. Waiting for a fix.", 3);
    run.write("src/late.ts", 'export const late: string = "late";');
    await run.loadWith('"late"');
  });

  test("follows a linked package outside the app, also while the first build fails", async () => {
    const run = await start({
      files: {
        [ENTRY]: 'import { text } from "shared"; console.log(text);',
        "../shared/package.json":
          '{"name":"shared","exports":"./src/index.ts"}',
        "../shared/src/index.ts": "export const text: string = ;",
        "../shared/src/unused.ts": "",
      },
      links: { shared: "../shared" },
    });
    await run.printed("The build failed. Waiting for a fix.");
    run.write("../shared/src/index.ts", 'export const text = "fixed";');
    await run.loadWith('"fixed"');
    run.write("../shared/src/index.ts", 'export const text = "edited";');
    expect((await run.loadWith('"edited"')).session).toBe(2);
  });

  test("a save that arrives while the runner is busy becomes one load of the newest bundle", async () => {
    const run = await start({
      files: { [ENTRY]: 'console.log("one");' },
      manual: true,
    });
    await run.event("spawned");
    const write = (message: object) =>
      run.order({ order: "write", line: JSON.stringify(message) });
    write({ type: "hello", line_protocol: 1 });
    write({ type: "window" });
    expect((await run.event("load")).source).toContain('"one"');
    // The runner does not answer, so nothing is sent until it does.
    run.write(ENTRY, 'console.log("two");');
    await run.printed("Built ", 2);
    run.write(ENTRY, 'console.log("three");');
    await run.printed("Built ", 3);
    write({ type: "started", session: 1 });
    const load = await run.event("load");
    expect(load.session).toBe(2);
    expect(load.source).toContain('"three"');
  });

  test("Reload in the window loads the bundle again, though the command has no terminal", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("one");' } });
    const first = await run.loadWith('"one"');
    await run.printed(`Loaded ${ENTRY}.`);
    run.order({ order: "write", line: '{"type":"reload"}' });
    const again = await run.event("load");
    expect(again).toEqual({ ...first, session: 2 });
    await run.printed(`Reloaded ${ENTRY}.`);
    // Nothing was built for it.
    expect(run.output.match(/^Built /gm)).toHaveLength(1);
  });

  test("the runner's native modules are printed once, after its hello", async () => {
    const run = await start({
      files: { [ENTRY]: 'console.log("one");' },
      manual: true,
    });
    await run.event("spawned");
    const write = (message: object) =>
      run.order({ order: "write", line: JSON.stringify(message) });
    write({
      type: "hello",
      line_protocol: 1,
      modules: { ticker: 1, greeting: 1 },
    });
    write({ type: "window" });
    await run.event("load");
    write({ type: "loaded", session: 1 });
    await run.printed("Loaded");
    run.write(ENTRY, 'console.log("two");');
    await run.event("load");
    write({ type: "loaded", session: 2 });
    await run.printed("Reloaded");
    expect(run.output.split("Runner modules:")).toHaveLength(2);
    expect(run.output).toContain("Runner modules: greeting 1, ticker 1.\n");
  });

  describe("the dev app", () => {
    const NOTES = JSON.stringify({
      dekto: { app: "com.example.notes", name: "Notes" },
    });
    const BUNDLE = "node_modules/.cache/dekto/dev-app.noindex/Notes Dev.app";

    test("an app with an id starts the runner through it, with the same arguments", async ({
      skip,
    }) => {
      skip(process.platform !== "darwin", "the dev app is a macOS app");
      const run = await start({
        files: { [ENTRY]: 'console.log("app");', "package.json": NOTES },
      });
      const spawned = await run.event("spawned");
      expect(spawned.executable).toBe(
        join(run.app, BUNDLE, "Contents/MacOS/dekto-runner"),
      );
      expect(spawned.args).toEqual(["--dev", "--app", "com.example.notes"]);
      expect(readlinkSync(spawned.executable)).toBe(cli.fakeRunner);
      await run.printed(`Loaded ${ENTRY}.`);
      expect(run.errorOutput).toBe("");
    });

    test("an app without an id starts the runner itself", async () => {
      const run = await start({ files: { [ENTRY]: 'console.log("app");' } });
      expect((await run.event("spawned")).executable).toBe(cli.fakeRunner);
      await run.printed(`Loaded ${ENTRY}.`);
      expect(
        existsSync(join(run.app, "node_modules/.cache/dekto/dev-app.noindex")),
      ).toBe(false);
    });

    test("one dekto did not make is left alone, and the runner starts bare after one warning", async ({
      skip,
    }) => {
      skip(process.platform !== "darwin", "the dev app is a macOS app");
      const plist = `${BUNDLE}/Contents/Info.plist`;
      const run = await start({
        files: {
          [ENTRY]: 'console.log("app");',
          "package.json": NOTES,
          [plist]: "mine",
        },
      });
      expect((await run.event("spawned")).executable).toBe(cli.fakeRunner);
      await run.printed(`Loaded ${ENTRY}.`);
      expect(run.errorOutput).toBe(
        `Notifications are unavailable in this run: ${join(run.app, BUNDLE)} is not a dev app dekto made; remove it to let dekto make it again.\n`,
      );
      expect(readFileSync(join(run.app, plist), "utf8")).toBe("mine");
    });
  });

  describe("a menu-bar-only app", () => {
    const files = {
      [ENTRY]: 'console.log("app");',
      "package.json": JSON.stringify({ dekto: { menuBarApp: true } }),
    };

    test("starts the runner with --menu-bar-app", async () => {
      const run = await start({ files });
      expect((await run.event("spawned")).args).toEqual([
        "--dev",
        "--menu-bar-app",
      ]);
      await run.printed(`Loaded ${ENTRY}.`);
      expect(run.errorOutput).toBe("");
    });

    test("is refused with a runner from before the mode, which is not started", async () => {
      const runner = join(temporaryDirectory(), "old-runner");
      const { protocol, hostInterface } = DEKTO_RUNNER;
      const versions = JSON.stringify({
        runner: "0.0.0",
        protocol,
        host_interface: hostInterface,
        modules: {},
        launch: { window: ["title"] },
      });
      // Started as `dekto dev` starts a runner, it would say so on stdout.
      writeFileSync(
        runner,
        `#!/bin/sh\nif [ "$1" = --version ]; then echo '${versions}'; else echo started; fi\n`,
        { mode: 0o755 },
      );
      const run = await start({ files, runner });
      expect(await run.ended).toEqual({ code: 1, signal: null });
      expect(run.output).toBe(
        `dekto: package.json "dekto".menuBarApp is passed to the runner as --menu-bar-app, but the runner 0.0.0 at ${runner} does not say that it knows menu-bar-only apps (--version --json), and one that does not would not start the app; pass a dekto-runner of this release with --runner <path>\n`,
      );
    });
  });

  test("console text, diagnostics and unknown lines reach the terminal", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("app");' } });
    await run.event("load");
    const lines = [
      { type: "console", session: 1, level: "warn", text: "careful now" },
      { type: "diagnostic", text: "dropped 3 lines" },
      { type: "telemetry", value: 1 },
    ].map((message) => JSON.stringify(message));
    for (const line of [...lines, "plain text"])
      run.order({ order: "write", line });
    await run.printed("[warn] careful now\n");
    await run.printed("[runner] dropped 3 lines\n");
    await run.printed('{"type":"telemetry","value":1}\n');
    await run.printed("plain text\n");
  });

  test("warnings and errors go to stderr, other console text to stdout", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("app");' } });
    await run.event("load");
    for (const level of ["log", "info", "debug", "warn", "error"]) {
      const message = { type: "console", session: 1, level, text: "hi" };
      run.order({ order: "write", line: JSON.stringify(message) });
      await run.printed(`[${level}] hi\n`);
    }
    expect(run.errorOutput).toBe("[warn] hi\n[error] hi\n");
  });

  test("a closed window ends the command with 0", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("app");' } });
    await run.event("load");
    run.order({ order: "exit", code: 0 });
    expect(await run.ended).toEqual({ code: 0, signal: null });
    expect(run.output).toContain("The window was closed.");
  });

  test("a crashed runner ends the command with 1 and says how", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("app");' } });
    const { pid } = await run.event("spawned");
    await run.event("load");
    process.kill(pid, "SIGKILL");
    expect(await run.ended).toEqual({ code: 1, signal: null });
    expect(run.output).toContain(
      "The runner crashed: it was killed by SIGKILL.",
    );
  });

  test("a runner that cannot be started ends the command with 1", async () => {
    const run = await start({
      files: { [ENTRY]: 'console.log("app");', "not-a-program": "" },
      runner: "./not-a-program",
    });
    expect(await run.ended).toEqual({ code: 1, signal: null });
    expect(run.output).toContain("Cannot start the runner:");
    expect(run.output).toContain("EACCES");
  });

  test("another line protocol ends the command with 1 before any load", async () => {
    const run = await start({
      files: { [ENTRY]: 'console.log("app");' },
      manual: true,
    });
    await run.event("spawned");
    run.order({
      order: "write",
      line: JSON.stringify({ type: "hello", line_protocol: 2 }),
    });
    await run.event("quit");
    run.order({ order: "exit", code: 0 });
    expect(await run.ended).toEqual({ code: 1, signal: null });
    expect(run.output).toContain(
      "speaks line protocol 2, this dekto-cli speaks 1",
    );
  });

  test("the app's dekto has to match the runner", async () => {
    const matching = await start({
      files: { [ENTRY]: 'console.log("app");', ...dektoFiles() },
    });
    await matching.printed("Loaded");

    const other = await start({
      files: {
        [ENTRY]: 'console.log("app");',
        ...dektoFiles({ protocol: 52, hostInterface: 3 }),
      },
    });
    await other.event("quit");
    await other.event("gone");
    expect(await other.ended).toEqual({ code: 1, signal: null });
    expect(other.errorOutput).toBe(
      `The runner 0.0.0 at ${cli.fakeRunner} speaks protocol ${DEKTO_RUNNER.protocol} with host interface ${DEKTO_RUNNER.hostInterface}, but @dekto/core ${DEKTO_VERSION} in ${other.app}/node_modules/@dekto/core needs protocol 52 with host interface 3; install @dekto/core and dekto-cli of the same release, or pass a matching runner with --runner <path>.\n`,
    );
    expect(other.output).not.toContain("Loaded");
  });

  test("a killed CLI ends the runner through the end of its input", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("app");' } });
    await run.event("load");
    run.signal("SIGKILL");
    await run.event("eof");
    await run.event("gone");
    expect(await run.ended).toEqual({ code: null, signal: "SIGKILL" });
  });

  test("Ctrl-C for the whole process group still ends the runner in order", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("app");' } });
    await run.event("load");
    run.signal("SIGINT", true);
    await run.event("quit");
    expect(await run.ended).toEqual({ code: 130, signal: null });
  });

  test("a second signal kills a runner that does not quit", async () => {
    const run = await start({
      files: { [ENTRY]: 'console.log("app");' },
      manual: true,
    });
    await run.event("spawned");
    run.signal("SIGTERM");
    await run.event("quit");
    run.signal("SIGTERM");
    await run.event("gone");
    expect(await run.ended).toEqual({ code: 143, signal: null });
  });

  test("keys typed into a pipe are not read", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("one");' } });
    await run.event("load");
    expect(run.output).not.toContain("Press r");
    run.type("q\nr\n");
    run.write(ENTRY, 'console.log("two");');
    expect((await run.loadWith('"two"')).session).toBe(2);
  });

  describe('with "dekto".native', () => {
    /** Writes one line protocol message as the runner. */
    const say = (run: DevRun, message: object) =>
      run.order({ order: "write", line: JSON.stringify(message) });

    test("the module types are written before the runner starts, and a module newer than needed is one warning after its hello", async () => {
      const run = await start({
        files: {
          [ENTRY]: 'console.log("one");',
          "package.json": nativeApp({ files: 1, settings: 1 }),
        },
        runner: typesRunner(),
        manual: true,
      });
      await run.event("spawned");
      expect(readFileSync(join(run.app, TYPES), "utf8")).toBe(GOLDEN_TYPES);
      await run.printed(
        `Wrote ${TYPES} with the types of the runner's modules: files 2, settings 1, legacy 3.\n`,
      );
      const hello = {
        type: "hello",
        line_protocol: 1,
        modules: EXAMPLE_MODULES,
      };
      // A second hello is not a second greeting, so the warning is not repeated.
      say(run, hello);
      say(run, hello);
      say(run, { type: "window" });
      await run.event("load");
      say(run, { type: "loaded", session: 1 });
      await run.printed("Loaded");
      run.order({ order: "exit", code: 0 });
      expect(await run.ended).toEqual({ code: 0, signal: null });
      expect(run.errorOutput.split(NEWER_FILES)).toHaveLength(2);
    });

    test("the warning waits for the runner's hello", async () => {
      const run = await start({
        files: {
          [ENTRY]: 'console.log("one");',
          "package.json": nativeApp({ files: 1 }),
        },
        runner: typesRunner(),
        manual: true,
      });
      await run.event("spawned");
      run.order({ order: "exit", code: 0 });
      await run.ended;
      expect(run.output).toContain(`Wrote ${TYPES}`);
      expect(run.output).not.toContain("The app's runner has");
    });

    test("a file that holds the runner's types is left as it is, and nothing is said of it", async () => {
      // A formatter's reflow keeps the header, so the file is not written again.
      const reflowed = `${GOLDEN_TYPES}// reflowed\n`;
      const run = await start({
        files: {
          [ENTRY]: 'console.log("one");',
          "package.json": nativeApp({ files: 2 }),
          [TYPES]: reflowed,
        },
        runner: typesRunner(),
        manual: true,
      });
      await run.event("spawned");
      say(run, { type: "hello", line_protocol: 1, modules: EXAMPLE_MODULES });
      say(run, { type: "window" });
      await run.event("load");
      expect(readFileSync(join(run.app, TYPES), "utf8")).toBe(reflowed);
      expect(run.output).not.toContain(TYPES);
    });

    test("a runner older than --module-types is one line, the file is unchanged and the app runs", async () => {
      const runner = typesRunner(false);
      const run = await start({
        files: {
          [ENTRY]: 'console.log("one");',
          "package.json": nativeApp({ files: 1 }),
        },
        runner,
        manual: true,
      });
      await run.event("spawned");
      const older = `The runner ${runner} does not report module types (it is older than this dekto-cli); ${TYPES} is unchanged.\n`;
      await run.printed(older);
      say(run, { type: "hello", line_protocol: 1, modules: EXAMPLE_MODULES });
      say(run, { type: "window" });
      await run.event("load");
      expect(run.errorOutput).toBe(older);
      expect(existsSync(join(run.app, TYPES))).toBe(false);
      // Its types are unknown, so no module is said to be newer than they are.
      expect(run.output).not.toContain("The app's runner has");
    });

    test("a runner that lacks a module the app needs stops the command before it starts, and nothing is written", async () => {
      const runner = typesRunner();
      const run = await start({
        files: {
          [ENTRY]: 'console.log("one");',
          "package.json": nativeApp({ files: 3 }),
        },
        runner,
      });
      await expect(run.event("spawned")).rejects.toThrow(
        "before the runner's spawned event",
      );
      expect(await run.ended).toEqual({ code: 1, signal: null });
      expect(run.errorOutput).toBe(
        `dekto: the runner ${runner} has files 2, but package.json "dekto".native needs files 3 or newer; register files 3 or newer in the app's runner crate, or pass a runner that has it with --runner <path>; ${join(run.app, TYPES)} is unchanged\n`,
      );
      expect(existsSync(join(run.app, TYPES))).toBe(false);
      expect(existsSync(join(run.app, CACHE))).toBe(false);
    });
  });
});
