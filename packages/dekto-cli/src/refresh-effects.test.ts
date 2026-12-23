import { fileURLToPath } from "node:url";
import ts from "typescript";
import { describe, expect, test } from "vitest";
import { bundle } from "./bundler.js";
import { missing, runScripts } from "./real-runner.test-helper.js";
import { type AppFiles, RefreshApp } from "./refresh-app.test-helper.js";
import {
  engine,
  type Modules,
  scriptOf,
} from "./refresh-engine.test-helper.js";
import {
  NATIVE_SUBSCRIBE_METHOD,
  SUBSCRIBE_METHODS,
} from "./refresh-runtime/effects.js";

// What a module starts while it runs, its timers and its listeners of Dekto's facades, ends
// with it (docs/decisions/HOT-1.md): on Dekto's real renderer and React's real refresh
// runtime, then with the registry alone, then in the real engine.

/** Each way to add a listener, as code that takes `hear`. */
const LISTENERS = {
  Appearance: "Appearance.addChangeListener(hear)",
  Dimensions: 'Dimensions.addEventListener("change", hear)',
  Notifications: "Notifications.addResponseListener(hear)",
  Updates: "Updates.addChangeListener(hear)",
  NativeModules: 'NativeModules.get("files").addListener("changed", hear)',
};
const ALL = Object.values(LISTENERS);

/** A module that is no component and runs `code` with Dekto's facades at hand. */
const part = (code: string) => `
  import { ${Object.keys(LISTENERS).join(", ")} } from "@dekto/core";
  ${code}
  export const value = 1;`;

/** A {@link part} that logs `label` for each event and each turn of an interval. */
const loud = (label: string, listeners: readonly string[] = ALL) =>
  part(`
    const hear = () => log("${label}");
    ${listeners.join(";\n")};
    setInterval(() => log("${label} tick"), 1000);`);

const HEARD = (label: string) => ALL.map(() => label);

const app = (imports = 'import "./part";', inside = "") => `
  import { Appearance, Text } from "@dekto/core";
  import { useEffect, useLayoutEffect, useState } from "react";
  ${imports}
  export function App() {
    const [kept] = useState("state");
    ${inside}
    return <Text>{kept}</Text>;
  }`;

const ENTRY = `
  import { render } from "@dekto/core";
  import { App } from "./app";
  render(<App />);`;

/** The app of {@link app}, whose timers wait for `realm.fire`. */
const start = (files: AppFiles) =>
  RefreshApp.start(
    {
      "src/index.tsx": ENTRY,
      "src/app.tsx": app(),
      ...files,
    },
    { delayedTimers: true },
  );

/** What the app logs for one event of each facade and one turn of each timer. */
function heard(running: RefreshApp): readonly unknown[] {
  running.takeLog();
  running.announce();
  running.realm.fire();
  return running.takeLog();
}

