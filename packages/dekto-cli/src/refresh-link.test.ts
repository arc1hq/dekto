import { globSync, realpathSync } from "node:fs";
import { SourceMap } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { createContext, runInContext } from "node:vm";
import type { Metafile } from "esbuild";
import { transformSync } from "oxc-transform";
import { expect, test, vi } from "vitest";
import type { StorageMember, StorageRequest } from "../../dekto/src/host.js";
import { createRealm } from "../../dekto/src/realm.test-helper.js";
import { missing, runScripts } from "./real-runner.test-helper.js";
import {
  type AppFiles,
  type BuildSettings,
  buildApp,
  NO_UPDATE,
  RefreshApp,
  refreshRuntime,
} from "./refresh-app.test-helper.js";
import {
  type CompiledModule,
  RefreshCompileError,
  RefreshCompiler,
} from "./refresh-compile.js";
import { engine } from "./refresh-engine.test-helper.js";
import {
  fullScript,
  type IndexSourceMap,
  moduleFiles,
  patchScript,
  type RefreshBuild,
  type RefreshScript,
  refreshBuild,
} from "./refresh-link.js";
import type { Reload } from "./refresh-runtime/contract.js";
import { placeOf } from "./source-place.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

// The scripts Fast Refresh sends (docs/decisions/HOT-1.md), linked from what esbuild and the
// compiler make of real files, and run by the real registry.

const ENTRY = "src/index.ts";

const EXAMPLES = fileURLToPath(new URL("../../../examples", import.meta.url));

/** An app without Dekto, and its builds. Its code has the global `log`. */
class LinkedApp {
  readonly directory: string;
  readonly #compiler: RefreshCompiler;
  #builds = 0;

  /** In `below`, a path below a fresh directory. */
  constructor(files: AppFiles, below = "") {
    this.directory = join(realpathSync(temporaryDirectory()), below);
    writeFiles(this.directory, {
      "package.json": '{"type":"module"}',
      ...files,
    });
    this.#compiler = new RefreshCompiler({
      app: this.directory,
      dekto: join(this.directory, "linked/dekto"),
      transform: transformSync,
    });
  }

  /** Writes `edit` and builds. */
  async built(edit: AppFiles = {}, settings: Partial<BuildSettings> = {}) {
    writeFiles(this.directory, edit);
    this.#builds += 1;
    return buildApp(this.directory, this.#compiler, {
      build: this.#builds,
      entry: ENTRY,
      ...settings,
    });
  }

  /** Writes `edit` and builds what scripts are written of. */
  async build(edit: AppFiles = {}, settings: Partial<BuildSettings> = {}) {
    return refreshBuild(await this.built(edit, settings));
  }
}

/** The patch of a save that must not need a reload. */
function patchOf(build: RefreshBuild, full: RefreshBuild): RefreshScript {
  const patch = patchScript(build, full);
  if ("reload" in patch) throw new Error(`${patch.module} ${patch.reload}`);
  return patch;
}

/** The keys of the modules a script has the code of. */
const definedBy = ({ defined }: RefreshScript) => [...defined.keys()].sort();

/** An engine that ran the full script of `build`. */
async function running(build: RefreshBuild) {
  const { evaluate, takeLog } = await engine();
  evaluate(fullScript(build, await refreshRuntime()).script, "full.js");
  return {
    takeLog,
    evaluate,
    /** What a script answers. */
    run: ({ script }: RefreshScript) => JSON.parse(String(evaluate(script))),
  };
}

/** What an app logs as the bundle of today, and as a full script. Both start one way. */
async function bothLogs(app: LinkedApp) {
  const built = await app.built();
  const logged: unknown[] = [];
  runInContext(
    Buffer.from(built.bundle).toString(),
    createContext({ log: (value: unknown) => logged.push(value) }),
  );
  const { takeLog } = await running(refreshBuild(built));
  // `import()` settles in microtasks.
  await new Promise(setImmediate);
  return { bundle: logged, modules: takeLog() };
}

// The files to compile.

test("the files of a build are those of its metafile, each once, without what names its type", async () => {
  const inputs: Metafile["inputs"] = {
    "src/a.ts": { bytes: 1, imports: [], format: "esm" },
    "../linked/b.js": { bytes: 1, imports: [], format: "cjs" },
    // A script that neither imports nor exports, of a package that does not say its type.
    "src/bare.js": { bytes: 1, imports: [] },
    "src/data.json with { type: 'json' }": {
      bytes: 1,
      imports: [],
      format: "esm",
      with: { type: "json" },
    },
    "src/data.json": { bytes: 1, imports: [] },
    "src/typed.json": {
      bytes: 1,
      imports: [],
      format: "esm",
      with: { type: "json" },
    },
  };
  expect(moduleFiles("/work/app", { inputs, outputs: {} })).toEqual([
    { path: "/work/app/src/a.ts", format: "esm" },
    { path: "/work/linked/b.js", format: "cjs" },
    { path: "/work/app/src/bare.js", format: undefined },
    { path: "/work/app/src/data.json", format: undefined },
    { path: "/work/app/src/typed.json", format: undefined },
  ]);
});

// What a script looks like.

const SMALL = {
  "tsconfig.json": '{"compilerOptions":{"strict":true}}',
  [ENTRY]: 'import { size } from "./size.cjs";\nlog(size);\n',
  "src/size.cjs": "exports.size = 1;\n",
};

