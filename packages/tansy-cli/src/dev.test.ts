import { existsSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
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
  type InstalledCli,
  installCli,
} from "./dev-run.test-helper.js";

// Real processes: the built CLI, esbuild's watcher and a fake runner. Every wait is for an
// observed event; the tests assert no time.

const ENTRY = "src/index.tsx";
const CACHE = "node_modules/.cache/tansy/dev";

let cli: InstalledCli;

beforeAll(async () => {
  cli = await installCli();
});

afterAll(() => cli.remove());

async function start(options: DevRunOptions): Promise<DevRun> {
  const run = await DevRun.start(cli, options);
  onTestFinished(() => run.dispose());
  return run;
}

// The fake runner is a shell script and a Unix socket; `tansy dev` supports macOS only.
describe.skipIf(process.platform === "win32")("tansy dev", () => {
  test("loads the app, reloads each edit and keeps only bundles that are in use", async () => {
    const run = await start({
      files: {
        [ENTRY]:
          'import { text } from "./text.js"; console.log(text, process.env.NODE_ENV);',
        "src/text.ts": 'export const text: string = "first";',
        "package.json": JSON.stringify({
          tansy: { title: "From config", width: 640 },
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
      bundle: join(run.app, CACHE, "app.1.js"),
      assets: null,
      source: expect.stringContaining('"development"'),
    });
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
    expect(run.output).toContain("src/index.tsx:1:23");
    expect(run.output).not.toContain("Built");
    run.write(ENTRY, 'console.log("fixed");');
    expect((await run.loadWith('"fixed"')).session).toBe(1);
  });

  test("a later failure and a missing entry leave the window alone until they are fixed", async () => {
    const run = await start({ files: { [ENTRY]: 'console.log("one");' } });
    await run.loadWith('"one"');
    run.write(ENTRY, "console.log(");
    await run.printed(
      "The build failed. The window keeps the last working version.",
    );
    run.write(ENTRY, 'console.log("two");');
    expect((await run.loadWith('"two"')).session).toBe(2);
    rmSync(join(run.app, ENTRY));
    await run.printed("Could not resolve");
    run.write(ENTRY, 'console.log("three");');
    expect((await run.loadWith('"three"')).session).toBe(3);
  });

  test("removes the bundles of an earlier run and nothing else", async () => {
    const run = await start({
      files: {
        [ENTRY]: 'console.log("app");',
        [`${CACHE}/app.7.js`]: "stale",
        [`${CACHE}/error.2.js`]: "stale",
        [`${CACHE}/notes.txt`]: "kept",
      },
    });
    await run.event("load");
    expect(readdirSync(join(run.app, CACHE)).sort()).toEqual([
      "app.1.js",
      "notes.txt",
    ]);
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
      "speaks line protocol 2, this tansy-cli speaks 1",
    );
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
});