describe("a listener a module adds while it runs", () => {
  test.each(Object.entries(LISTENERS))(
    "to %s is heard once after every edit, and not once an edit takes it out",
    async (_facade, listener) => {
      const running = await start({ "src/part.ts": loud("first", [listener]) });
      expect(heard(running)).toEqual(["first", "first tick"]);
      for (const label of ["second", "third"]) {
        await running.save({ "src/part.ts": loud(label, [listener]) });
        expect(heard(running)).toEqual([label, `${label} tick`]);
      }
      await running.save({ "src/part.ts": loud("fourth", []) });
      expect(heard(running)).toEqual(["fourth tick"]);
    },
  );

  test("ends when the module leaves the app", async () => {
    const running = await start({ "src/part.ts": loud("part") });
    await running.save({ "src/app.tsx": app("") });
    expect(heard(running)).toEqual([]);
    expect(running.realm.timers.size).toBe(0);
  });

  test("ends when the module has to run again for another, and starts once", async () => {
    const running = await start({
      "src/part.ts": `${loud("part")}\nexport { size } from "./size";`,
      "src/size.ts": "export const size = 1;",
    });
    await running.save({ "src/size.ts": "export const size = 2;" });
    expect(heard(running)).toEqual([...HEARD("part"), "part tick"]);
  });

  test("stays while only others change", async () => {
    const running = await start({ "src/part.ts": loud("part") });
    await running.save({ "src/app.tsx": `${app()}\n// edited` });
    expect(heard(running)).toEqual([...HEARD("part"), "part tick"]);
  });

  test("belongs to the module that was running, also around and within another", async () => {
    const outer = (label: string) => `
      const { Appearance } = require("@dekto/core");
      const listen = (text) => Appearance.addChangeListener(() => log(text));
      listen("${label} before");
      require("./inner");
      listen("${label} after");
      exports.value = 1;`;
    const running = await start({
      "src/app.tsx": app('import "./outer.cjs";'),
      "src/outer.cjs": outer("old"),
      "src/inner.ts": loud("inner", [LISTENERS.Appearance]),
    });
    const { outcome } = await running.save({ "src/outer.cjs": outer("new") });
    expect(outcome).toEqual({
      refreshed: ["src/outer.cjs", "src/app.tsx"],
      changed: 1,
    });
    // The inner one was not replaced and kept its own.
    expect(heard(running)).toEqual([
      "inner",
      "new before",
      "new after",
      "inner tick",
    ]);

    await running.save({
      "src/inner.ts": loud("INNER", [LISTENERS.Appearance]),
    });
    expect([...heard(running)].sort()).toEqual([
      "INNER",
      "INNER tick",
      "new after",
      "new before",
    ]);
  });

  test("stays in a package, which never runs again", async () => {
    const pack = {
      "node_modules/pack/index.js": `
        const { Appearance } = require("@dekto/core");
        Appearance.addChangeListener(() => log("pack"));
        setInterval(() => log("pack tick"), 1000);`,
    };
    const using = app('import "pack";');
    const running = await start({ ...pack, "src/app.tsx": using });
    await running.save({ "src/app.tsx": app("") });
    expect(heard(running)).toEqual(["pack", "pack tick"]);
    await running.save({ "src/app.tsx": using });
    // `realm.fire` ran the interval for the last time.
    expect(heard(running)).toEqual(["pack"]);
  });
});

test("a timer of a module that runs before anything requires dekto ends with it too", async () => {
  const clock = (label: string) => `
    setTimeout(() => log("${label} timeout"), 1000);
    setInterval(() => log("${label} interval"), 1000);
    export {};`;
  const running = await start({
    "src/index.tsx": `
      import "./clock";
      import { render } from "@dekto/core";
      import { App } from "./app";
      render(<App />);`,
    "src/part.ts": part(""),
    "src/clock.ts": clock("old"),
  });
  await running.save({ "src/clock.ts": clock("new") });
  expect(heard(running)).toEqual(["new timeout", "new interval"]);
});

test("what an effect, a handler, a promise or a later timer starts stays", async () => {
  const listen = (who: string) =>
    `Appearance.addChangeListener(() => log("${who}")); setInterval(() => log("${who} tick"), 1000);`;
  const running = await start({
    "src/app.tsx": app(
      'import "./part";',
      `useEffect(() => { ${listen("effect")} }, []);`,
    ),
    "src/part.ts": part(`
      handlers.listen = () => { ${listen("handler")} };
      Promise.resolve().then(() => { ${listen("promise")} });
      setTimeout(() => { ${listen("timer")} }, 1000);`),
  });
  await running.call("listen");
  const timer = [...running.realm.timers].find(([, { callback }]) =>
    callback.toString().includes("timer tick"),
  );
  if (timer === undefined) throw new Error("the module started no timer");
  running.realm.timers.delete(timer[0]);
  timer[1].callback();

  // Every module is replaced, those that started something by ones that start nothing.
  const { outcome } = await running.save({
    "src/index.tsx": `${ENTRY}\n`,
    "src/app.tsx": app(),
    "src/part.ts": part(""),
  });
  expect(outcome).toMatchObject({ changed: 3 });
  const who = ["effect", "handler", "promise", "timer"];
  expect([...heard(running)].sort()).toEqual(
    who.flatMap((name) => [name, `${name} tick`]).sort(),
  );
});

