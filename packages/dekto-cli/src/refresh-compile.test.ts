import { globSync, readFileSync, realpathSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createContext, Script } from "node:vm";
import { build, type Metafile, transform } from "esbuild";
import { transformSync } from "oxc-transform";
import { expect, test } from "vitest";
import { createRealm } from "../../dekto/src/realm.test-helper.js";
import { BundleMap } from "./bundle-map.js";
import { bundleOptions } from "./bundler.js";
import {
  type CompiledModule,
  loadRefreshTransform,
  type ModuleFile,
  RefreshCompileError,
  RefreshCompiler,
  type RefreshTransform,
} from "./refresh-compile.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";
import { isBuildFailure } from "./watch.js";

const ENTRY = "src/index.tsx";

/** An app in a fresh directory. Like every example it is a `"type": "module"` package. */
function makeApp(files: Readonly<Record<string, string>>): string {
  const app = realpathSync(temporaryDirectory());
  writeFiles(app, { "package.json": '{"type":"module"}', ...files });
  return app;
}

function compilerFor(
  app: string,
  transform: RefreshTransform = transformSync,
): RefreshCompiler {
  return new RefreshCompiler({
    app,
    dekto: join(app, "linked/dekto"),
    transform,
  });
}

/** A file of `app` with the format the metafile gives an ES module. */
function moduleFile(app: string, path: string): ModuleFile {
  return { path: join(app, path), format: "esm" };
}

/** The module made of the file at `path`. */
function moduleOf(
  modules: ReadonlyMap<string, CompiledModule>,
  path: string,
): CompiledModule {
  const module = modules.get(path);
  if (module === undefined) throw new Error(`no module ${path}`);
  return module;
}

/** The module one ES module of an app becomes. */
async function compileOne(
  source: string,
  path = "src/card.tsx",
): Promise<CompiledModule> {
  const app = makeApp({ [path]: source });
  const modules = await compilerFor(app).compile([moduleFile(app, path)]);
  return moduleOf(modules, join(app, path));
}

/** `code` from its first line that is not one of esbuild's CommonJS helpers. */
function body({ code }: CompiledModule): string {
  const start = code.indexOf("module.exports = __toCommonJS(");
  return start === -1 ? code : code.slice(code.indexOf("\n", start) + 1);
}

/**
 * Every refresh call of a module, in order and on one line each: `sig()` makes a signature,
 * `_s(type, …)` gives it to a type and `reg` names one.
 */
function refreshCalls({ code }: CompiledModule): string[] {
  const calls =
    /^ *(?:(?:var _s\d* = |_c\d* = |\(0, __dektoHot\.reg\)).*?;|_s\d*\(\w.*?\);)$/gms;
  return [...code.matchAll(calls)].map(([call]) =>
    call
      .replaceAll(/\(0, __dektoHot\.(\w+)\)/g, "$1")
      .replaceAll(/\s+/g, " ")
      .trim(),
  );
}

// What oxc 0.161.0 adds. Its output is React's contract, so a release that changes a line
// here needs a look at what react-refresh makes of it.

test("the transform is the release these tests are about", () => {
  const manifest = (path: string) => JSON.parse(readFileSync(path, "utf8"));
  const here = createRequire(import.meta.url);
  const installed = join(
    dirname(here.resolve("oxc-transform")),
    "package.json",
  );
  expect(manifest(installed).version).toBe("0.161.0");
  expect(
    manifest(fileURLToPath(new URL("../package.json", import.meta.url)))
      .dependencies["oxc-transform"],
  ).toBe("0.161.0");
});

test("a component gets its signature and its name, and nothing else is added", async () => {
  const source = `\
import { useState } from "react";
import { Text } from "dekto";
type Props = { readonly step: number };
export function Counter({ step }: Props) {
  const [count, setCount] = useState<number>(0);
  return <Text onPress={() => setCount(count + step)}>{count}</Text>;
}
`;
  expect(body(await compileOne(source))).toBe(`\
var import_jsx_runtime = require("react/jsx-runtime");
var import_react = require("react");
var import_dekto = require("dekto");
var _s = (0, __dektoHot.sig)();
function Counter({ step }) {
  _s();
  const [count, setCount] = (0, import_react.useState)(0);
  return /* @__PURE__ */ (0, import_jsx_runtime.jsx)(import_dekto.Text, {
    onPress: () => setCount(count + step),
    children: count
  });
}
_s(Counter, "oDgYfYHkD9Wkv4hrAPCkI/ev3YU=");
_c = Counter;
var _c;
(0, __dektoHot.reg)(_c, "Counter");
`);
});

interface GoldenCase {
  readonly name: string;
  readonly path?: string;
  readonly source: string;
  readonly calls: readonly string[];
}

