import { readdirSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { AppSources } from "./app-sources.js";
import { BundleFiles } from "./bundle-files.js";
import { BundleMap } from "./bundle-map.js";
import { formatLines } from "./error-text.js";
import { ENTRY, LinkedApp, patchOf } from "./linked-app.test-helper.js";
import {
  describeFrame,
  type MappingContext,
  mapFailure,
  mapText,
} from "./mapped-error.js";
import { missing, runScripts } from "./real-runner.test-helper.js";
import { RefreshApp, refreshRuntime } from "./refresh-app.test-helper.js";
import { engine } from "./refresh-engine.test-helper.js";
import { fullScript } from "./refresh-link.js";
import { placeOf } from "./source-place.test-helper.js";
import { parseFrame } from "./stack-frames.js";
import { styleFor } from "./terminal.js";

// Errors while several scripts of Fast Refresh are live in one engine: what the linker wrote,
// what the registry runs of it, and what the command keeps and says.

const failureOf = (stack: string, context: MappingContext) =>
  mapFailure(
    {
      type: "exception",
      session: 1,
      message: "",
      stack,
      rejection: false,
      truncated: false,
    },
    context,
  );

/** Whole numbers below `limit` that are the same in every run. */
function numbers(seed: number) {
  let state = seed;
  return (limit: number): number => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    // The low bits repeat soon.
    return Math.floor((state / 2 ** 32) * limit);
  };
}

/** Modules of the app that edits change, beside the entry, and one of a package. */
const EDITED = ["src/a.ts", "src/b.ts", "src/c.cjs", "src/lazy.ts"];
const PACKAGE = "node_modules/package/index.js";

/** A module that tells where it is called from, with lines that move from edit to edit. */
const telling = (key: string, edit: number) =>
  `${"\n".repeat(edit)}places[${JSON.stringify(key)}] = () => new Error().stack; // edit ${edit}\n`;

const entryWith = (
  usesPackage: boolean,
) => `${telling(ENTRY, usesPackage ? 1 : 0)}
import "./a";
import "./b";
import "./c.cjs";
${usesPackage ? 'import "package";' : ""}
places.load = () => import("./lazy");
export {};
`;

test.each([1, 2, 3])(
  "the scripts that are kept are those that live code is in, whatever is saved (seed %i)",
  async (seed) => {
    const random = numbers(seed);
    const app = new LinkedApp({
      [ENTRY]: entryWith(false),
      ...Object.fromEntries(EDITED.map((key) => [key, telling(key, 0)])),
      "node_modules/package/package.json": '{"main":"index.js"}',
      [PACKAGE]: telling(PACKAGE, 0),
    });
    const files = new BundleFiles(join(app.directory, "cache"), 7);
    const places: Record<string, () => unknown> = {};
    const { evaluate } = await engine({ places });
    const full = await app.build();
    const loaded = fullScript(full, await refreshRuntime());
    const path = files.write(
      full.graph.base,
      Buffer.from(loaded.script),
      loaded.map,
    );
    evaluate(loaded.script, path);
    const context = {
      scripts: files.scriptsOf(path),
      sources: new AppSources(app.directory),
    };
    const edits = new Map(EDITED.map((key) => [key, 0]));
    let usesPackage = false;
    let hadPackage = false;
    let most = 0;
    for (let save = 0; save < 40; save += 1) {
      const edited = EDITED[random(EDITED.length + 1)];
      if (edited === undefined) usesPackage = !usesPackage;
      else edits.set(edited, random(3));
      const build = await app.build({
        [ENTRY]: entryWith(usesPackage),
        ...Object.fromEntries(
          [...edits].map(([file, edit]) => [file, telling(file, edit)]),
        ),
      });
      const patch = patchOf(build, full);
      const written = files.writePatch(build, full, patch);
      if (random(4) === 0) {
        // A newer save took its place before it ran.
        files.remove(written);
        continue;
      }
      expect(
        JSON.parse(String(evaluate(patch.script, written))),
      ).toHaveProperty("refreshed");
      files.patchCounts(written);
      await places.load?.();
      hadPackage ||= usesPackage;
      const running = new Map([...edits, [ENTRY, usesPackage ? 1 : 0]]);
      // It runs on when nothing imports it any more.
      if (hadPackage) running.set(PACKAGE, 0);
      const live = new Set([basename(path)]);
      for (const [file, edit] of running) {
        // Without the line that is no frame.
        const [, frame = ""] = String(places[file]?.()).split("\n");
        const { position } = parseFrame(frame, context.scripts) ?? {};
        live.add(basename(position?.file ?? "none"));
        const error = failureOf(frame, context);
        expect(error.frames).toMatchObject([
          { location: { file, line: edit + 1 } },
        ]);
        expect(error.excerpt?.lines.join("\n")).toContain(`// edit ${edit}`);
      }
      expect(readdirSync(files.directory).sort()).toEqual([...live].sort());
      most = Math.max(most, live.size);
    }
    // The saves got as far as several patches at once.
    expect(most).toBeGreaterThan(4);
  },
);

