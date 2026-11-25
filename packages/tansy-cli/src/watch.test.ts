import { mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import * as esbuild from "esbuild";
import { expect, onTestFinished, test, vi } from "vitest";
import { AppSources } from "./app-sources.js";
import { BundleFiles } from "./bundle-files.js";
import type { RebuildOptions } from "./rebuilds.js";
import type { SessionInput } from "./session.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { watchBuilds } from "./watch.js";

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

async function watching(files: Readonly<Record<string, string>>) {
  const app = temporaryDirectory();
  mkdirSync(join(app, "src"));
  const write = (name: string, text: string) =>
    writeFileSync(join(app, "src", name), text);
  for (const [name, text] of Object.entries(files)) write(name, text);
  const bundles = new BundleFiles(join(app, "cache"));
  const reports: SessionInput[] = [];
  const stop = await watchBuilds(
    { app, entry: join(app, "src/index.ts") },
    bundles,
    new AppSources(app),
    (report) => reports.push(report),
  );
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