const GOLDEN: readonly GoldenCase[] = [
  {
    name: "a custom hook is signed but not registered, and whoever calls it is signed with it",
    source: `
      import * as React from "react";
      import { useState as useLocal } from "react";
      import { useTheme } from "./theme";
      function useCounter(start: number) {
        const [count] = useLocal(start);
        return count;
      }
      export function Screen() {
        const theme = useTheme();
        React.useEffect(() => {}, []);
        return <i>{theme}{useCounter(1)}</i>;
      }`,
    calls: [
      "var _s = sig(), _s2 = sig();",
      '_s(useCounter, "bvmbOBAejy0h+BDdeRbCLJmuWdA=", false, function() { return [import_react.useState]; });',
      '_s2(Screen, "EylI5DnVbFHF31ryD+3em4x+mvk=", false, function() { return [import_theme.useTheme, useCounter]; });',
      "_c = Screen;",
      'reg(_c, "Screen");',
    ],
  },
  {
    name: "a hook that is not in scope at module level forces a remount",
    source: `
      import { useState } from "react";
      export function Screen({ store }) {
        const [count] = useState(0);
        return <i>{store.useValue()}{count}</i>;
      }`,
    calls: [
      "var _s = sig();",
      '_s(Screen, "jnx3dopfrr3TX4Rr98J5+m1UrBQ=", true);',
      "_c = Screen;",
      'reg(_c, "Screen");',
    ],
  },
  {
    name: "memo and forwardRef register the component and each wrapper",
    source: `
      import { forwardRef, memo, useState } from "react";
      const Plain = memo(() => <i />);
      const Inner = forwardRef<unknown, object>((props, ref) => <b ref={ref as never} />);
      export const Card = memo(forwardRef(function Named(props, ref) {
        const [open] = useState(false);
        return <Inner ref={ref}>{open}</Inner>;
      }));`,
    calls: [
      "var _s = sig();",
      "_c2 = Plain;",
      "_c4 = Inner;",
      "_c7 = Card;",
      'reg(_c, "Plain$memo");',
      'reg(_c2, "Plain");',
      'reg(_c3, "Inner$forwardRef");',
      'reg(_c4, "Inner");',
      'reg(_c5, "Card$memo$forwardRef");',
      'reg(_c6, "Card$memo");',
      'reg(_c7, "Card");',
    ],
  },
  {
    name: "a higher-order component registers what it wraps and what it returns",
    source: `
      import { withTheme } from "./theme";
      function Row() { return <i />; }
      export const Themed = withTheme(Row);
      export const Wrapped = withTheme(function Inner() { return <i />; });`,
    calls: [
      "_c = Row;",
      "_c2 = Themed;",
      "_c4 = Wrapped;",
      'reg(_c, "Row");',
      'reg(_c2, "Themed");',
      'reg(_c3, "Wrapped$withTheme");',
      'reg(_c4, "Wrapped");',
    ],
  },
  {
    name: "a component that is not exported is registered like any other",
    source: `
      import { render } from "dekto";
      import { useState } from "react";
      function App() { return <i>{useState("kept")[0]}</i>; }
      render(<App />);`,
    calls: [
      "var _s = sig();",
      '_s(App, "dR/KPsIrOGYzsRVDWdEKDlmey7w=");',
      "_c = App;",
      'reg(_c, "App");',
    ],
  },
  {
    name: "a class component and what is no component get nothing",
    source: `
      import { Component, createContext } from "react";
      export class Legacy extends Component { render() { return <i />; } }
      export const Theme = createContext("light");
      export const limit = 3;
      export const Table = { Row: () => <i /> };
      export function format(value: number) { return String(value); }`,
    calls: [],
  },
  {
    name: "a named default export is registered by its own name",
    source: "export default function Button() { return <i />; }",
    calls: ["_c = Button;", 'reg(_c, "Button");'],
  },
  {
    name: "a default export of a name is registered by that name",
    source: "const Button = () => <i />; export default Button;",
    calls: ["_c = Button;", 'reg(_c, "Button");'],
  },
  {
    name: "an anonymous default export in a file with a small initial is signed but has no name",
    path: "src/button.tsx",
    source: `
      import { useState } from "react";
      export default () => <i>{useState(0)[0]}</i>;`,
    calls: [
      "var _s = sig();",
      '_s(button_default, "rGEI62VsuwnwPY/75ViYiWAYY24=");',
    ],
  },
  {
    name: "an anonymous default export in a file with a capital initial is named after the file",
    path: "src/Button.tsx",
    source: `
      import { useState } from "react";
      export default () => <i>{useState(0)[0]}</i>;`,
    calls: [
      "var _s = sig();",
      '_s(Button_default, "rGEI62VsuwnwPY/75ViYiWAYY24=");',
      "_c = Button_default;",
      'reg(_c, "Button_default");',
    ],
  },
  {
    name: "a wrapped default export in a file with a small initial is not registered",
    path: "src/button.tsx",
    source: `
      import { memo } from "react";
      export default memo(function Inner() { return <i />; });`,
    calls: [],
  },
  {
    name: "a wrapped default export in a file with a capital initial is named after the file",
    path: "src/Button.tsx",
    source: `
      import { memo } from "react";
      export default memo(function Inner() { return <i />; });`,
    calls: [
      "_c2 = Button_default;",
      'reg(_c, "Button_default$memo");',
      'reg(_c2, "Button_default");',
    ],
  },
  {
    name: "the app's own _s and _c keep their names and the added ones give way",
    source: `
      import { useState } from "react";
      const _s = 1, _c = 2;
      export function Screen() { return <i>{useState(_s + _c)[0]}</i>; }`,
    calls: [
      "var _s2 = sig();",
      '_s2(Screen, "5Jt56YqgwVcurPY9b18XZ8LA5/Q=");',
      "_c2 = Screen;",
      'reg(_c2, "Screen");',
    ],
  },
];