test("a full script installs the registry, names every module and defines each", async () => {
  const build = await new LinkedApp(SMALL).build();
  const hash = (key: string) => build.modules.get(key)?.hash;
  const { script, map, defined } = fullScript(build, "/* The registry. */");
  expect(script).toBe(`"use strict";
/* The registry. */
__dektoHot.begin({"entry":"src/index.ts","base":1,"modules":{"src/size.cjs":{"hash":"${hash("src/size.cjs")}","imports":{},"app":true},"src/index.ts":{"hash":"${hash(ENTRY)}","imports":{"./size.cjs":"src/size.cjs"},"nodeImports":["./size.cjs"],"app":true}}});
__dektoHot.define("src/size.cjs", function (exports, module, require) {
"use strict";
exports.size = 1;

});
__dektoHot.define("src/index.ts", function (exports, module, require) {{
var import_size = require("./size.cjs");
log(import_size.size);

}});
__dektoHot.run();
`);
  expect(map.sections.map(({ offset }) => offset)).toEqual([
    { line: 4, column: 0 },
    { line: 9, column: 0 },
  ]);
  expect(defined).toEqual(
    new Map([
      ["src/size.cjs", hash("src/size.cjs")],
      ["src/index.ts", hash(ENTRY)],
    ]),
  );
});

test("a patch has the whole graph, for the build the engine was loaded with, and what changed", async () => {
  const app = new LinkedApp(SMALL);
  const full = await app.build();
  const build = await app.build({ "src/size.cjs": "exports.size = 2;\n" });
  const hash = (key: string) => build.modules.get(key)?.hash;
  const { script, map } = patchOf(build, full);
  expect(script).toBe(`"use strict";
__dektoHot.begin({"entry":"src/index.ts","base":1,"modules":{"src/size.cjs":{"hash":"${hash("src/size.cjs")}","imports":{},"app":true},"src/index.ts":{"hash":"${hash(ENTRY)}","imports":{"./size.cjs":"src/size.cjs"},"nodeImports":["./size.cjs"],"app":true}}});
__dektoHot.define("src/size.cjs", function (exports, module, require) {
"use strict";
exports.size = 2;

});
__dektoHot.run();
`);
  expect(map.sections.map(({ offset }) => offset)).toEqual([
    { line: 3, column: 0 },
  ]);
});

test.each([
  [true, "strict"],
  [false, "not strict"],
])(
  "a script is strict exactly if the app's bundle is: %s",
  async (strict, mode) => {
    // An ES module is strict by itself, but neither the bundle nor its own code says so, not
    // even if the file does. A CommonJS file with a directive is strict anyway.
    const app = new LinkedApp({
      "tsconfig.json": JSON.stringify({ compilerOptions: { strict } }),
      [ENTRY]: `
        import "./plain.cjs";
        import "./own.cjs";
        import "./directive";
        const isStrict = (function (this: unknown) { return this === undefined; })();
        log("module " + (isStrict ? "strict" : "not strict"));`,
      "src/plain.cjs":
        "log('plain ' + ((function () { return this; })() ? 'not strict' : 'strict'));",
      "src/directive.ts": `
        "use strict";
        const isStrict = (function (this: unknown) { return this === undefined; })();
        log("directive " + (isStrict ? "strict" : "not strict"));
        export {};`,
      "src/own.cjs":
        "'use strict'; log('own ' + ((function () { return this; })() ? 'not strict' : 'strict'));",
    });
    const { bundle, modules } = await bothLogs(app);
    expect(modules).toEqual([
      `plain ${mode}`,
      "own strict",
      `directive ${mode}`,
      `module ${mode}`,
    ]);
    expect(modules).toEqual(bundle);
    const full = await app.build();
    const patch = patchOf(await app.build({ "src/own.cjs": "" }), full);
    expect(patch.script.startsWith('"use strict";\n')).toBe(strict);
  },
);

test("names, paths and texts with quotes, line separators, stars and tags are safe", async () => {
  const separators = "\u2028\u2029";
  const text = `"'\`\${0}</script><!--*/ ${separators}`;
  const odd = `src/o"d'd${separators}</script>.cjs`;
  const raw = `String.raw\`\u2028\``;
  const app = new LinkedApp(
    {
      [ENTRY]: `
        import { text } from ${JSON.stringify(`./${odd.slice("src/".length)}`)};
        import { after } from "./after.cjs";
        /*! A licence that stays: ${separators} */
        log(text + ${raw});
        log(${JSON.stringify(text)});
        log(/<\\/script>/.test("</script>"));
        log(after);`,
      [odd]: `/*! </script> ${separators} */ exports.text = ${JSON.stringify(text)} + ${raw};`,
      "src/after.cjs": "'use strict';\n\n  exports.after = 'after';",
    },
    "a*b*/\u2028",
  );
  const full = await app.build();
  expect(Object.keys(full.graph.modules)).toContain(odd);
  const { run, takeLog } = await running(full);
  expect(takeLog()).toEqual([`${text}\u2028\u2028`, text, true, "after"]);
  expect(
    run(patchOf(await app.build({ [odd]: "exports.text = 'new';" }), full)),
  ).toEqual({ refreshed: [odd, ENTRY], changed: 1 });
  const { script, map } = fullScript(full, "");
  // Some readers take a separator for the end of a line and the engine does not, so none is in
  // what the linker writes itself.
  const graph = script.split("\n")[1];
  expect(graph).toContain("__dektoHot.begin(");
  expect(graph).not.toMatch(/[\u2028\u2029]/);
  // The ones in a text that has to stay as it is move no other module.
  expect(script).toContain("String.raw`\u2028`");
  const { line, column } = placeOf("exports.after", script);
  expect(originOf(map, line, column)).toMatchObject({ line: 3, column: 3 });
});

