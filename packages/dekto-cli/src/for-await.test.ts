import { join } from "node:path";
import { Script } from "node:vm";
import { expect, test } from "vitest";
import { bundle } from "./bundler.js";
import { missing, runScripts } from "./real-runner.test-helper.js";
import { RefreshApp } from "./refresh-app.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

// When a loop calls its iterator's `return()`, and that `for await` waits for it. QuickJS-NG
// gets both wrong, so every bundle this package makes has its `for await` loops written as
// plain ones (bundler.ts). The scripts here run in the real engine, and in Node to compare.

/**
 * A script whose value runs each loop and returns what happened in it, in order. `return()`
 * takes a task and then rejects, so that a loop which does not wait for it shows.
 */
const LOOPS = `async () => {
  const failing = () => { throw new Error("next"); };
  const going = async () => ({ value: 1, done: false });
  let turns = 0;
  const over = (next, log) => ({
    next,
    async return() {
      log("return");
      await new Promise((resolve) => setTimeout(resolve, 0));
      log("returned");
      throw new Error("return");
    },
    [Symbol.asyncIterator]() { return this; },
  });
  const synchronous = (next, log) => ({
    next,
    return() { log("return"); return {}; },
    [Symbol.iterator]() { return this; },
  });
  const loops = {
    "for await, next() rejects": async (log) => {
      for await (const _ of over(async () => failing(), log));
    },
    "for await, the second next() rejects": async (log) => {
      for await (const _ of over(async () => (turns++ === 0 ? going() : failing()), log));
    },
    "for await, next() throws": async (log) => {
      for await (const _ of over(failing, log));
    },
    "for await, next() gives null": async (log) => {
      for await (const _ of over(async () => null, log));
    },
    "for of, next() throws": async (log) => {
      for (const _ of synchronous(failing, log));
    },
    "for await, the body throws": async (log) => {
      for await (const _ of over(going, log)) throw new Error("body");
    },
    "for await, break": async (log) => {
      for await (const _ of over(going, log)) break;
    },
  };
  const happened = {};
  for (const [name, loop] of Object.entries(loops)) {
    const log = (text) => happened[name].push(text);
    happened[name] = [];
    try { await loop(log); }
    catch (error) { log("threw " + (error instanceof TypeError ? "TypeError" : error.message)); }
  }
  // What a loop did not wait for is over by the next task.
  await new Promise((resolve) => setTimeout(resolve, 0));
  return happened;
}`;

/** What the language asks of each loop. */
const STANDARD = {
  "for await, next() rejects": ["threw next"],
  "for await, the second next() rejects": ["threw next"],
  "for await, next() throws": ["threw next"],
  "for await, next() gives null": ["threw TypeError"],
  "for of, next() throws": ["threw next"],
  "for await, the body throws": ["return", "returned", "threw body"],
  "for await, break": ["return", "returned", "threw return"],
};

/** An app with the loops in an ES module and once more in a CommonJS file. */
const APP = {
  "src/index.tsx": `
    import { loops } from "./module";
    import common from "./common.cjs";
    const run = async () => {
      for (const happened of [await loops(), await common.loops()])
        console.log(JSON.stringify(happened));
      console.log("end");
    };
    run();`,
  "src/module.ts": `export const loops = ${LOOPS};`,
  "src/common.cjs": `exports.loops = ${LOOPS};`,
};

async function bundled(
  files: Readonly<Record<string, string>>,
  production: boolean,
): Promise<string> {
  const directory = temporaryDirectory();
  writeFiles(directory, files);
  const { outputFiles = [] } = await bundle({
    entry: join(directory, "src/index.tsx"),
    outfile: join(directory, "app.js"),
    production,
    write: false,
  });
  const script = outputFiles.find(({ path }) => path.endsWith("app.js"));
  if (script === undefined) throw new Error("no script");
  return script.text;
}

test("Node does what the standard asks of each loop", async () => {
  const loops = new Script(LOOPS).runInThisContext();
  expect(await loops()).toEqual(STANDARD);
});

test.skipIf(missing).each([
  ["a production bundle", () => bundled(APP, true)],
  ["a development bundle", () => bundled(APP, false)],
  [
    "the modules of Fast Refresh",
    async () => (await RefreshApp.scripts(APP))[0].script,
  ],
])(
  "the real engine runs the loops of %s as the standard asks",
  async (_, make) => {
    const { texts, problems } = await runScripts([await make()]);
    expect(problems).toEqual([]);
    expect(texts.map((text) => JSON.parse(text))).toEqual([STANDARD, STANDARD]);
  },
  30_000,
);

// docs/host.md says this of code that did not go through our tools. If an engine update fixes
// it, the loops need no lowering any more.
test.skipIf(missing)(
  "the engine itself closes an iterator whose next() failed, and does not wait when the body throws",
  async () => {
    const { texts } = await runScripts([
      `(${LOOPS})().then((happened) => {
      console.log(JSON.stringify(happened));
      console.log("end");
    });`,
    ]);
    const closed = (error: string) => ["return", `threw ${error}`, "returned"];
    expect(texts.map((text) => JSON.parse(text))).toEqual([
      {
        ...STANDARD,
        "for await, next() rejects": closed("next"),
        "for await, the second next() rejects": closed("next"),
        "for await, next() throws": closed("next"),
        "for await, next() gives null": closed("TypeError"),
        "for await, the body throws": closed("body"),
      },
    ]);
  },
  30_000,
);

// esbuild's loop takes a number for a result that is not `done`, and one that never waits
// for a task keeps every other task of the app from running.
test.skipIf(missing)(
  "a loop over a broken iterator that never ends is cut off by the next session, and by a quit",
  async () => {
    const endless = await bundled(
      {
        "src/index.tsx": `
        const broken = { next: async () => 1, [Symbol.asyncIterator]() { return this; } };
        let turns = 0;
        const run = async () => {
          for await (const _ of broken as any) if (++turns === 1000) console.log("end");
        };
        run().finally(() => console.log("the loop ended"));
        setTimeout(() => console.log("a task ran"), 0);`,
      },
      true,
    );
    const { texts, problems } = await runScripts([
      endless,
      `console.log("the next session runs"); console.log("end");`,
      endless,
    ]);
    expect(texts).toEqual(["the next session runs"]);
    expect(problems).toEqual([]);
  },
  30_000,
);