test.each(GOLDEN.map((golden) => [golden.name, golden] as const))(
  "%s",
  async (_, { path, source, calls }) => {
    expect(refreshCalls(await compileOne(source, path))).toEqual(calls);
  },
);

test("the hooks of a component inside memo or forwardRef sign every layer", async () => {
  const { code } = await compileOne(`
    import { forwardRef, memo, useState } from "react";
    export const Card = memo(forwardRef(function Named() {
      return <i>{useState(false)[0]}</i>;
    }));`);
  const text = code.replaceAll(/\s+/g, " ");
  expect(text).toContain(
    "const Card = _s((0, import_react.memo)(_c2 = _s((0, import_react.forwardRef)(_c = _s(function Named() { _s(); return",
  );
  const signature = '"Hdw5EO+DplCNBEJcNuH8tsP7WZ4="';
  expect(text).toContain(
    `}, ${signature})), ${signature})), ${signature}); _c3 = Card;`,
  );
});

const EXAMPLES = fileURLToPath(new URL("../../../examples", import.meta.url));

/** Every script of the examples' apps; their tests run in Node and wait at the top level. */
function exampleScripts(): ModuleFile[] {
  return globSync("*/src/**/*.{ts,tsx}", { cwd: EXAMPLES })
    .filter((path) => !/\.(?:test|test-helper|d)\.tsx?$/.test(path))
    .map((path) => ({ path: join(EXAMPLES, path), format: "esm" }));
}

/** `code` as it would be if oxc had added nothing. */
function withoutRefreshCalls(code: string): string {
  const signed =
    /, "[\w+/]{27}="(?:, (?:true|false)(?:, function\(\) \{\n.*?\n *\})?)?\)/;
  return code
    .replaceAll(
      /^ *(?:var _s\d* = |var _c\d*[,;]|_s\d*\(\)|_c\d* = \w+;|\(0, __dektoHot\.reg\)).*\n/gm,
      "",
    )
    .replaceAll(new RegExp(`^ *_s\\d*\\([\\w.]+${signed.source};\n`, "gms"), "")
    .replaceAll(new RegExp(signed, "gs"), "")
    .replaceAll(/\b(?:_c\d* = |_s\d*\()/g, "");
}

test("oxc reads every script of the examples as esbuild writes it, and adds nothing but the calls", async () => {
  const files = exampleScripts();
  expect(files.length).toBeGreaterThan(50);
  const plain = compilerFor(EXAMPLES, (name, code, options) =>
    transformSync(name, code, { ...options, jsx: { refresh: false } }),
  );
  const refreshed = await compilerFor(EXAMPLES).compile(files);
  const unchanged = await plain.compile(files);
  let registered = 0;
  for (const { path } of files) {
    const { code } = moduleOf(refreshed, path);
    expect(withoutRefreshCalls(code), path).toBe(
      moduleOf(unchanged, path).code,
    );
    registered += code.split("__dektoHot.reg").length - 1;
  }
  expect(registered).toBeGreaterThan(50);
});

// What a module means: the same files, run as modules and as the bundle of today.

/** An app's development bundle, and the files it is made of. */
async function bundleOf(app: string) {
  const { outputFiles, metafile } = await build({
    ...bundleOptions({
      entry: `./${ENTRY}`,
      outfile: join(app, "dist/app.js"),
      production: false,
      write: false,
    }),
    write: false,
    absWorkingDir: app,
    logLevel: "silent",
    metafile: true,
  });
  const script = outputFiles.find(({ path }) => path.endsWith(".js"));
  if (script === undefined) throw new Error("no bundle");
  const files = Object.entries(metafile.inputs).map(
    ([key, { format }]): ModuleFile => ({ path: resolve(app, key), format }),
  );
  return { script: script.text, metafile, files };
}

/** The globals the code of a test uses, and what it logged. */
function host() {
  const logged: unknown[] = [];
  const registered: string[] = [];
  const signature = () => (type: unknown) => type;
  const context = createContext({
    log: (value: unknown) => logged.push(JSON.parse(JSON.stringify(value))),
    __dektoHot: {
      hook: undefined,
      reg: (_type: unknown, name: string) => registered.push(name),
      sig: signature,
    },
  });
  return { context, logged, registered };
}