test("a file that starts with #!, or calls something module or exports, runs as in the bundle", async () => {
  const app = new LinkedApp({
    [ENTRY]: `#!/usr/bin/env node
      import "./names";
      import { exports } from "./exports";
      import { tool } from "tool";
      const module = "module of the entry";
      log(module);
      log(exports);
      log(tool);`,
    "src/names.ts": `
      const module = 1;
      const exports = 2;
      const require = 3;
      log(module + exports + require);
      log(hoisted());
      function hoisted() { return "hoisted"; }`,
    "src/exports.ts": `
      export const exports = "an export called exports";
      export function module() {}`,
    "node_modules/tool/package.json": '{"name":"tool"}',
    "node_modules/tool/index.js":
      "#!/usr/bin/env node\nvar exports = module.exports; exports.tool = 'a tool';",
  });
  const { bundle, modules } = await bothLogs(app);
  expect(modules).toEqual([
    6,
    "hoisted",
    "module of the entry",
    "an export called exports",
    "a tool",
  ]);
  expect(modules).toEqual(bundle);
});

// What a module gets from another.

/** Every way to get `from`, logged with its `name`; `global.flagged` is all a file exports. */
const uses = (name: string, from: string) => `
  import byDefault from "${from}";
  import * as all from "${from}";
  import { named } from "${from}";
  export * from "${from}";
  const tell = (how, value) => log(JSON.stringify(["${name}", how,
    value === globalThis.flagged ? "everything" : typeof value === "object" ? Object.keys(value).sort() : String(value)]));
  tell("default", byDefault);
  tell("namespace", all);
  tell("default of the namespace", all.default);
  tell("inherited", all.inherited);
  tell("named", named);
  import("${from}").then((late) => {
    tell("import()", late);
    tell("default of import()", late.default);
  });`;

test.each([
  ["an object", "module.exports = Object.create({ inherited: 'inherited' });"],
  ["a function", "module.exports = function flagged() {};"],
])(
  "every kind of file imports %s that says __esModule as it does in the bundle",
  async (_what, start) => {
    const app = new LinkedApp({
      "tsconfig.json": "{}",
      "src/flagged.cjs": `
        ${start}
        globalThis.flagged = module.exports;
        Object.defineProperty(module.exports, "__esModule", { value: true });
        Object.defineProperty(module.exports, "hidden", { value: 1 });
        module.exports.default = "its default";
        module.exports.named = "named";
        module.exports.count = 0;
        module.exports.add = () => { flagged.count += 1; };`,
      [ENTRY]: `
        import * as star from "./module";
        import "./plain/file";
        import "./plain/node.mts";
        import "./plain/later.cjs";
        import "./common.cts";
        import "unnamed";
        log(Object.keys(star).sort().join());
        import { whole } from "./whole";
        log(String(whole));
        import { add, count } from "./flagged.cjs";
        add();
        log("count " + count);`,
      "src/module.ts": uses("type: module", "./flagged.cjs"),
      // Only a `require`, which is no default import.
      "src/whole.ts": 'export const whole = require("./flagged.cjs").default;',
      "src/plain/package.json": "{}",
      "src/plain/file.ts": uses("no type", "../flagged.cjs"),
      "src/plain/node.mts": uses(".mts", "../flagged.cjs"),
      "src/plain/later.cjs":
        'import("../flagged.cjs").then((late) => log(".cjs " + String(late.default)));',
      "src/common.cts": `
        import byDefault from "./flagged.cjs";
        log(".cts " + String(byDefault));
        exports.mark = 1;`,
      "node_modules/unnamed/package.json": '{"name":"unnamed"}',
      "node_modules/unnamed/index.js": uses(
        "package without a type",
        "../../src/flagged.cjs",
      ),
    });
    const { bundle, modules } = await bothLogs(app);
    expect(modules).toEqual(bundle);
    expect(modules).toContain('["type: module","default","everything"]');
    expect(modules).toContain('["no type","default","its default"]');
    expect(modules).toContain('[".mts","default of import()","everything"]');
    expect(modules).toContain(".cts its default");
    expect(modules).toContain("count 1");
  },
);