describe("a script that is dropped", () => {
  test.each([
    ["because a module throws", 'throw new Error("boom");'],
    ["because the app needs a reload", "export const height = 1;"],
  ])("%s leaves every listener and timer as it was", async (_why, dropping) => {
    const running = await start({ "src/part.ts": loud("old") });
    const { realm } = running;
    const timers = [...realm.timers];
    running.write({
      "src/part.ts": loud("new"),
      "src/app.tsx": `${app()}\n${dropping}`,
    });
    const { script } = await running.script();
    if (dropping.startsWith("throw"))
      expect(() => running.evaluate(script)).toThrow("boom");
    else
      expect(running.evaluate(script)).toMatchObject({
        module: "src/app.tsx",
      });
    expect([...realm.timers]).toEqual(timers);
    expect(heard(running)).toEqual([...HEARD("old"), "old tick"]);

    // The next one that counts ends the old ones all the same.
    await running.save({ "src/app.tsx": app() });
    expect(heard(running)).toEqual([...HEARD("new"), "new tick"]);
  });
});

test("old and new listeners are there together only while the new modules run, when none can be called", async () => {
  const module = (label: string) =>
    part(`
      const hear = () => log("${label}");
      ${ALL.join(";\n")};
      setTimeout(() => log("${label} is due"), 0);
      log("${label} runs");
      Promise.resolve().then(() => log("${label} promise"));`);
  const running = await start({ "src/part.ts": module("old") });
  // The old module runs once more, so that its timer is due and nothing has run it yet.
  await running.save({ "src/part.ts": part("") });
  running.write({ "src/part.ts": module("old") });
  running.evaluate((await running.script()).script);
  running.write({ "src/part.ts": module("new") });
  const { script } = await running.script();
  running.takeLog();

  running.evaluate(script);
  expect(running.takeLog()).toEqual(["new runs"]);
  // Events and what is due: the first things the engine can do after the script.
  running.announce();
  expect([...running.takeLog()].sort()).toEqual([
    ...HEARD("new"),
    "new is due",
  ]);
  await running.settle();
  expect(running.takeLog()).toEqual(["new promise"]);
});

test("the old timers are gone when React runs the effects of the new components", async () => {
  const running = await start({
    "src/app.tsx": app(
      'import "./part";',
      "useLayoutEffect(() => handlers.mounted?.(), []);",
    ),
    "src/part.ts": loud("old"),
  });
  const { handlers, realm } = running;
  const before = [...realm.timers.keys()];
  const seen: number[][] = [];
  handlers.mounted = () => {
    seen.push([...realm.timers.keys()]);
  };
  await running.save({ "src/part.ts": loud("new") });
  expect(seen).toEqual([[...realm.timers.keys()]]);
  expect(seen).not.toEqual([before]);
});

describe("a listener the app removed itself", () => {
  test("is not taken from one it added later", async () => {
    const running = await start({
      "src/part.ts": part(`
        const hear = () => log("heard");
        const hold = ${LISTENERS.Appearance};
        const remove = ${LISTENERS.NativeModules};
        handlers.swap = () => {
          hold.remove();
          remove();
          ${LISTENERS.Appearance};
          ${LISTENERS.NativeModules};
        };`),
    });
    await running.call("swap");
    expect(heard(running)).toEqual(["heard", "heard"]);
    await running.save({ "src/part.ts": part("") });
    expect(heard(running)).toEqual(["heard", "heard"]);
  });
});

// The registry alone, with a `@dekto/core` that counts.

/** Adds to `globals` timers that never fire; `pending` has those that were not cleared. */
function timers() {
  const pending = new Map<number, unknown>();
  let last = 0;
  const started = (callback: unknown) => {
    if (typeof callback !== "function") throw new TypeError("no function");
    last += 1;
    pending.set(last, callback);
    return last;
  };
  const clear = (id: number) => pending.delete(id);
  return {
    pending,
    globals: {
      setTimeout: started,
      setInterval: started,
      clearTimeout: clear,
      clearInterval: clear,
    },
  };
}

/** A `@dekto/core` whose removers log, and which tells what its methods were called with. */
const DEKTO = {
  app: false,
  code: `(() => { "use strict";
    const remover = (name) => () => { log("remove " + name); return name; };
    exports.Appearance = {
      addChangeListener(name, ...rest) {
        if (name === "bad") throw new TypeError("bad listener");
        exports.called = [this, name, ...rest];
        return exports.returned = { remove: remover(name) };
      },
    };
    const files = { addListener: (_event, name) => remover(name) };
    exports.NativeModules = { get: (name) => (name === "files" ? files : null) };
  })();`,
};