/** Runs the modules of a build from its entry, with a `require` that only looks them up. */
function runModules(
  app: string,
  { inputs }: Metafile,
  modules: ReadonlyMap<string, CompiledModule>,
) {
  const realm = host();
  const loaded = new Map<string, { exports: unknown }>();
  const load = (key: string): unknown => {
    const known = loaded.get(key);
    if (known !== undefined) return known.exports;
    const module = { exports: {} };
    loaded.set(key, module);
    const path = join(app, key);
    const run = new Script(
      `(function (exports, module, require) {\n${moduleOf(modules, path).code}\n})`,
      { filename: path },
    ).runInContext(realm.context);
    run(module.exports, module, (specifier: string) => {
      const found = inputs[key]?.imports.find(
        ({ original }) => original === specifier,
      );
      if (found === undefined) throw new Error(`${key} requires ${specifier}`);
      return load(found.path);
    });
    return module.exports;
  };
  load(ENTRY);
  return realm;
}

/** A stand-in for React that shows what JSX became. */
const FAKE_REACT = {
  "node_modules/react/package.json":
    '{"name":"react","exports":{".":"./index.js","./jsx-runtime":"./jsx-runtime.js"}}',
  "node_modules/react/index.js": "exports.useState = (value) => [value];",
  "node_modules/react/jsx-runtime.js":
    "exports.jsx = (type, props) => ({ type: typeof type === 'function' ? type(props) : type, props });",
};

test("modules that require each other run as the bundle does", async () => {
  const app = makeApp({
    ...FAKE_REACT,
    [ENTRY]: `
      import App, { version } from "./app";
      import * as barrel from "./barrel";
      import settings, { size } from "./settings.json";
      import note from "./note.txt";
      import common, { flag } from "./common.cjs";
      import packaged from "packaged";
      import plain, { extra } from "plain";
      import "./style.css";
      import "./effect";
      log(["default", typeof App, version, <App name="first" />]);
      log(["barrel", Object.keys(barrel).sort(), barrel.one, barrel.inner.two]);
      log(["data", settings, size, note]);
      log(["common", common, flag]);
      log(["packages", packaged, plain, extra]);
      import("./later").then(({ default: later }) => log(["later", later()]));
      log(process.env.NODE_ENV);
    `,
    "src/app.tsx": `
      import { useState } from "react";
      import { back } from "./cycle";
      export const version = 3;
      export const early = () => "early";
      log(["app", back()]);
      export default function App({ name }: { name: string }) {
        return <i>{useState(name)[0]}</i>;
      }`,
    "src/cycle.ts": `
      import App, { early } from "./app";
      export const back = () => [typeof App, typeof early];`,
    "src/barrel.ts": `export * from "./one"; export * as inner from "./two.mts";`,
    "src/one.ts": "export const one = 1; export default 'not in a star';",
    // Node reads an .mts file as an ES module whatever the package says.
    "src/two.mts": `import App from "./app"; export const two = typeof App;`,
    "src/settings.json": '{"size":12}',
    "src/note.txt": "a note",
    "src/common.cjs":
      "log(['common runs', typeof require]); module.exports = { flag: true };",
    "src/style.css": "a { color: red }",
    "src/effect.ts": "log(['effect', typeof this]);",
    "src/later.ts": "export default () => 'late';",
    "node_modules/packaged/package.json":
      '{"name":"packaged","type":"module","exports":"./index.js"}',
    "node_modules/packaged/index.js":
      "import inner from './inner.js'; export default inner + 1;",
    "node_modules/packaged/inner.js": "export default 1;",
    "node_modules/plain/package.json":
      '{"name":"plain","exports":"./index.js"}',
    "node_modules/plain/index.js": "exports.extra = 2;",
  });
  const { script, metafile, files } = await bundleOf(app);
  const bundled = host();
  new Script(script).runInContext(bundled.context);
  const modules = await compilerFor(app).compile(files);
  const { logged, registered } = runModules(app, metafile, modules);
  // `import()` settles in microtasks of this thread.
  await new Promise(setImmediate);
  expect(logged).toEqual(bundled.logged);
  expect(logged).toContainEqual(["default", "function", 3, expect.anything()]);
  expect(logged).toContainEqual(["later", "late"]);
  expect(logged).toContainEqual(["packages", 2, { extra: 2 }, 2]);
  expect(registered).toEqual(["App"]);
});