test("modules get each other's exports as in the bundle", async () => {
  const app = new LinkedApp({
    [ENTRY]: `
      import App, { version } from "./app";
      import * as barrel from "./barrel";
      import settings, { size } from "./settings.json";
      import typed from "./settings.json" with { type: "json" };
      import onlyTyped from "./typed.json" with { type: "json" };
      import note from "./note.txt";
      import common from "./common.cjs";
      import "./style.css";
      const show = (...values) => log(JSON.stringify(values));
      show(App(), version);
      show(Object.keys(barrel).sort(), barrel.one, barrel.inner.two);
      show(settings, size, typed, onlyTyped, note, common);
      import("./later").then((later) => show(Object.keys(later), later.default));`,
    "src/app.ts": `
      import { back } from "./cycle";
      export const version = 3;
      export const early = () => "early";
      log(back());
      export default function App() { return "App"; }`,
    "src/cycle.ts": `
      import App, { early } from "./app";
      export const back = () => typeof App + " " + typeof early + " " + App();`,
    "src/barrel.ts": 'export * from "./one"; export * as inner from "./two";',
    "src/one.ts": "export const one = 1; export default 'not in a star';",
    "src/two.ts":
      'import { one } from "./barrel"; export const two = () => one; log(two());',
    "src/settings.json": '{"size":12,"default":4}',
    "src/typed.json": '{"mark":5}',
    "src/note.txt": "a note",
    "src/common.cjs": "module.exports = ['common', typeof require];",
    "src/style.css": '@import "./base.css"; a { color: red }',
    "src/base.css": "b { color: red }",
    "src/later.ts": "export default 'late'; export const more = 1;",
  });
  const { bundle, modules } = await bothLogs(app);
  expect(modules).toEqual(bundle);
  expect(modules).toContain(
    '[{"size":12,"default":4},12,{"size":12,"default":4},{"mark":5},"a note",["common","function"]]',
  );
  expect(modules).toContain('[["default","more"],"late"]');
});

test("import() runs a module once, when first asked, and gives its newest code", async () => {
  const app = new LinkedApp({
    "src/tsconfig.json": "{}",
    [ENTRY]:
      "globalThis.load = () => import('./late').then(({ default: late }) => log(late));",
    "src/late.ts": "log('late runs'); export default 'first';",
  });
  const full = await app.build();
  const { run, evaluate, takeLog } = await running(full);
  const load = async () => {
    evaluate("load()");
    await new Promise(setImmediate);
    return takeLog();
  };
  expect(takeLog()).toEqual([]);
  run(
    patchOf(
      await app.build({
        "src/late.ts": "log('late runs'); export default 'second';",
      }),
      full,
    ),
  );
  expect(takeLog()).toEqual([]);
  expect(await load()).toEqual(["late runs", "second"]);
  expect(await load()).toEqual(["second"]);
});

test("a component's file that turns from CommonJS into an ES module is imported anew", async () => {
  const app = new LinkedApp({
    [ENTRY]: 'import part from "./part/index.js"; log(typeof part);',
    "src/part/package.json": "{}",
    "src/part/index.js":
      "function Part() {} exports.__esModule = true; exports.default = Part;",
  });
  const full = await app.build();
  expect(full.graph.modules[ENTRY]?.nodeImports).toEqual(["./part/index.js"]);
  const { run, takeLog } = await running(full);
  const patch = patchOf(
    await app.build({
      "src/part/index.js": "export default function Part() {}",
    }),
    full,
  );
  // React takes the component for the one before, for which alone nothing else would run.
  expect(run(patch)).toEqual({
    refreshed: ["src/part/index.js", ENTRY],
    changed: 2,
  });
  expect(takeLog()).toEqual(["object", "function"]);
});

test("a module esbuild gives helpers of its own runs, and what is not in the build stays out", async () => {
  const app = new LinkedApp({
    [ENTRY]: `
      async function* values() { yield 1; yield 2; }
      async function go() {
        using held = { [Symbol.dispose]() { log("disposed"); } };
        for await (const value of values()) log(value);
      }
      let optional = "none";
      try { optional = require("not-installed"); } catch {}
      log(optional);
      globalThis.far = () => require("https://example.com/far.js");
      go();`,
  });
  const built = await app.built();
  const records = built.metafile.inputs[ENTRY]?.imports ?? [];
  expect(records.map(({ path }) => path)).toContain("<runtime>");
  const full = refreshBuild(built);
  expect(full.graph.modules[ENTRY]?.imports).toEqual({});
  const { run, takeLog } = await running(full);
  await new Promise(setImmediate);
  expect(takeLog()).toEqual(["none", 1, 2, "disposed"]);
  expect(run(patchOf(await app.build({ "src/more.ts": "" }), full))).toEqual({
    refreshed: [],
    changed: 0,
  });
});