/**
 * Tells where it is called from. The engine counts bytes, and esbuild leaves what is in a
 * regular expression as it is: taken for a map's column, the engine's is in the last call.
 */
const TELL = (mark: string) => `
type Unused = string;
${mark}
export const tell = (r: Unused) => {
  /🙂🙂🙂🙂🙂🙂🙂🙂/.test(r) || console.log(new Error(r).stack) || r.trim();
};
`;

/** A loop esbuild writes out, with helpers of its own, that fails. */
const STREAM = `
async function* values() { yield 1; throw new Error("stream"); }

export async function read() {
  using held = { [Symbol.dispose]() {} };
  for await (const value of values()) void value;
}
`;

const START = `import { tell } from "./tell";
import { read } from "./stream";

tell("told");
try {
  __dektoHot.define("late", () => {});
} catch (error) {
  console.log(error.stack);
}
read().catch((error) => {
  console.log(error.stack);
  console.log("end");
});
`;

test.skipIf(missing)(
  "in the real engine, stacks over a full script and a patch are the app's own, as it ran",
  async () => {
    const edited = TELL("// Edited.\n");
    const [full, patch] = await RefreshApp.scripts(
      {
        "src/index.tsx": START,
        "src/tell.ts": TELL(""),
        "src/stream.ts": STREAM,
      },
      { "src/tell.ts": edited },
    );
    if (patch === undefined) throw new Error("no patch");
    const { paths, texts, problems } = await runScripts([
      full.script,
      { refresh: patch.script },
    ]);
    expect(problems).toEqual([]);
    const scripts = new Map(
      [full, patch].map(({ script, map }, index) => {
        const path = paths[index] ?? "";
        return [path, new BundleMap(path, Buffer.from(script), map)];
      }),
    );
    const tell = fileURLToPath(
      `file://${patch.map.sections[0]?.map.sources[0]}`,
    );
    const context = {
      scripts,
      sources: new AppSources(dirname(dirname(tell))),
    };
    const shown = texts.map((text) =>
      formatLines(mapText(text, context), styleFor(false)).trimEnd(),
    );
    const at = (file: string, token: string, text: string) => {
      const { line, column } = placeOf(token, text);
      return `(src/${file}:${line}:${column})`;
    };
    // The place the engine has of a `new` is that of its first argument, if it is no constant.
    const told = (text: string) => at("tell.ts", "r).stack", text);
    const late = at("index.tsx", "define(", START).slice(1, -1);
    const stream = `\
    at values ${at("stream.ts", 'Error("stream")', STREAM)}
    at next (native)
    at read ${at("stream.ts", "for await", STREAM)}`;
    expect(shown).toEqual([
      `    at tell ${told(TELL(""))}
    at src/index.tsx:4:1
    … 5 framework frames`,
      `    at ${late}
    … 6 framework frames`,
      stream,
      `    at tell ${told(edited)}
    at src/index.tsx:4:1
    … 6 framework frames`,
      `    at ${late}
    … 7 framework frames`,
      stream,
    ]);
    // The text of each is of the script that ran. On disk is only the last.
    const errors = texts.map((text) => failureOf(text, context));
    expect(errors.map(({ excerpt }) => excerpt?.lines[0])).toEqual([
      "export const tell = (r: Unused) => {",
      "try {",
      "",
      "export const tell = (r: Unused) => {",
      "try {",
      "",
    ]);
    expect([errors[0], errors[3]].map((error) => error?.excerpt?.firstLine)) //
      .toEqual([4, 5]);
    // A minifier named the registry's functions, and they are all on one line.
    const runtime = errors[1]?.frames.filter(({ framework }) => framework);
    expect(runtime?.map(describeFrame)).toEqual([
      "at Fast Refresh",
      "at call (native)",
      "at Fast Refresh",
      "at Fast Refresh",
      "at Fast Refresh",
      "at Fast Refresh",
    ]);
  },
  30_000,
);