/** An app of one module, `code`, that has `@dekto/core`. */
const one = (code: string): Modules => ({
  entry: { imports: { "@dekto/core": "dekto" }, code },
  dekto: DEKTO,
});

test("each listener is removed once, by the app or by the registry", async () => {
  const { evaluate, takeLog } = await engine();
  evaluate(
    scriptOf(
      one(`
        const { Appearance, NativeModules } = require("@dekto/core");
        require("@dekto/core");
        const held = [Appearance.addChangeListener("a"), Appearance.addChangeListener("b")];
        const add = (name) => NativeModules.get("files").addListener("changed", name);
        const removers = [add("c"), add("d")];
        globalThis.own = [held[0].remove(), removers[0]()].join();`),
    ),
  );
  expect(takeLog()).toEqual(["remove a", "remove c"]);
  // As the facade's own.
  expect(evaluate("own")).toBe("a,c");
  evaluate(scriptOf(one("")));
  expect(takeLog()).toEqual(["remove b", "remove d"]);
  evaluate(scriptOf(one("0")));
  expect(takeLog()).toEqual([]);
});

test("a followed function is as before for who calls it", async () => {
  const { globals, pending } = timers();
  const { evaluate } = await engine(globals);
  evaluate(
    scriptOf(
      one(`
        const dekto = require("@dekto/core");
        const { Appearance, NativeModules } = dekto;
        const { addChangeListener } = Appearance;
        const { get } = NativeModules;
        require("@dekto/core");
        const failure = (call) => { try { call(); } catch (error) { return error.message; } };
        const bare = (addChangeListener("a", 1, 2), dekto.called.slice());
        const held = Appearance.addChangeListener("b");
        const seen = (method) => [method.name, method.length, typeof method];
        const files = NativeModules.get("files");
        const timer = setTimeout(() => {}, 1);
        globalThis.seen = {
          bare: [bare[0] === undefined, ...bare.slice(1)],
          self: dekto.called[0] === Appearance,
          returned: held === dekto.returned,
          keys: Object.keys(held),
          subscribe: seen(addChangeListener),
          remove: seen(held.remove),
          timer: [...seen(setTimeout), timer],
          get: seen(NativeModules.get),
          none: NativeModules.get("other"),
          same: [
            addChangeListener === Appearance.addChangeListener,
            get === NativeModules.get,
            files === get("files"),
            files.addListener === NativeModules.get("files").addListener,
          ],
          thrown: [failure(() => addChangeListener("bad")), failure(() => setTimeout("text"))],
        };`),
    ),
  );
  expect(JSON.parse(String(evaluate("JSON.stringify(seen)")))).toEqual({
    bare: [true, "a", 1, 2],
    self: true,
    returned: true,
    keys: ["remove"],
    subscribe: ["addChangeListener", 1, "function"],
    remove: ["", 0, "function"],
    timer: ["started", 1, "function", 1],
    get: ["get", 1, "function"],
    none: null,
    same: [true, true, true, true],
    thrown: ["bad listener", "no function"],
  });
  expect(pending.size).toBe(1);
  // Any module, and any code after it, can clear it.
  evaluate("clearTimeout(1)");
  expect(pending.size).toBe(0);
});

test.each([
  ["has none of the facades", "exports.render = () => {};"],
  ["cannot be changed", `${DEKTO.code} Object.freeze(exports.Appearance);`],
  ["is a function", "module.exports = () => {};"],
])("a dekto that %s loads all the same", async (_what, code) => {
  const { evaluate } = await engine();
  expect(
    evaluate(
      scriptOf({ ...one('require("@dekto/core")'), dekto: { ...DEKTO, code } }),
    ),
  ).toBe('{"loaded":2}');
});

/** A module that starts an interval and whose dependency starts another. */
const STARTS = "setInterval(() => {}, 1);";