test("the gallery's modules, React's and Dekto's among them, draw what its bundle draws", async () => {
  const app = join(EXAMPLES, "gallery");
  const { script, metafile, files } = await bundleOf(app);
  const compiler = new RefreshCompiler({
    app,
    dekto: fileURLToPath(new URL("../../dekto", import.meta.url)),
    transform: transformSync,
  });
  const modules = await compiler.compile(files);
  const imports = Object.entries(metafile.inputs).map(([key, input]) => [
    key,
    Object.fromEntries(
      input.imports.map(({ original, path }) => [original, path]),
    ),
  ]);
  const factories = files.map(
    ({ path }, index) =>
      `${JSON.stringify(imports[index]?.[0])}: function (exports, module, require) {\n${moduleOf(modules, path).code}\n}`,
  );
  const linked = `"use strict";
      const imports = ${JSON.stringify(Object.fromEntries(imports))};
      const factories = {${factories.join(",\n")}};
      const loaded = {};
      const load = (key) => {
        if (loaded[key] === undefined) {
          const module = (loaded[key] = { exports: {} });
          factories[key](module.exports, module, (name) => load(imports[key][name]));
        }
        return loaded[key].exports;
      };
      load(${JSON.stringify(ENTRY)});`;
  const registered: string[] = [];
  const run = (code: string) => {
    const realm = createRealm(code, {
      environmentService: true,
      globals: {
        __dektoHot: {
          hook: undefined,
          reg: (_type: unknown, name: string) => registered.push(name),
          sig: () => (type: unknown) => type,
        },
      },
    });
    realm.drain();
    expect(realm.errors).toEqual([]);
    return realm.batches;
  };
  const drawn = run(linked);
  expect(registered.length).toBeGreaterThan(0);
  expect(drawn.length).toBeGreaterThan(0);
  expect(drawn).toEqual(run(script));
});

test("a default import of a CommonJS package is its `default` if it says __esModule", async () => {
  const app = makeApp({
    [ENTRY]: 'import flagged from "flagged"; log(flagged);',
    "node_modules/flagged/package.json":
      '{"name":"flagged","exports":"./index.js"}',
    "node_modules/flagged/index.js":
      "exports.__esModule = true; exports.default = 'its default';",
  });
  const { script, metafile, files } = await bundleOf(app);
  const modules = await compilerFor(app).compile(files);
  expect(runModules(app, metafile, modules).logged).toEqual(["its default"]);
  // The one difference: in a `"type": "module"` package the bundle follows Node and takes
  // all of `module.exports`. Only who runs the modules knows that a package is CommonJS.
  const bundled = host();
  new Script(script).runInContext(bundled.context);
  expect(bundled.logged).toEqual([
    { __esModule: true, default: "its default" },
  ]);
});

test("a file compiles with the tsconfig.json it has in the bundle", async () => {
  const app = makeApp({
    "tsconfig.json": JSON.stringify({
      compilerOptions: {
        experimentalDecorators: true,
        jsxImportSource: "other",
        useDefineForClassFields: false,
      },
    }),
    "src/card.tsx": `
      export class Model { declared: number; }
      @seal class Sealed {}
      export const Card = () => <i />;`,
  });
  const path = join(app, "src/card.tsx");
  const modules = await compilerFor(app).compile([{ path, format: "esm" }]);
  const { code } = moduleOf(modules, path);
  expect(code).toContain('require("other/jsx-runtime")');
  expect(code).toContain("__decorateClass(");
  expect(code).not.toContain("declared");
});

const COMPONENT = `
import { useState } from "react";
export const Part = () => <i>{useState(0)[0]}</i>;
`;

test("only the app's own scripts get refresh calls, linked packages included", async () => {
  const files = {
    "src/part.tsx": COMPONENT,
    "../library/src/part.tsx": COMPONENT,
    "node_modules/package/part.tsx": COMPONENT,
    "linked/dekto/src/part.tsx": COMPONENT,
    "linked/dekto-extra/part.tsx": COMPONENT,
    "src/data.json": '{"part": 1}',
  };
  const app = join(makeApp({}), "app");
  writeFiles(app, files);
  const modules = await compilerFor(app).compile(
    Object.keys(files).map((path) => ({
      path: join(app, path),
      format: path.endsWith(".json") ? undefined : "esm",
    })),
  );
  const seen = Object.keys(files).map((path) => {
    const { app: own, code } = moduleOf(modules, join(app, path));
    return [path, own, code.includes("__dektoHot")];
  });
  expect(seen).toEqual([
    ["src/part.tsx", true, true],
    ["../library/src/part.tsx", true, true],
    ["node_modules/package/part.tsx", false, false],
    ["linked/dekto/src/part.tsx", false, false],
    ["linked/dekto-extra/part.tsx", true, true],
    ["src/data.json", true, false],
  ]);
});

test("a CommonJS file of the app stays one, and its component is registered", async () => {
  const app = makeApp({
    ...FAKE_REACT,
    [ENTRY]: 'import Part from "./part.cjs"; log(typeof Part);',
    "src/part.cjs":
      "function Part() { return null; }\nif (module.exports) module.exports = Part;",
  });
  const { metafile, files } = await bundleOf(app);
  const modules = await compilerFor(app).compile(files);
  const { logged, registered } = runModules(app, metafile, modules);
  expect(logged).toEqual(["function"]);
  expect(registered).toEqual(["Part"]);
});