test.each<[string, AppFiles, string]>([
  [
    "a data: URL",
    { [ENTRY]: `import "data:text/javascript,log(1)";` },
    "<data:text/javascript,log(1)> cannot be compiled by itself, because it is no file",
  ],
  [
    "a script imported as a text",
    {
      [ENTRY]: 'import text from "./other" with { type: "text" }; log(text);',
      "src/other.ts": "export {};",
    },
    'src/other.ts cannot be compiled by itself, because it is imported with the attributes {"type":"text"}',
  ],
  [
    "a script imported as both a text and a script",
    {
      [ENTRY]: `
        import text from "./other" with { type: "text" };
        import * as other from "./other";
        log(text, other);`,
      "src/other.ts": "export {};",
    },
    'src/other.ts cannot be compiled by itself, because it is imported with the attributes {"type":"text"}',
  ],
  [
    "a text imported as JSON",
    {
      [ENTRY]:
        'import data from "./data.txt" with { type: "json" }; log(data);',
      "src/data.txt": "{}",
    },
    'src/data.txt cannot be compiled by itself, because it is imported with the attributes {"type":"json"}',
  ],
  [
    "a package with a file for import and one for require, used by both",
    {
      [ENTRY]: 'import * as a from "dual"; log(a, require("dual"));',
      "node_modules/dual/package.json":
        '{"name":"dual","exports":{"import":"./a.mjs","require":"./b.cjs"}}',
      "node_modules/dual/a.mjs": "export const a = 1;",
      "node_modules/dual/b.cjs": "exports.b = 1;",
    },
    `${ENTRY} both imports and requires "dual", and a bundle gives it something else each time; use one of the two`,
  ],
  [
    "a CommonJS file that a Node ES module imports and requires",
    {
      [ENTRY]: 'import a from "./a.cjs"; log(a, require("./a.cjs"));',
      "src/a.cjs": "exports.a = 1;",
    },
    `${ENTRY} both imports and requires "./a.cjs", and a bundle gives it something else each time; use one of the two`,
  ],
])("an app with %s runs as a bundle only", async (_what, files, message) => {
  const app = new LinkedApp(files);
  const building = app.build();
  await expect(building).rejects.toThrow(RefreshCompileError);
  await expect(building).rejects.toThrow(message);
});

test("one that imports and requires the same ES module or JSON file is linked", async () => {
  const app = new LinkedApp({
    [ENTRY]: `
      import { a } from "./a";
      import data from "./data.json";
      log(a === require("./a").a && data === require("./data.json"));`,
    "src/a.ts": "export const a = {};",
    "src/data.json": "{}",
  });
  const { bundle, modules } = await bothLogs(app);
  expect(modules).toEqual([true]);
  expect(bundle).toEqual([true]);
});

/** What an app asks of storage that has kept nothing and loses what it is given. */
const NOTHING_STORED = ((request: StorageRequest) => {
  if (request.op === "get") return request.keys.map(() => null);
  if (request.op === "keys") return [];
  return request.op === "persistent" ? false : undefined;
}) as StorageMember;

test.each(globSync("*/package.json", { cwd: EXAMPLES }).map(dirname))(
  "the example %s is linked whole, and draws what its bundle draws",
  async (example) => {
    const app = join(EXAMPLES, example);
    const compiler = new RefreshCompiler({
      app,
      dekto: fileURLToPath(new URL("../../dekto", import.meta.url)),
      transform: transformSync,
    });
    const built = await buildApp(app, compiler, {
      build: 1,
      entry: "src/index.tsx",
    });
    const drawnBy = (script: string) => {
      const realm = createRealm(script, {
        // As RefreshApp has it.
        intrinsics: "own",
        environmentService: true,
        services: () => ({
          getUpdates: () => NO_UPDATE,
          listenUpdates: () => {},
          storage: NOTHING_STORED,
        }),
      });
      realm.drain();
      expect(realm.errors).toEqual([]);
      return realm.batches;
    };
    const { script } = fullScript(refreshBuild(built), await refreshRuntime());
    const drawn = drawnBy(script);
    expect(drawn).not.toEqual([]);
    expect(drawn).toEqual(drawnBy(Buffer.from(built.bundle).toString()));
  },
);

// From save to save.

/** An entry that logs what three modules export, and runs again whenever one changes. */
const THREE = {
  [ENTRY]: `
    import { a } from "./a";
    import { b } from "./b";
    import { c } from "./c";
    log([a, b, c].join());`,
  "src/a.ts": "export const a = 'a1';",
  "src/b.ts": "export const b = 'b1';",
  "src/c.ts": "export const c = 'c1';",
};

test("each patch has every module that is not as it was loaded, and no other", async () => {
  const app = new LinkedApp(THREE);
  const full = await app.build();
  const { run, takeLog } = await running(full);
  expect(takeLog()).toEqual(["a1,b1,c1"]);
  const save = async (edit: AppFiles) => {
    const patch = patchOf(await app.build(edit), full);
    const { refreshed } = run(patch);
    return { defined: definedBy(patch), refreshed, logged: takeLog() };
  };
  expect(await save({ "src/a.ts": "export const a = 'a2';" })).toEqual({
    defined: ["src/a.ts"],
    refreshed: ["src/a.ts", ENTRY],
    logged: ["a2,b1,c1"],
  });
  // Cumulative, so an engine that missed the one before gets that too.
  expect(await save({ "src/b.ts": "export const b = 'b2';" })).toEqual({
    defined: ["src/a.ts", "src/b.ts"],
    refreshed: ["src/b.ts", ENTRY],
    logged: ["a2,b2,c1"],
  });
  // The engine has the code of both edits, and nothing but the graph tells it to go back.
  expect(
    await save({
      "src/a.ts": THREE["src/a.ts"],
      "src/b.ts": THREE["src/b.ts"],
    }),
  ).toEqual({
    defined: [],
    refreshed: ["src/a.ts", "src/b.ts", ENTRY],
    logged: ["a1,b1,c1"],
  });
  expect(await save({})).toEqual({ defined: [], refreshed: [], logged: [] });
});