describe("a module that throws while it runs", () => {
  test("and is caught leaves no timer of its own, and those of what it required", async () => {
    const { globals, pending } = timers();
    const { evaluate } = await engine(globals);
    const modules = {
      entry: {
        imports: { "./bad": "bad" },
        code: 'try { require("./bad"); } catch {}',
      },
      bad: {
        imports: { "./good": "good" },
        code: `${STARTS} require("./good"); throw Error("bad");`,
      },
      good: { code: STARTS },
    };
    expect(evaluate(scriptOf(modules))).toBe('{"loaded":2}');
    expect([...pending.keys()]).toEqual([2]);
  });

  test("and is loaded late leaves none either", async () => {
    const { globals, pending } = timers();
    const { evaluate } = await engine(globals);
    evaluate(
      scriptOf({
        entry: {
          imports: { "./bad": "bad" },
          code: 'globalThis.later = () => require("./bad");',
        },
        bad: { code: `${STARTS} throw Error("bad");` },
      }),
    );
    expect(() => evaluate("later()")).toThrow("bad");
    expect(() => evaluate("later()")).toThrow("bad");
    expect(pending.size).toBe(0);
  });

  test("as the app starts leaves no timer of any", async () => {
    const { globals, pending } = timers();
    const { evaluate } = await engine(globals);
    const script = scriptOf({
      entry: {
        imports: { "./good": "good" },
        code: `require("./good"); ${STARTS} throw Error("bad");`,
      },
      good: { code: STARTS },
    });
    expect(() => evaluate(script)).toThrow("bad");
    expect(pending.size).toBe(0);
  });
});

test("a module loaded late keeps its timer until it is replaced", async () => {
  const { globals, pending } = timers();
  const { evaluate } = await engine(globals);
  const modules = (code: string): Modules => ({
    entry: {
      imports: { "./late": "late" },
      code: 'globalThis.later = () => require("./late");',
    },
    late: { code },
  });
  evaluate(scriptOf(modules(STARTS)));
  evaluate("later(); later();");
  expect([...pending.keys()]).toEqual([1]);
  // Its new code runs when something requires it next. The old one is gone already.
  evaluate(scriptOf(modules(`${STARTS} 0;`)));
  expect(pending.size).toBe(0);
  evaluate("later()");
  expect([...pending.keys()]).toEqual([2]);
});

test("a module that runs twice for one script keeps what its last run started", async () => {
  const pair = (exported: string) => `
    import { Text } from "@dekto/core";
    const First = () => <Text>first</Text>;
    const Second = () => <Text>second</Text>;
    export default ${exported};`;
  const using = (label: string) => `
    import { Appearance, View } from "@dekto/core";
    import { Shown } from "./between";
    log("${label} runs");
    Appearance.addChangeListener(() => log("${label}"));
    setInterval(() => log("${label} tick"), 1000);
    export const App = () => <View><Shown /></View>;`;
  const running = await start({
    "src/app.tsx": using("old"),
    "src/between.ts": `
      import Pair from "./pair";
      export const Shown = Pair;
      export const size = 1;`,
    "src/pair.tsx": pair("First"),
  });
  await running.save({
    "src/index.tsx": `${ENTRY}\n`,
    "src/app.tsx": using("new"),
    "src/pair.tsx": pair("Second"),
  });
  expect(running.takeLog()).toEqual(["new runs", "new runs"]);
  expect(heard(running)).toEqual(["new", "new tick"]);
});

// The real engine, where timers are real. The old module's own timer evaluates the next
// script, so its interval ends while it runs.

test.skipIf(missing)(
  "in the real engine an old interval never fires once the new module ran",
  async () => {
    const old = `
      const { Updates } = require("@dekto/core");
      Updates.addChangeListener(() => {}).remove();
      let ticks = 0;
      setInterval(() => {
        console.log("old tick");
        ticks += 1;
        if (ticks === 2) (0, eval)(globalThis.next);
      }, 1);`;
    // Had the old interval gone on, it would have fired again by the time of the 20th turn.
    const fresh = `
      console.log("new runs");
      let ticks = 0;
      setInterval(() => {
        ticks += 1;
        if (ticks === 20) console.log("end");
      }, 1);`;
    const [full, next] = await RefreshApp.scripts(
      { "src/index.tsx": 'import "./part.cjs";', "src/part.cjs": old },
      { "src/part.cjs": fresh },
    );
    const { texts, problems } = await runScripts([
      `globalThis.next = ${JSON.stringify(next?.script)};\n${full.script}`,
    ]);
    expect(problems).toEqual([]);
    expect(texts).toEqual(["old tick", "old tick", "new runs"]);
  },
  30_000,
);