test("a script without a format, as of a package without a type, runs and is registered", async () => {
  const app = makeApp({
    ...FAKE_REACT,
    "package.json": "{}",
    [ENTRY]: 'import "./setup";',
    "src/setup.ts": "function Part(): null { return null; }\nlog(typeof Part);",
  });
  const { metafile, files } = await bundleOf(app);
  expect(files).toContainEqual({
    path: join(app, "src/setup.ts"),
    format: undefined,
  });
  const modules = await compilerFor(app).compile(files);
  const { logged, registered } = runModules(app, metafile, modules);
  expect(logged).toEqual(["function"]);
  expect(registered).toEqual(["Part"]);
});

test("the reconciler reads the registry's hook, and React and the scheduler none", async () => {
  const counter = join(EXAMPLES, "counter");
  const { files } = await bundleOf(counter);
  const modules = await compilerFor(counter).compile(files);
  const builds = [...modules].filter(([path]) =>
    /\/cjs\/(?:react|react-reconciler|scheduler)\.development\.js$/.test(path),
  );
  expect(builds).toHaveLength(3);
  for (const [path, { code, app }] of builds) {
    const readsHook = code.includes("__dektoHot.hook");
    expect([path, readsHook, app]).toEqual([
      path,
      path.includes("/react-reconciler/"),
      false,
    ]);
    expect(code).not.toContain("__REACT_DEVTOOLS_GLOBAL_HOOK__");
    // Dekto's patch of the reconciler, as in the bundle.
    expect(code.includes("getHostSiblingForPlacement")).toBe(readsHook);
  }
});

// `// @refresh` comments.

test.each([
  ["// @refresh reset", "reset"],
  ["//@refresh reload", "reload"],
  ["/* @refresh reset */", "reset"],
  ["/** @refresh reload */", "reload"],
  ["/**\n * A clock.\n * @refresh reset\n */", "reset"],
  [
    "const a = 1;\r\n  // @refresh reset: the timer has to start again\r\n",
    "reset",
  ],
  ["// @refresh reset\n// @refresh reload", "reload"],
  ["// @refresh reload\n// @refresh reset", "reload"],
  ["﻿// @refresh reset", "reset"],
  ["", null],
  ["// @refresh", null],
  ["// @refresh resetting", null],
  ["// refresh reset", null],
  ["// Add @refresh reset to start over.", null],
  ['const help = "// @refresh reset";', null],
  ["const help = `/* @refresh reload */`;", null],
])("%j asks for %s", async (text, request) => {
  const { request: found, code } = await compileOne(
    `${text}\nexport const One = () => null;`,
  );
  expect(found).toBe(request);
  expect(code).toContain('"One"');
});

test("a @refresh comment of a package or of Dekto asks for nothing", async () => {
  const path = "node_modules/package/index.js";
  const { request } = await compileOne("// @refresh reload\nexport {};", path);
  expect(request).toBeNull();
});

// The cache.

/** A compiler that records which files oxc was given. */
function recording(app: string) {
  const transformed: string[] = [];
  const compiler = compilerFor(app, (name, code, options) => {
    transformed.push(name);
    return transformSync(name, code, options);
  });
  return { compiler, taken: () => transformed.splice(0) };
}

test("a save compiles the file that changed, and no other", async () => {
  const app = makeApp({
    "src/a.ts": "export const a = 1;",
    "src/b.ts": "export const b = 1;",
  });
  const { compiler, taken } = recording(app);
  const files = [moduleFile(app, "src/a.ts"), moduleFile(app, "src/b.ts")];
  const a = join(app, "src/a.ts");
  const b = join(app, "src/b.ts");
  const first = await compiler.compile(files);
  expect(taken()).toEqual(["a.ts", "b.ts"]);

  writeFiles(app, { "src/b.ts": "export const b = 2;" });
  const second = await compiler.compile(files);
  expect(taken()).toEqual(["b.ts"]);
  expect(moduleOf(second, a)).toBe(moduleOf(first, a));
  expect(moduleOf(second, b).code).toContain("b = 2");
  expect(moduleOf(second, b).hash).not.toBe(moduleOf(first, b).hash);

  // Back to a text of two builds ago: the same module again, whatever made it.
  writeFiles(app, { "src/b.ts": "export const b = 1;" });
  const third = await compiler.compile(files);
  expect(taken()).toEqual(["b.ts"]);
  expect(moduleOf(third, b)).toEqual(moduleOf(first, b));
});

test("an edit made while a file compiles is the next build's", async () => {
  const path = "src/a.ts";
  const app = makeApp({ [path]: "export const a = 1;" });
  const compiler = compilerFor(app);
  const compile = async () =>
    moduleOf(await compiler.compile([moduleFile(app, path)]), join(app, path));
  const running = compile();
  // Before esbuild has asked for the file.
  writeFiles(app, { [path]: "export const a = 2;" });
  const first = await running;
  expect(first.code).toContain("a = 1");
  expect((await compile()).code).toContain("a = 2");
  writeFiles(app, { [path]: "export const a = 1;" });
  expect(await compile()).toEqual(first);
});