test("a patch that came after one the engine never ran brings both edits", async () => {
  const app = new LinkedApp(THREE);
  const full = await app.build();
  const { run, takeLog } = await running(full);
  await app.build({ "src/a.ts": "export const a = 'a2';" });
  const { refreshed } = run(
    patchOf(await app.build({ "src/c.ts": "export const c = 'c2';" }), full),
  );
  expect(refreshed).toEqual(["src/a.ts", "src/c.ts", ENTRY]);
  expect(takeLog()).toEqual(["a1,b1,c1", "a2,b1,c2"]);
});

test("a module that is removed, renamed or added leaves and comes with its importers", async () => {
  const app = new LinkedApp(THREE);
  const full = await app.build();
  const { run, takeLog } = await running(full);
  const save = async (edit: AppFiles) => {
    const build = await app.build(edit);
    const patch = patchOf(build, full);
    run(patch);
    return {
      defined: definedBy(patch),
      modules: Object.keys(build.graph.modules).sort(),
      logged: takeLog().at(-1),
    };
  };
  const entry = THREE[ENTRY];
  expect(
    await save({
      [ENTRY]: entry.replace('import { c } from "./c";', "const c = 'none';"),
    }),
  ).toEqual({
    defined: [ENTRY],
    modules: ["src/a.ts", "src/b.ts", ENTRY],
    logged: "a1,b1,none",
  });
  // The same text under another name is a module the engine does not have.
  expect(
    await save({
      [ENTRY]: entry.replace('"./c"', '"./renamed"'),
      "src/renamed.ts": THREE["src/c.ts"],
    }),
  ).toEqual({
    defined: [ENTRY, "src/renamed.ts"],
    modules: ["src/a.ts", "src/b.ts", ENTRY, "src/renamed.ts"],
    logged: "a1,b1,c1",
  });
  expect(await save({ [ENTRY]: entry })).toEqual({
    defined: [],
    modules: ["src/a.ts", "src/b.ts", "src/c.ts", ENTRY],
    logged: "a1,b1,c1",
  });
  // A package that was not there runs like any new module, and is no reason to reload.
  expect(
    await save({
      [ENTRY]: entry.replace('"./c"', '"pack"'),
      "node_modules/pack/package.json": '{"name":"pack"}',
      "node_modules/pack/index.js": "exports.c = 'packed';",
    }),
  ).toEqual({
    defined: ["node_modules/pack/index.js", ENTRY],
    modules: ["node_modules/pack/index.js", "src/a.ts", "src/b.ts", ENTRY],
    logged: "a1,b1,packed",
  });
});

test("an import that means another module now is a change, though no module's code is", async () => {
  // Every module is there before and after, with the text it had.
  const app = new LinkedApp({
    [ENTRY]: `
      import { a } from "./a.ts";
      import { name } from "pack";
      log(name);
      log(a);`,
    "src/a.ts":
      'import "../node_modules/pack/one.js"; import "../node_modules/pack/two.js"; export const a = 1;',
    "node_modules/pack/package.json": '{"name":"pack","main":"one.js"}',
    "node_modules/pack/one.js": "exports.name = 'one';",
    "node_modules/pack/two.js": "exports.name = 'two';",
  });
  const full = await app.build();
  const { run, takeLog } = await running(full);
  expect(takeLog()).toEqual(["one", 1]);
  const patch = patchOf(
    await app.build({
      "node_modules/pack/package.json": '{"name":"pack","main":"two.js"}',
    }),
    full,
  );
  expect(definedBy(patch)).toEqual([]);
  expect(run(patch)).toEqual({ refreshed: [ENTRY], changed: 1 });
  expect(takeLog()).toEqual(["two", 1]);
});

/** An app of every kind of file. */
const KINDS = {
  [ENTRY]: `
    import { dekto } from "../linked/dekto/index";
    import { pack } from "pack";
    import { asks } from "./asks";
    log([dekto, pack, asks].join());`,
  "src/other.ts": "log('another entry');",
  "src/asks.ts": "// @refresh reload\nexport const asks = 1;",
  "linked/dekto/index.ts": "export const dekto = 1;",
  "node_modules/pack/package.json": '{"name":"pack"}',
  "node_modules/pack/index.js": "exports.pack = 1;",
};

test.each<[string, AppFiles, Partial<BuildSettings>, Reload]>([
  [
    "a file of dekto",
    { "linked/dekto/index.ts": "export const dekto = 2;" },
    {},
    { module: "linked/dekto/index.ts", reload: "is not part of the app" },
  ],
  [
    "a file of a package",
    { "node_modules/pack/index.js": "exports.pack = 2;" },
    {},
    { module: "node_modules/pack/index.js", reload: "is not part of the app" },
  ],
  [
    "a file that asks for it",
    { "src/asks.ts": "// @refresh reload\nexport const asks = 2;" },
    {},
    { module: "src/asks.ts", reload: "asks for a reload" },
  ],
  [
    "package.json",
    {},
    { surroundings: { "package.json": "2", assets: "1" } },
    { module: "package.json", reload: "changed" },
  ],
  [
    "a tsconfig.json that is new",
    {},
    {
      surroundings: { "package.json": "1", assets: "1", "tsconfig.json": "1" },
    },
    { module: "tsconfig.json", reload: "changed" },
  ],
  [
    "assets that are gone",
    {},
    { surroundings: { "package.json": "1" } },
    { module: "assets", reload: "changed" },
  ],
  [
    "the entry point",
    {},
    { entry: "src/other.ts" },
    { module: "src/other.ts", reload: "is where the app starts now" },
  ],
])(
  "a change of %s needs a reload, until it is taken back",
  async (_what, edit, settings, reload) => {
    const surroundings = { "package.json": "1", assets: "1" };
    const app = new LinkedApp(KINDS);
    const full = await app.build({}, { surroundings });
    const changed = { surroundings, ...settings };
    expect(patchScript(await app.build(edit, changed), full)).toEqual(reload);
    const back = await app.build(KINDS, { surroundings });
    expect(definedBy(patchOf(back, full))).toEqual([]);
  },
);

