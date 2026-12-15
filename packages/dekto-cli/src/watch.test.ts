import {
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import * as esbuild from "esbuild";
import { expect, onTestFinished, test, vi } from "vitest";
import { AppSources } from "./app-sources.js";
import { BundleFiles } from "./bundle-files.js";
import type { RebuildOptions } from "./rebuilds.js";
import { RefreshBuilds, type RefreshBuildsOptions } from "./refresh-builds.js";
import { loadRefreshTransform } from "./refresh-compile.js";
import type { SessionInput } from "./session.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { type WatchOptions, watchBuilds } from "./watch.js";

// What each build reports, and what it says it was made of. When there is one is tested in
// rebuilds.test.ts; here the test says.

const started: RebuildOptions[] = [];
const stopped: RebuildOptions[] = [];

vi.mock("./rebuilds.js", () => ({
  Rebuilds: class {
    readonly #options: RebuildOptions;

    constructor(options: RebuildOptions) {
      this.#options = options;
    }

    start() {
      started.push(this.#options);
    }

    stop() {
      stopped.push(this.#options);
    }
  },
}));

function writeSource(app: string, name: string, text: string) {
  mkdirSync(join(app, "src"), { recursive: true });
  writeFileSync(join(app, "src", name), text);
}

async function watching(
  files: Readonly<Record<string, string>>,
  { refresh = null, base = () => null }: Partial<WatchOptions> = {},
  app = temporaryDirectory(),
) {
  const write = (name: string, text: string) => writeSource(app, name, text);
  for (const [name, text] of Object.entries(files)) write(name, text);
  const bundles = new BundleFiles(join(app, "cache"));
  const reports: SessionInput[] = [];
  const stop = await watchBuilds({
    settings: { app, entry: join(app, "src/index.ts") },
    files: bundles,
    sources: new AppSources(app),
    refresh,
    base,
    report: (report) => reports.push(report),
  });
  onTestFinished(stop);
  const rebuilds = started.pop();
  if (rebuilds === undefined) throw new Error("nothing was started");
  return {
    write,
    reports,
    rebuilds,
    stop,
    written: () => readdirSync(bundles.directory),
    /** Builds, and returns the names of the files it read. */
    async build() {
      const { read, succeeded } = await rebuilds.build();
      const names = read.map((path) => path.split("/").at(-1)).sort();
      return { names, succeeded };
    },
  };
}

test("a build says which files it read, also one that fails, and only its own", async () => {
  const { build, write, reports, written } = await watching({
    "index.ts": 'import "./a.js"; import "./b.js";',
    "a.ts": 'console.log("a");',
    "b.ts": 'console.log("b");',
  });
  expect(await build()).toEqual({
    names: ["a.ts", "b.ts", "index.ts"],
    succeeded: true,
  });
  write("index.ts", 'import "./a.js";');
  write("a.ts", "console.log(");
  expect(await build()).toEqual({
    names: ["a.ts", "index.ts"],
    succeeded: false,
  });
  write("a.ts", 'console.log("fixed");');
  expect(await build()).toEqual({
    names: ["a.ts", "index.ts"],
    succeeded: true,
  });
  expect(
    reports.map((report) =>
      "build" in report ? [report.type, report.build] : [],
    ),
  ).toEqual([
    ["build_started", 1],
    ["build_succeeded", 1],
    ["build_started", 2],
    ["build_failed", 2],
    ["build_started", 3],
    ["build_succeeded", 3],
  ]);
  expect(written()).toEqual(["app.1.js", "app.3.js"]);
});

test("a build that ends after the end is not reported and writes nothing", async () => {
  const { build, rebuilds, reports, stop, written } = await watching({
    "index.ts": 'console.log("a");',
  });
  const running = build();
  await stop();
  await running;
  expect(stopped).toContain(rebuilds);
  expect(reports).toEqual([{ type: "build_started", build: 1 }]);
  expect(written()).toEqual([]);
});

/** Fast Refresh of the directory `app` that does `first` before it links a bundle. */
async function refreshAfter(app: string, first: () => void) {
  const loaded = await loadRefreshTransform();
  if (loaded.type === "unavailable") throw new Error(loaded.reason);
  class After extends RefreshBuilds {
    override link(built: Parameters<RefreshBuilds["link"]>[0]) {
      first();
      return super.link(built);
    }
  }
  const options: RefreshBuildsOptions = {
    app,
    dekto: null,
    transform: loaded.transform,
    runtime: "/* the registry */\n",
  };
  return new After(options);
}

/** A build whose files change between the bundle and its scripts. */
async function editedMeanwhile(edit: (app: string) => void) {
  const app = realpathSync(temporaryDirectory());
  const write = (name: string, text: string) => writeSource(app, name, text);
  write("index.ts", 'import "./a.js"; console.log("old");');
  write("a.ts", 'console.log("a");');
  const refresh = await refreshAfter(app, () => edit(app));
  return watching({}, { refresh }, app);
}

test("a file that went after the bundle was built is not missed: the build is made again", async () => {
  const { build, reports } = await editedMeanwhile((app) => {
    writeSource(app, "index.ts", 'console.log("new");');
    rmSync(join(app, "src/a.ts"), { force: true });
  });
  expect(await build()).toEqual({ names: ["index.ts"], succeeded: true });
  const [, built, ...more] = reports;
  if (built?.type !== "build_succeeded") throw new Error("it failed");
  expect(more).toEqual([]);
  expect(built.refresh).toEqual({ reload: null });
  const script = readFileSync(built.bundle, "utf8");
  expect(script).toContain("/* the registry */");
  expect(script).toContain('console.log("new")');
  expect(script).not.toContain('console.log("old")');
});

test("a tsconfig.json that changed compiles every file again", async () => {
  const app = realpathSync(temporaryDirectory());
  const factory = (name: string) =>
    writeFileSync(
      join(app, "tsconfig.json"),
      JSON.stringify({ compilerOptions: { jsx: "react", jsxFactory: name } }),
    );
  factory("first");
  const refresh = await refreshAfter(app, () => {});
  const { build, reports } = await watching(
    {
      "index.ts": 'import "./a.js";',
      "a.tsx":
        "const first = String, second = String; console.log(<a />, first, second);",
    },
    { refresh },
    app,
  );
  await build();
  factory("second");
  await build();
  const scripts = reports.flatMap((report) =>
    report.type === "build_succeeded"
      ? [readFileSync(report.bundle, "utf8")]
      : [],
  );
  expect(
    scripts.map((script) => /(first|second)\("a"/.exec(script)?.[1]),
  ).toEqual(["first", "second"]);
});

test("an error that was saved after the bundle was built is the error of that build", async () => {
  const { build, reports, written } = await editedMeanwhile((app) =>
    writeSource(app, "a.ts", "console.log("),
  );
  expect((await build()).succeeded).toBe(false);
  expect(reports).toMatchObject([
    { type: "build_started", build: 1 },
    {
      type: "build_failed",
      build: 1,
      errors: [{ message: "Unexpected end of file" }],
    },
  ]);
  expect(written()).toEqual([]);
});

test("an app whose files never link runs as its bundle, with the reason", async () => {
  let links = 0;
  const { build, reports } = await editedMeanwhile(() => {
    links += 1;
    throw new Error("the disk is gone:\nno more of it");
  });
  expect((await build()).succeeded).toBe(true);
  expect(links).toBe(2);
  const [, built] = reports;
  if (built?.type !== "build_succeeded") throw new Error("it failed");
  expect(built.refresh).toEqual({ unavailable: "the disk is gone" });
  expect(readFileSync(built.bundle, "utf8")).not.toContain("the registry");
});

test("a directory that cannot be watched is reported", async () => {
  const { rebuilds, reports } = await watching({});
  rebuilds.failed("EMFILE");
  expect(reports).toEqual([{ type: "watch_failed", message: "EMFILE" }]);
});

test("esbuild's own end is a build error", async () => {
  const { build, reports } = await watching({ "index.ts": "" });
  await esbuild.stop();
  expect((await build()).succeeded).toBe(false);
  const [, failed] = reports;
  if (failed?.type !== "build_failed") throw new Error("it did not fail");
  expect(failed.errors).toMatchObject([{ kind: "build", frames: [] }]);
  expect(failed.errors[0]?.message).not.toBe("");
});