test("a production bundle has nothing of this", async () => {
  const { outputFiles = [] } = await bundle({
    entry: fileURLToPath(
      new URL("../../../examples/gallery/src/index.tsx", import.meta.url),
    ),
    outfile: "/out/app.js",
    production: true,
    write: false,
  });
  const script = outputFiles.find(({ path }) => path.endsWith(".js"))?.text;
  expect(script).toContain("addResponseListener");
  expect(script).not.toContain("__dektoHot");
  // The runtime has both names.
  expect(script).not.toContain("setRefreshHandler");
});

/**
 * Every function an app can reach from the exports of `@dekto/core` without a component or a hook
 * that takes a function or gives back a remover, as `Facade.method` or
 * `Facade.method().method`.
 */
function subscribeMethods(): string[] {
  const entry = fileURLToPath(
    new URL("../../dekto/src/index.ts", import.meta.url),
  );
  const sources = fileURLToPath(new URL("../../dekto/src/", import.meta.url));
  const configPath = fileURLToPath(
    new URL("../../dekto/tsconfig.json", import.meta.url),
  );
  const { options } = ts.parseJsonConfigFileContent(
    ts.readConfigFile(configPath, ts.sys.readFile).config,
    ts.sys,
    fileURLToPath(new URL("../../dekto/", import.meta.url)),
  );
  const program = ts.createProgram([entry], options);
  const checker = program.getTypeChecker();
  const source = program.getSourceFile(entry);
  const module = source && checker.getSymbolAtLocation(source);
  if (source === undefined || module === undefined)
    throw new Error(`${entry} is not a module`);

  const found: string[] = [];
  const variants = (type: ts.Type) => {
    const present = checker.getNonNullableType(type);
    return present.isUnion() ? present.types : [present];
  };
  const isFunction = (type: ts.Type) =>
    variants(type).some((variant) => variant.getCallSignatures().length > 0);
  const typeOf = (symbol: ts.Symbol) =>
    checker.getTypeOfSymbolAtLocation(symbol, source);
  const isRemover = (type: ts.Type) =>
    isFunction(type) ||
    variants(type).some((variant) => {
      const remove = variant.getProperty("remove");
      return remove !== undefined && isFunction(typeOf(remove));
    });
  // Not of a Promise or an array: their own methods take functions too.
  const isOurs = (type: ts.Type) =>
    (type.aliasSymbol ?? type.symbol)?.declarations?.some((declaration) =>
      declaration.getSourceFile().fileName.startsWith(sources),
    ) ?? false;
  const visit = (path: string, type: ts.Type, depth: number) => {
    for (const signature of type.getCallSignatures()) {
      const result = signature.getReturnType();
      if (
        isRemover(result) ||
        signature
          .getParameters()
          .some((parameter) => isFunction(typeOf(parameter)))
      )
        found.push(path);
      else if (depth < 2)
        for (const variant of variants(result))
          if (isOurs(variant)) members(`${path}()`, variant, depth + 1);
    }
  };
  const members = (path: string, type: ts.Type, depth: number) => {
    for (const member of type.getProperties())
      for (const variant of variants(typeOf(member)))
        visit(`${path}.${member.name}`, variant, depth);
  };
  for (const exported of checker.getExportsOfModule(module)) {
    const target =
      exported.flags & ts.SymbolFlags.Alias
        ? checker.getAliasedSymbol(exported)
        : exported;
    if (
      !(target.flags & ts.SymbolFlags.Value) ||
      /^use\p{Lu}/u.test(target.name)
    )
      continue;
    const type = typeOf(target);
    visit(exported.name, type, 0);
    members(exported.name, type, 0);
  }
  return [...new Set(found)].sort();
}

test("every facade of dekto that takes a listener is followed", () => {
  // One that is missing here: give it a row in effects.ts, and a listener to LISTENERS.
  expect(subscribeMethods()).toEqual(
    [
      ...Object.entries(SUBSCRIBE_METHODS).map(
        ([facade, method]) => `${facade}.${method}`,
      ),
      `NativeModules.get().${NATIVE_SUBSCRIBE_METHOD}`,
    ].sort(),
  );
  expect(Object.keys(LISTENERS).sort()).toEqual(
    [...Object.keys(SUBSCRIBE_METHODS), "NativeModules"].sort(),
  );
});