test("a file that asks for a reload does not need one for an edit of another file", async () => {
  const app = new LinkedApp(KINDS);
  const full = await app.build();
  const patch = patchOf(
    await app.build({ [ENTRY]: `${KINDS[ENTRY]}\nlog("more");` }),
    full,
  );
  expect(definedBy(patch)).toEqual([ENTRY]);
});

test("a full script of a later build takes the place of the first one", async () => {
  const app = new LinkedApp(THREE);
  const first = await app.build();
  const second = await app.build({ "src/a.ts": "export const a = 'a2';" });
  const { run, takeLog } = await running(second);
  expect(takeLog()).toEqual(["a2,b1,c1"]);
  const third = await app.build({ "src/b.ts": "export const b = 'b2';" });
  expect(definedBy(patchOf(third, second))).toEqual(["src/b.ts"]);
  expect(run(patchOf(third, second))).toMatchObject({ changed: 1 });
  // The engine itself refuses a patch made for a build it was not loaded with.
  expect(() => run(patchOf(third, first))).toThrow(
    "a script for build 1 cannot refresh build 2",
  );
});

test("a listener of the changed module is there once on Dekto's real facades", async () => {
  const listening = (label: string) => `
    import { Appearance } from "dekto";
    Appearance.addChangeListener(() => log("${label}"));`;
  const app = await RefreshApp.start({
    "src/index.tsx": 'import "./part";',
    "src/part.ts": listening("first"),
  });
  for (const label of ["second", "third"]) {
    await app.save({ "src/part.ts": listening(label) });
    app.takeLog();
    app.announce();
    expect(app.takeLog()).toEqual([label]);
  }
});

// Positions.

/** Where `line` and `column`, both from 1, of a script come from. */
function originOf(map: IndexSourceMap, line: number, column: number) {
  // Node's own reader of index maps. Its types know only the flat ones.
  const payload = map as unknown as ConstructorParameters<typeof SourceMap>[0];
  const entry = new SourceMap(payload).findEntry(line - 1, column - 1);
  if (!("originalSource" in entry)) return null;
  return {
    file: entry.originalSource,
    line: entry.originalLine + 1,
    column: entry.originalColumn + 1,
  };
}

/** The places of `script` in a stack, innermost first. */
function framesIn(script: string, stack: unknown) {
  return String(stack)
    .split("\n")
    .flatMap((frame) => {
      const [, name, line, column] =
        /([\w.]+):(\d+):(\d+)\)?$/.exec(frame) ?? [];
      return name === script
        ? [{ line: Number(line), column: Number(column) }]
        : [];
    });
}

/**
 * Types that go, and a function that tells where it was called from. esbuild leaves what is in
 * the regular expression as it is, and escapes it in the text.
 */
const TELLS = (mark: string) => `
type Unused = string;

interface Stack { readonly stack?: Unused }

// Called by the entry.
export const tell = (): void => {
  const é = "🙂", raw = /🙂/; log(${mark}new Error(é as string).stack);
};
`;

const TELLING = {
  [ENTRY]: `type Gone = 1;

import { tell } from "./tell";
  tell();
`,
  "src/first.cjs": "exports.one = 1;\n\n\n",
  "src/tell.ts": TELLS(""),
};

test("a stack of a full script and one of a patch lead to the text that ran", async () => {
  const app = new LinkedApp(TELLING);
  const full = await app.build();
  const loaded = fullScript(full, await refreshRuntime());
  const { evaluate, takeLog } = await engine();
  evaluate(loaded.script, "full.js");
  const edited = TELLS("/* Lines move. */\n\n  ");
  const patch = patchOf(await app.build({ "src/tell.ts": edited }), full);
  evaluate(patch.script, "patch.js");
  // What is on disk by the time of the error is neither.
  writeFiles(app.directory, { "src/tell.ts": "" });
  const tell = join(app.directory, "src/tell.ts");
  const [first, second] = takeLog();
  const [thrown, called] = framesIn("full.js", first);
  expect(originOf(loaded.map, thrown?.line ?? 0, thrown?.column ?? 0)).toEqual({
    file: tell,
    ...placeOf("new Error(", TELLING["src/tell.ts"]),
  });
  expect(originOf(loaded.map, called?.line ?? 0, called?.column ?? 0)).toEqual({
    file: join(app.directory, ENTRY),
    ...placeOf("tell();", TELLING[ENTRY]),
  });
  const [again] = framesIn("patch.js", second);
  expect(originOf(patch.map, again?.line ?? 0, again?.column ?? 0)).toEqual({
    file: tell,
    ...placeOf("new Error(", edited),
  });
  // The entry ran again, with the code and in the script it came with.
  expect(framesIn("full.js", second)).not.toEqual([]);
  expect(patch.map.sections.map(({ map }) => map.sourcesContent)).toEqual([
    [edited],
  ]);
});