test("an edit that leaves the code as it was still changes the hash, since the lines move", async () => {
  const one = await compileOne("export const a = 1;");
  const two = await compileOne("// A comment.\nexport const a = 1;");
  expect(two.code).toBe(one.code);
  expect(two.hash).not.toBe(one.hash);
});

test("a file is compiled again if its format changes or a build was without it", async () => {
  const app = makeApp({ "src/a.js": "const a = 1;" });
  const { compiler, taken } = recording(app);
  const path = join(app, "src/a.js");
  await compiler.compile([{ path, format: "esm" }]);
  await compiler.compile([{ path, format: "cjs" }]);
  expect(taken()).toEqual(["a.js", "a.js"]);
  expect(await compiler.compile([])).toEqual(new Map());
  await compiler.compile([{ path, format: "cjs" }]);
  expect(taken()).toEqual(["a.js"]);
});

test("forget makes a changed tsconfig.json count", async () => {
  const path = "src/card.tsx";
  const app = makeApp({ [path]: "export const Card = () => <i />;" });
  const { compiler, taken } = recording(app);
  const files = [moduleFile(app, path)];
  const compile = async () =>
    moduleOf(await compiler.compile(files), join(app, path));
  const before = await compile();
  writeFiles(app, {
    "tsconfig.json": '{"compilerOptions":{"jsxImportSource":"other"}}',
  });
  expect(await compile()).toBe(before);
  compiler.forget();
  const after = await compile();
  expect(after.code).toContain('require("other/jsx-runtime")');
  // The text is the same, so only the code tells the two apart.
  expect(after.hash).not.toBe(before.hash);
  expect(taken()).toHaveLength(2);
});

// Failures.

test("a file esbuild cannot compile rejects with esbuild's messages and leaves the cache", async () => {
  const app = makeApp({
    "src/a.ts": "export const a = 1;",
    "src/b.ts": "export const b = 1;",
  });
  const { compiler, taken } = recording(app);
  const files = [moduleFile(app, "src/a.ts"), moduleFile(app, "src/b.ts")];
  const first = await compiler.compile(files);
  taken();
  writeFiles(app, { "src/b.ts": "export const b = ;" });
  const failure = await compiler.compile(files).catch((error) => error);
  expect(isBuildFailure(failure)).toBe(true);
  expect(failure.errors).toMatchObject([
    { text: 'Unexpected ";"', location: { file: "src/b.ts", line: 1 } },
  ]);
  writeFiles(app, { "src/b.ts": "export const b = 1;" });
  expect(await compiler.compile(files)).toEqual(first);
  expect(taken()).toEqual([]);
});

test("a file esbuild would take for a pattern rejects", async () => {
  const root = makeApp({
    "app/src/index.tsx": "export {};",
    "a*b/index.ts": "export const a = 1;",
    "axxb/index.ts": "export const a = 2;",
  });
  await expect(
    compilerFor(join(root, "app")).compile([moduleFile(root, "a*b/index.ts")]),
  ).rejects.toThrow(
    new RefreshCompileError(
      `esbuild cannot compile ${join(root, "a*b/index.ts")} by itself, because its path has a *`,
    ),
  );
});

test("a file that is gone rejects", async () => {
  const app = makeApp({});
  await expect(
    compilerFor(app).compile([moduleFile(app, "src/gone.ts")]),
  ).rejects.toThrow("ENOENT");
});

test("a file oxc cannot read rejects with its name and oxc's reason", async () => {
  const app = makeApp({ "src/a.ts": "export const a = 1;" });
  const compiler = compilerFor(app, (name, _code, options) =>
    transformSync(name, "const = 1;", options),
  );
  const failure = await compiler
    .compile([moduleFile(app, "src/a.ts")])
    .catch((error) => error);
  expect(failure).toBeInstanceOf(RefreshCompileError);
  expect(failure.message).toBe(
    `oxc-transform cannot read ${join(app, "src/a.ts")} as esbuild compiled it: Unexpected token`,
  );
});

// Source maps, by real positions.

/** Where `token` is in `text`, which has it exactly once. Counts from 1, in UTF-16 units. */
function placeOf(token: string, text: string) {
  const start = text.indexOf(token);
  if (start === -1 || text.includes(token, start + 1))
    throw new Error(`not exactly one ${token}`);
  const before = text.slice(0, start).split("\n");
  return { line: before.length, column: (before.at(-1)?.length ?? 0) + 1 };
}

/** The module as `dekto dev` looks positions up in it. esbuild writes ASCII only. */
function mapOf({ code, map }: CompiledModule): BundleMap {
  return new BundleMap("/run/app.js", Buffer.from(code), JSON.stringify(map));
}

/** Where the map says `token` in the module's code comes from. */
function originOf(token: string, module: CompiledModule) {
  const map = mapOf(module);
  return map.locate({ file: map.path, ...placeOf(token, module.code) });
}