test.skipIf(missing)(
  "in the real engine, too, stacks of a full script and of a refresh lead to their texts",
  async () => {
    const edited = TELLS("/* Lines move. */\n\n  ").replace(
      "log(",
      "console.log(",
    );
    const files = {
      "src/index.tsx": TELLING[ENTRY],
      "src/first.cjs": "exports.one = 1;",
      "src/tell.ts": `${TELLS("").replace("log(", "console.log(")}console.log("end");`,
    };
    const [full, patch] = await RefreshApp.scripts(files, {
      "src/tell.ts": edited,
    });
    if (patch === undefined) throw new Error("no patch");
    const { texts, problems, refreshed } = await runScripts([
      full.script,
      { refresh: patch.script },
    ]);
    expect(problems).toEqual([]);
    expect(refreshed).toEqual([
      '{"refreshed":["src/tell.ts","src/index.tsx"],"changed":1}',
    ]);
    expect(texts).toHaveLength(2);
    const [thrown, called] = framesIn("app.1.js", texts[0]);
    const place = ({ map, script }: RefreshScript, frame: typeof thrown) => {
      const { line, column } = frame ?? { line: 0, column: 0 };
      // The engine counts the bytes of a line.
      const before = Buffer.from(script.split("\n")[line - 1] ?? "")
        .subarray(0, column - 1)
        .toString();
      const origin = originOf(map, line, before.length + 1);
      return { line: origin?.line, column: origin?.column };
    };
    // The place it has of a `new` is that of the first argument, in a bundle too.
    expect(place(full, thrown)).toEqual(
      placeOf("é as string", files["src/tell.ts"]),
    );
    expect(place(full, called)).toEqual(placeOf("tell();", TELLING[ENTRY]));
    const [again] = framesIn("app.2.js", texts[1]);
    expect(place(patch, again)).toEqual(placeOf("é as string", edited));
  },
  30_000,
);

// How much work it is.

/** An app of `size` files, of which the entry imports all, and each the next and one that all do. */
function largeApp(size: number) {
  const reads = { count: 0 };
  /** Counts each member that is read of `value` or of anything in it. */
  const counted = <Value extends object>(value: Value): Value =>
    new Proxy(value, {
      get(target, name, receiver) {
        reads.count += 1;
        const member: unknown = Reflect.get(target, name, receiver);
        return typeof member === "object" && member !== null
          ? counted(member)
          : member;
      },
    });
  const record = (path: string) => ({
    path,
    original: `./${path}`,
    kind: "import-statement" as const,
  });
  const names = Array.from({ length: size }, (_, index) => `file${index}.ts`);
  const inputs: Metafile["inputs"] = {};
  const modules = new Map<string, CompiledModule>();
  for (const [index, name] of names.entries()) {
    const next = names[index + 1];
    inputs[name] = {
      bytes: 1,
      format: "esm",
      imports:
        index === 0
          ? names.map(record)
          : ["file1.ts", ...(next === undefined ? [] : [next])].map(record),
    };
    modules.set(
      `/app/${name}`,
      counted({
        code: "log(1);\n",
        hash: name,
        app: true,
        node: true,
        request: null,
        map: { version: 3, sources: [name], names: [], mappings: "AAAA" },
      }),
    );
  }
  const outputs = {
    "app.js": {
      bytes: 1,
      imports: [],
      exports: [],
      inputs: {},
      entryPoint: "file0.ts",
    },
  };
  return {
    reads,
    counted,
    modules,
    metafile: { inputs: counted(inputs), outputs },
  };
}

/** What linking a full script and a patch of every file reads, and the size of both. */
function workOf(size: number) {
  const { reads, counted, modules, metafile } = largeApp(size);
  const searches = vi.spyOn(String.prototype, "indexOf");
  const linked = refreshBuild({
    build: 1,
    app: "/app",
    metafile,
    bundle: new Uint8Array(),
    modules,
    surroundings: {},
  });
  // What is made of the modules is read as they are written.
  const build = {
    ...linked,
    graph: counted(linked.graph),
    modules: new Map(
      [...linked.modules].map(([key, module]) => [key, counted(module)]),
    ),
  };
  const full = fullScript(build, "");
  const patch = patchOf(build, {
    ...build,
    graph: { ...linked.graph, modules: {} },
  });
  const lines = searches.mock.calls.length;
  searches.mockRestore();
  expect(patch.defined.size).toBe(size);
  return {
    reads: reads.count,
    lines,
    characters: full.script.length + patch.script.length,
    sections: full.map.sections.length + patch.map.sections.length,
  };
}

test("twice as many files are twice the work to link, for 1,500 files too", () => {
  const half = workOf(750);
  const whole = workOf(1500);
  expect(whole.sections).toBe(3000);
  expect(whole.reads / half.reads).toBeLessThan(2.05);
  // Each line of a script is looked for once, and not again for every module after it.
  expect(whole.lines / half.lines).toBeLessThan(2.05);
  // Longer names count, too.
  expect(whole.characters / half.characters).toBeLessThan(2.1);
});