/** Lines that leave the code, or become other lines, at each of the steps. */
const MOVING = `import { useState } from "react";
import type { ReactNode } from "react";

interface Props {
  readonly children: ReactNode;
}

type Unused = Props;

// A comment.
export function Screen({ children }: Props): ReactNode {
  const [first] = useState<string>("é 🙂 ü"); const second = afterUnicode(first);
  const pattern = /ß🙂/u; const third = afterPattern(pattern);
  if (second) throw new RangeError("out of range");
  return (
    <Frame
      title="a title"
      onPress={() => pressed(third)}
    >
      {children}
    </Frame>
  );
}
`;

test("a position in the module is the one in the file, across all three steps", async () => {
  const app = makeApp({ "src/screen.tsx": MOVING });
  const path = join(app, "src/screen.tsx");
  const modules = await compilerFor(app).compile([{ path, format: "esm" }]);
  const module = moduleOf(modules, path);
  expect(module.map.sourcesContent).toEqual([MOVING]);
  for (const token of [
    "afterUnicode(",
    "afterPattern(",
    "new RangeError(",
    '"out of range"',
    "Frame,",
    '"a title"',
    "pressed(",
  ]) {
    const inSource = token === "Frame," ? "Frame\n      title" : token;
    expect([token, originOf(token, module)]).toEqual([
      token,
      { file: path, ...placeOf(inSource, MOVING) },
    ]);
  }
  // The calls oxc adds come from no line of the file.
  expect(originOf("(0, __dektoHot.reg)(_c", module)).toBeNull();
});

test("every function of the examples maps to its own line and column", async () => {
  const files = exampleScripts();
  const modules = await compilerFor(EXAMPLES).compile(files);
  let compared = 0;
  for (const { path } of files) {
    const source = readFileSync(path, "utf8");
    const module = moduleOf(modules, path);
    for (const [declaration] of source.matchAll(
      /\b(?:async )?function \w+\(/g,
    )) {
      const once = (text: string) => text.split(declaration).length === 2;
      if (!once(source) || !once(module.code)) continue;
      // esbuild gives `async` the place of the `export` before it.
      const exported = `export ${declaration}`;
      const origin =
        declaration.startsWith("async") && source.includes(exported)
          ? exported
          : declaration;
      expect([declaration, originOf(declaration, module)]).toEqual([
        declaration,
        { file: path, ...placeOf(origin, source) },
      ]);
      compared += 1;
    }
  }
  expect(compared).toBeGreaterThan(100);
});

test("an error thrown in a module is found in its file, whatever its directory is called", async () => {
  const app = join(makeApp({}), "a (1)+[%20]#?*b é");
  const thrower = `\
type Reason = string;

export const fail = (reason: Reason): never => {
  throw new Error(reason);
};
`;
  writeFiles(app, {
    "package.json": "{}",
    [ENTRY]: 'import { fail } from "./fail";\n\nfail("now");\n',
    "src/fail.ts": thrower,
  });
  const { metafile, files } = await bundleOf(app);
  const modules = await compilerFor(app).compile(files);
  const path = join(app, "src/fail.ts");
  const stack = (() => {
    try {
      runModules(app, metafile, modules);
    } catch (error) {
      // An Error of the realm is none of this one's.
      return `${Object(error).stack}`;
    }
    throw new Error("nothing was thrown");
  })();
  const frame = stack.split("\n").find((line) => line.includes(`(${path}:`));
  const [, line, column] = /:(\d+):(\d+)\)$/.exec(frame ?? "") ?? [];
  const module = moduleOf(modules, path);
  expect(
    // The module's code starts on the second line of its function.
    mapOf(module).locate({
      file: path,
      line: Number(line) - 1,
      column: Number(column),
    }),
  ).toEqual({ file: path, ...placeOf("new Error(", thrower) });
  expect(mapOf(module).sourceText(path)).toBe(thrower);
});

test("a package's own source map leads to its sources, as in the bundle", async () => {
  const original = 'export const named: string = "from a package";\n';
  const { code, map } = await transform(original, {
    loader: "ts",
    sourcemap: "external",
    sourcefile: "../src/index.ts",
    banner: "// Built.\n",
  });
  const app = makeApp({
    "node_modules/package/dist/index.js": `${code}//# sourceMappingURL=index.js.map\n`,
    "node_modules/package/dist/index.js.map": map,
  });
  const path = join(app, "node_modules/package/dist/index.js");
  const modules = await compilerFor(app).compile([{ path, format: "esm" }]);
  expect(originOf('"from a package"', moduleOf(modules, path))).toEqual({
    file: join(app, "node_modules/package/src/index.ts"),
    ...placeOf('"from a package"', original),
  });
});

// Loading oxc.

test("the transform loads on request", async () => {
  expect(await loadRefreshTransform()).toEqual({
    type: "loaded",
    transform: transformSync,
  });
});

test("an installation without oxc's native package is an answer, not a failure", async () => {
  const load = () => Promise.reject(new Error("Cannot find native binding."));
  expect(await loadRefreshTransform(load)).toEqual({
    type: "unavailable",
    reason: "Cannot find native binding.",
  });
});
