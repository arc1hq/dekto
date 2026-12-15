import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { createContext, runInContext } from "node:vm";
import { describe, expect, test } from "vitest";
import { buildCli } from "../build.js";
import { RefreshApp, refreshRuntime } from "./refresh-app.test-helper.js";
import type {
  Graph,
  GraphModule,
  Outcome,
} from "./refresh-runtime/contract.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// The registry of a development bundle (docs/decisions/HOT-1.md) on Dekto's real renderer
// and React's real refresh runtime, then alone with scripts no linker would write.

/** An app whose entry, like an example's, only renders what another module exports. */
const ENTRY = `
  import { render } from "dekto";
  import { App } from "./app";
  log("entry runs");
  render(<App />);`;

/**
 * Two texts, "count 0" of a component with state and a row with its own. `handlers.add`
 * counts.
 */
const APP = `
  import { Text, View } from "dekto";
  import { useState } from "react";
  import { Row } from "./row";
  import { color } from "./theme";
  import { useDoubled } from "./hooks";
  export function App() {
    const [count, setCount] = useState(0);
    handlers.add = () => setCount((value) => value + 1);
    const doubled = useDoubled(1);
    return (
      <View style={{ backgroundColor: color }}>
        <Text>{"count " + count + " " + doubled}</Text>
        <Row label="row" />
      </View>
    );
  }`;

const ROW = `
  import { Text } from "dekto";
  import { useState } from "react";
  export const Row = ({ label }: { label: string }) => {
    const [own] = useState(() => {
      log("row state");
      return 7;
    });
    return <Text>{label + " " + own}</Text>;
  };`;

const HOOKS = `
  import { useState } from "react";
  export function useDoubled(start: number) {
    const [value] = useState(start);
    return value * 2;
  }`;

const FILES = {
  "src/index.tsx": ENTRY,
  "src/app.tsx": APP,
  "src/row.tsx": ROW,
  "src/hooks.ts": HOOKS,
  "src/theme.ts": 'export const color = "#ff0000";',
};

/** The one op of a batch that changes a text and nothing else. */
const text = (value: string) => ({
  op: "text",
  id: expect.any(Number),
  text: value,
});

/** The app of {@link FILES} after `handlers.add` ran once, so that it has state to lose. */
async function counted(): Promise<RefreshApp> {
  const app = await RefreshApp.start(FILES);
  expect(await app.call("add")).toEqual([[text("count 1 2")]]);
  return app;
}

/** An app that shows the default export of the module `source` at `path`. */
function showing(
  path: string,
  source: string,
  files: Readonly<Record<string, string>> = {},
): Promise<RefreshApp> {
  return RefreshApp.start({
    "src/index.tsx": ENTRY,
    "src/app.tsx": `
      import { View } from "dekto";
      import Shown from "./${path.replace(/\.tsx?$/, "")}";
      export const App = () => <View><Shown /></View>;`,
    [`src/${path}`]: source,
    ...files,
  });
}

describe("a refresh", () => {
  test("shows a component's new code, keeps its state and is one batch", async () => {
    const app = await counted();
    expect(
      await app.save({ "src/app.tsx": APP.replace("count ", "total ") }),
    ).toEqual({
      outcome: { refreshed: ["src/app.tsx"], changed: 1 },
      batches: [[text("total 1 2")]],
    });
    expect(await app.call("add")).toEqual([[text("total 2 2")]]);
    // Neither the entry nor the row ran or mounted again.
    expect(app.takeLog()).toEqual([]);
  });

  test("commits before its script returns", async () => {
    const app = await counted();
    app.write({ "src/app.tsx": APP.replace("count ", "total ") });
    const script = await app.script();
    const before = app.realm.batches.length;
    app.evaluate(script);
    expect(app.realm.batches.length - before).toBe(1);
  });

  test("of a module that is no component runs its users up to the next component", async () => {
    const app = await counted();
    const { outcome, batches } = await app.save({
      "src/theme.ts": 'export const color = "#00ff00";',
    });
    expect(outcome).toEqual({
      refreshed: ["src/theme.ts", "src/app.tsx"],
      changed: 1,
    });
    expect(batches).toEqual([[expect.objectContaining({ op: "patch" })]]);
    expect(app.takeLog()).toEqual([]);
    expect(await app.call("add")).toEqual([[text("count 2 2")]]);
  });

  test("of several modules names the changed ones first and is one batch", async () => {
    const app = await counted();
    expect(
      await app.save({
        "src/hooks.ts": HOOKS.replace("value * 2", "value * 3"),
        "src/row.tsx": ROW.replace('" "', '": "'),
      }),
    ).toEqual({
      outcome: {
        refreshed: ["src/row.tsx", "src/hooks.ts", "src/app.tsx"],
        changed: 2,
      },
      batches: [[text("count 1 3"), text("row: 7")]],
    });
  });

  test("with nothing new runs nothing", async () => {
    const app = await counted();
    expect(await app.save({})).toEqual({
      outcome: { refreshed: [], changed: 0 },
      batches: [],
    });
  });

  test("that no component stops on the way reaches the entry, whose render keeps the state", async () => {
    const entry = `
      import { render, Text } from "dekto";
      import { useState } from "react";
      import { label } from "./label";
      function App({ suffix }: { suffix: string }) {
        const [count, setCount] = useState(0);
        handlers.add = () => setCount((value) => value + 1);
        return <Text>{label + count + suffix}</Text>;
      }
      render(<App suffix="" />);`;
    const app = await RefreshApp.start({
      "src/index.tsx": entry,
      "src/label.ts": 'export { label } from "./words";',
      "src/words.ts": 'export const label = "a";',
    });
    await app.call("add");
    expect(
      await app.save({ "src/words.ts": 'export const label = "b";' }),
    ).toEqual({
      outcome: {
        refreshed: ["src/words.ts", "src/label.ts", "src/index.tsx"],
        changed: 1,
      },
      batches: [[text("b1")]],
    });
    // The entry's `render` and the refresh are one commit, also if both change something.
    expect(
      await app.save({
        "src/index.tsx": entry
          .replace("label + count", 'label + ":" + count')
          .replace('suffix=""', 'suffix="!"'),
      }),
    ).toEqual({
      outcome: { refreshed: ["src/index.tsx"], changed: 1 },
      batches: [[text("b:1!")]],
    });
  });

  test("runs modules that import each other, and each sees the new other", async () => {
    const app = await RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/app.tsx": `
        import { Text } from "dekto";
        import { useState } from "react";
        import { even } from "./even";
        export function App() {
          const [start] = useState(() => (log("app state"), 3));
          return <Text>{String(even(start))}</Text>;
        }`,
      "src/even.ts": `
        import { odd } from "./odd";
        export const even = (n: number): string => (n === 0 ? "even" : odd(n - 1));`,
      "src/odd.ts": `
        import { even } from "./even";
        export const odd = (n: number): string => (n === 0 ? "odd" : even(n - 1));`,
    });
    const { outcome, batches } = await app.save({
      "src/odd.ts": `
        import { even } from "./even";
        export const odd = (n: number): string => (n === 0 ? "ODD" : even(n - 1));`,
    });
    expect(outcome).toEqual({
      refreshed: ["src/odd.ts", "src/even.ts", "src/app.tsx"],
      changed: 1,
    });
    expect(batches).toEqual([[text("ODD")]]);
    expect(app.takeLog()).toEqual([]);
  });

  test("takes components that import each other", async () => {
    const tree = (mark: string) => `
      import { Text } from "dekto";
      import { useState } from "react";
      import { Branch } from "./branch";
      export function Tree({ depth }: { depth: number }) {
        const [own] = useState(() => (log("tree state"), depth));
        return depth === 0 ? <Text>{"${mark}" + own}</Text> : <Branch depth={depth - 1} />;
      }`;
    const app = await RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/app.tsx":
        'import { Tree } from "./tree"; export const App = () => <Tree depth={1} />;',
      "src/branch.tsx":
        'import { Tree } from "./tree"; export const Branch = (props: { depth: number }) => <Tree {...props} />;',
      "src/tree.tsx": tree("leaf "),
    });
    expect(await app.save({ "src/tree.tsx": tree("LEAF ") })).toEqual({
      outcome: { refreshed: ["src/tree.tsx"], changed: 1 },
      batches: [[text("LEAF 0")]],
    });
    expect(app.takeLog()).toEqual([]);
  });

  test("of a file an edit took back runs the code of the full script again", async () => {
    const app = await counted();
    await app.save({ "src/app.tsx": APP.replace("count ", "total ") });
    // The script leaves the module out, since it is as it was when the app was loaded.
    expect(await app.save({ "src/app.tsx": APP })).toEqual({
      outcome: { refreshed: ["src/app.tsx"], changed: 1 },
      batches: [[text("count 1 2")]],
    });
  });

  test("reaches a Modal, a Window and the rows of a List in one batch", async () => {
    const item = (label: string) => `
      import { Text } from "dekto";
      import { useState } from "react";
      export const Item = ({ name }: { name: string }) => {
        const [own] = useState(() => (log("item state"), 1));
        return <Text>{"${label} " + name + own}</Text>;
      };`;
    const app = await RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/app.tsx": `
        import { List, Modal, View, Window } from "dekto";
        import { Item } from "./item";
        const names = ["x", "y"];
        const close = () => {};
        export const App = () => (
          <View>
            <List
              data={names}
              itemExtent={20}
              keyExtractor={(name) => name}
              renderItem={({ item }) => <Item name={item} />}
            />
            <Modal visible accessibilityLabel="m" onRequestClose={close}><Item name="modal" /></Modal>
            <Window title="w" width={300} height={200} onRequestClose={close}><Item name="window" /></Window>
          </View>
        );`,
      "src/item.tsx": item("old"),
    });
    const { batches } = await app.save({ "src/item.tsx": item("new") });
    expect(batches).toHaveLength(1);
    expect(batches[0]).toHaveLength(4);
    expect(batches[0]).toEqual(
      expect.arrayContaining(
        ["x1", "y1", "modal1", "window1"].map((name) => text(`new ${name}`)),
      ),
    );
    expect(app.takeLog()).toEqual([]);
  });

  test("takes new data of a JSON file", async () => {
    const app = await showing(
      "shown.tsx",
      `import { Text } from "dekto";
       import { title } from "./data.json";
       export default () => <Text>{title}</Text>;`,
      { "src/data.json": '{"title":"old"}' },
    );
    const { batches } = await app.save({ "src/data.json": '{"title":"new"}' });
    expect(batches).toEqual([[text("new")]]);
  });

  test("finds a module that came under a name that meant another", async () => {
    const app = await counted();
    const { outcome } = await app.save({
      "src/theme.tsx": 'export const color = "#0000ff";',
    });
    // app.tsx is the same text, but its "./theme" is a file of its own now.
    expect(outcome).toEqual({ refreshed: ["src/app.tsx"], changed: 1 });
  });

  test("takes a package back that the app stopped using", async () => {
    const files = {
      "node_modules/pack/package.json": '{"name":"pack","main":"index.js"}',
      "node_modules/pack/index.js":
        "log('pack runs'); exports.label = 'packed ';",
    };
    const app = await RefreshApp.start({
      ...FILES,
      ...files,
      "src/app.tsx": APP.replace('"count "', "label").concat(
        'import { label } from "pack";',
      ),
    });
    await app.save({ "src/app.tsx": APP });
    const { outcome, batches } = await app.save({
      "src/app.tsx": APP.replace('"count "', "label").concat(
        'import { label } from "pack"; export const Other = () => null;',
      ),
    });
    expect(outcome).toMatchObject({ changed: 1 });
    expect(batches).toEqual([[text("packed 0 2")]]);
    // Its one instance is still the one everything had.
    expect(app.takeLog()).not.toContain("pack runs");
  });
});

describe("state", () => {
  test("is new for a component that gains a hook, and kept around and below it", async () => {
    const app = await counted();
    await app.save({
      "src/row.tsx": ROW.replace("return <Text>", "useState(0);\n$&"),
    });
    expect(app.takeLog()).toEqual(["row state"]);
    expect(await app.call("add")).toEqual([[text("count 2 2")]]);
  });

  test("is new for a component whose custom hook gains a hook", async () => {
    const app = await counted();
    const { outcome, batches } = await app.save({
      "src/hooks.ts": HOOKS.replace("return", "useState(0);\nreturn"),
    });
    expect(outcome).toEqual({
      refreshed: ["src/hooks.ts", "src/app.tsx"],
      changed: 1,
    });
    expect(batches).toHaveLength(1);
    expect(await app.call("add")).toEqual([[text("count 1 2")]]);
  });

  test("is new in a class component, and kept around it", async () => {
    const klass = (label: string) => `
      import { Text } from "dekto";
      import { Component } from "react";
      export class Row extends Component<{ label: string }> {
        constructor(props: { label: string }) { super(props); log("${label} made"); }
        render() { return <Text>{"${label}"}</Text>; }
      }`;
    const app = await RefreshApp.start({
      ...FILES,
      "src/row.tsx": klass("first"),
    });
    await app.call("add");
    const { batches } = await app.save({ "src/row.tsx": klass("second") });
    expect(batches).toHaveLength(1);
    expect(app.takeLog()).toEqual(["second made"]);
    expect(await app.call("add")).toEqual([[text("count 2 2")]]);
  });

  test("is new below the provider of a context whose module changed", async () => {
    const app = await RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/context.ts": `
        import { createContext } from "react";
        export const Size = createContext(1);`,
      "src/app.tsx": `
        import { useState } from "react";
        import { Size } from "./context";
        import { Leaf } from "./leaf";
        export function App() {
          const [size, setSize] = useState(5);
          handlers.add = () => setSize((value) => value + 1);
          return <Size value={size}><Leaf /></Size>;
        }`,
      "src/leaf.tsx": `
        import { Text } from "dekto";
        import { useContext, useState } from "react";
        import { Size } from "./context";
        export function Leaf() {
          useState(() => log("leaf state"));
          return <Text>{"size " + useContext(Size)}</Text>;
        }`,
    });
    await app.call("add");
    const { batches } = await app.save({
      "src/context.ts": `
        import { createContext } from "react";
        export const Size = createContext(2);`,
    });
    expect(batches).toHaveLength(1);
    expect(app.takeLog()).toEqual(["leaf state"]);
    expect(await app.call("add")).toEqual([[text("size 7")]]);
  });

  test("is new on every save of a file that asks for a reset", async () => {
    const app = await counted();
    const reset = (label: string) =>
      `// @refresh reset\n${ROW.replace('" "', `"${label}"`)}`;
    await app.save({ "src/row.tsx": reset(" - ") });
    await app.save({ "src/row.tsx": reset(" + ") });
    expect(app.takeLog()).toEqual(["row state", "row state"]);
    // Without the comment it is kept again.
    await app.save({ "src/row.tsx": ROW });
    expect(app.takeLog()).toEqual([]);
    expect(await app.call("add")).toEqual([[text("count 2 2")]]);
  });

  // oxc names neither default export, because esbuild calls it `button_default`.
  test.each([
    [
      "memo(…)",
      "export default memo(() => <Text>{LABEL + useOwn()}</Text>);",
      ["src/button.tsx"],
    ],
    [
      "a function without a name",
      "export default function () { return <Text>{LABEL + useOwn()}</Text>; }",
      // Nothing says that it is a component and no helper, so its users run too.
      ["src/button.tsx", "src/app.tsx"],
    ],
  ])(
    "is kept in %s a file with a small initial exports by default",
    async (_name, component, refreshed) => {
      const button = (label: string) => `
      import { Text } from "dekto";
      import { memo, useState } from "react";
      const LABEL = "${label}";
      const useOwn = () => useState(() => (log("button state"), 2))[0];
      ${component}`;
      const app = await showing("button.tsx", button("first "));
      expect(await app.save({ "src/button.tsx": button("second ") })).toEqual({
        outcome: { refreshed, changed: 1 },
        batches: [[text("second 2")]],
      });
      expect(app.takeLog()).toEqual([]);
    },
  );

  test("is kept in a component of a CommonJS file", async () => {
    const button = (label: string) => `
      const { Text } = require("dekto");
      const { createElement, useState } = require("react");
      module.exports = function Button() {
        const [own] = useState(() => (log("button state"), 1));
        return createElement(Text, null, "${label}" + own);
      };`;
    const app = await showing("button.cjs", button("first "));
    expect(await app.save({ "src/button.cjs": button("second ") })).toEqual({
      outcome: { refreshed: ["src/button.cjs"], changed: 1 },
      batches: [[text("second 1")]],
    });
    expect(app.takeLog()).toEqual([]);
  });
});

describe("a module that exports other components than before", () => {
  const pair = (exported: string) =>
    `
    import { Text } from "dekto";
    const First = () => <Text>first</Text>;
    const Second = () => <Text>second</Text>;
    export default ${exported};`;

  test("has its users run too, which else would show what it exported", async () => {
    const app = await showing("pair.tsx", pair("First"));
    const { outcome, batches } = await app.save({
      "src/pair.tsx": pair("Second"),
    });
    expect(outcome).toEqual({
      refreshed: ["src/pair.tsx", "src/app.tsx"],
      changed: 1,
    });
    expect(batches).toHaveLength(1);
    expect(JSON.stringify(batches)).toContain("second");
  });

  test("and passed one of Dekto on changes its users and no other use of that", async () => {
    const app = await RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/app.tsx": `
        import { Text, View } from "dekto";
        import Label from "./label";
        export const App = () => <View><Text>plain</Text><Label>label</Label></View>;`,
      "src/label.tsx": 'export { Text as default } from "dekto";',
    });
    const { outcome, batches } = await app.save({
      "src/label.tsx": `
        import { Text } from "dekto";
        import { memo } from "react";
        export default memo(({ children }: { children: string }) => <Text>{"[" + children + "]"}</Text>);`,
    });
    expect(outcome).toEqual({
      refreshed: ["src/label.tsx", "src/app.tsx"],
      changed: 1,
    });
    expect(batches).toHaveLength(1);
    expect(JSON.stringify(batches)).toContain("[label]");
    expect(JSON.stringify(batches)).not.toContain("plain");
  });

  test("has its users run too if it gains one", async () => {
    const app = await counted();
    expect(
      await app.save({
        "src/row.tsx": `${ROW}\nexport const Other = () => null;`,
      }),
    ).toEqual({
      outcome: { refreshed: ["src/row.tsx", "src/app.tsx"], changed: 1 },
      batches: [],
    });
    expect(app.takeLog()).toEqual([]);
  });

  test("has its users run too if it loses one", async () => {
    const parts = `
      import { Text } from "dekto";
      export const One = () => <Text>one</Text>;`;
    const app = await RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/app.tsx": `
        import { Text } from "dekto";
        import * as parts from "./parts";
        const names = Object.keys(parts).join();
        export const App = () => <Text>{names}</Text>;`,
      "src/parts.tsx": `${parts}\nexport const Two = () => null;`,
    });
    expect(await app.save({ "src/parts.tsx": parts })).toEqual({
      outcome: { refreshed: ["src/parts.tsx", "src/app.tsx"], changed: 1 },
      batches: [[text("One")]],
    });
  });

  test("runs a user once that changed in the same save", async () => {
    const using = (label: string) => `
      import { View } from "dekto";
      import Pair from "./pair";
      log("${label}");
      export const App = () => <View><Pair /></View>;`;
    const app = await RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/app.tsx": using("first"),
      "src/pair.tsx": pair("First"),
    });
    await app.save({
      "src/app.tsx": using("second"),
      "src/pair.tsx": pair("Second"),
    });
    expect(app.takeLog()).toEqual(["second"]);
  });

  test("runs a user twice if what lies between them has to run in turn", async () => {
    // app.tsx uses pair.tsx through a module that is no component. It changes in the same save
    // and so does the entry, which has the app's first new version by the time of the second.
    const appWith = (element: string) => `
      import { Text, View } from "dekto";
      import { useState } from "react";
      import { Shown } from "./between";
      log("app runs");
      export function App() {
        const [own] = useState(() => (log("app state"), 1));
        return <View><Text>{"${element}" + own}</Text><Shown /></View>;
      }`;
    const app = await RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/app.tsx": appWith("a"),
      "src/between.ts": `
        import Pair from "./pair";
        export const Shown = Pair;
        export const size = 1;`,
      "src/pair.tsx": pair("First"),
    });
    const { outcome, batches } = await app.save({
      "src/index.tsx": `${ENTRY}\n`,
      "src/app.tsx": appWith("b"),
      "src/pair.tsx": pair("Second"),
    });
    expect(outcome).toEqual({
      refreshed: [
        "src/pair.tsx",
        "src/app.tsx",
        "src/index.tsx",
        "src/between.ts",
      ],
      changed: 3,
    });
    // The state was kept through both.
    expect(app.takeLog()).toEqual(["app runs", "entry runs", "app runs"]);
    expect(batches).toHaveLength(1);
    expect(batches[0]).toContainEqual(text("b1"));
    expect(JSON.stringify(batches)).toContain("second");
  });
});

describe("a save that needs a reload", () => {
  const CONSTANT = `${ROW}\nexport const height = 20;`;

  test.each<[string, string, Record<string, string>, Outcome]>([
    [
      "exports more than components",
      "src/row.tsx",
      { "src/row.tsx": CONSTANT },
      { reload: "no longer exports only components", module: "src/row.tsx" },
    ],
    [
      "asks for it",
      "src/row.tsx",
      { "src/row.tsx": `// @refresh reload\n${ROW}` },
      { reload: "asks for a reload", module: "src/row.tsx" },
    ],
    [
      "is of a package",
      "node_modules/pack/index.js",
      { "node_modules/pack/index.js": "exports.size = 2;" },
      {
        reload: "is not part of the app",
        module: "node_modules/pack/index.js",
      },
    ],
  ])(
    "because a module %s leaves the app as it was, and the next one refreshes it",
    async (_why, _path, files, outcome) => {
      const app = await RefreshApp.start({
        ...FILES,
        "node_modules/pack/index.js": "exports.size = 1;",
        "src/theme.ts": `import { size } from "pack"; export const color = size === 0 ? "#000" : "#ff0000";`,
      });
      const original = Object.fromEntries(
        Object.keys(files).map((path) => [
          path,
          readFileSync(join(app.directory, path), "utf8"),
        ]),
      );
      await app.call("add");
      expect(
        await app.save({
          ...files,
          "src/app.tsx": APP.replace("count ", "total "),
        }),
      ).toEqual({ outcome, batches: [] });
      expect(await app.call("add")).toEqual([[text("count 2 2")]]);
      expect(
        await app.save({
          ...original,
          "src/app.tsx": APP.replace("count ", "sum "),
        }),
      ).toEqual({
        outcome: { refreshed: ["src/app.tsx"], changed: 1 },
        batches: [[text("sum 2 2")]],
      });
      expect(app.takeLog()).toEqual([]);
    },
  );

  test("because a module that asks for it would have to run again", async () => {
    const app = await RefreshApp.start({
      ...FILES,
      "src/app.tsx": `/* @refresh reload */${APP}`,
    });
    expect(
      (await app.save({ "src/theme.ts": 'export const color = "#fff";' }))
        .outcome,
    ).toEqual({ reload: "asks for a reload", module: "src/app.tsx" });
  });
});

describe("a module that throws while it runs again", () => {
  test("leaves every module and React with the code they had", async () => {
    const app = await counted();
    // hooks.ts and row.tsx ran and named their components when app.tsx throws.
    const files = {
      "src/hooks.ts": HOOKS.replace("value * 2", "value * 3"),
      "src/row.tsx": ROW.replace('" "', '": "'),
    };
    await expect(
      app.save({ ...files, "src/app.tsx": `${APP}\nthrow new Error("boom");` }),
    ).rejects.toThrow("boom");
    expect(await app.call("add")).toEqual([[text("count 2 2")]]);

    // A refresh of something else brings nothing of it along.
    expect(
      await app.save({
        "src/app.tsx": APP,
        "src/hooks.ts": HOOKS,
        "src/row.tsx": ROW,
        "src/theme.ts": 'export const color = "#00ff00";',
      }),
    ).toEqual({
      outcome: { refreshed: ["src/theme.ts", "src/app.tsx"], changed: 1 },
      batches: [[expect.objectContaining({ op: "patch" })]],
    });

    // Fixed, the same edits count, and the state is still there.
    expect(await app.save(files)).toEqual({
      outcome: {
        refreshed: ["src/row.tsx", "src/hooks.ts", "src/app.tsx"],
        changed: 2,
      },
      batches: [[text("count 2 3"), text("row: 7")]],
    });
    expect(app.takeLog()).toEqual([]);
  });
});

describe("a module that import() loads", () => {
  const lazy = (label: string) => `
    import { Text } from "dekto";
    import { useState } from "react";
    log("${label} runs");
    export default function Late() {
      const [own] = useState(() => (log("late state"), 1));
      return <Text>{"${label} " + own}</Text>;
    }`;
  const start = () =>
    RefreshApp.start({
      "src/index.tsx": ENTRY,
      "src/app.tsx": `
        import { Text } from "dekto";
        import { lazy, Suspense, useState } from "react";
        const Late = lazy(() => import("./late"));
        export function App() {
          const [open, setOpen] = useState(false);
          handlers.open = () => setOpen(true);
          return <Suspense fallback={<Text>wait</Text>}>{open ? <Late /> : null}</Suspense>;
        }`,
      "src/late.tsx": lazy("first"),
    });

  test("has its newest code the first time, and refreshes after that", async () => {
    const app = await start();
    expect(await app.save({ "src/late.tsx": lazy("second") })).toEqual({
      outcome: { refreshed: ["src/late.tsx"], changed: 1 },
      batches: [],
    });
    expect(app.takeLog()).toEqual([]);
    expect(JSON.stringify(await app.call("open"))).toContain("second 1");
    expect(app.takeLog()).toEqual(["second runs", "late state"]);

    expect(await app.save({ "src/late.tsx": lazy("third") })).toEqual({
      outcome: { refreshed: ["src/late.tsx"], changed: 1 },
      batches: [[text("third 1")]],
    });
    expect(app.takeLog()).toEqual(["third runs"]);
  });

  test("runs again for whoever asks next if it threw", async () => {
    const app = await RefreshApp.start({
      "src/index.tsx": `
        handlers.load = () =>
          void import("./late").then(
            ({ value }) => log(value),
            (error) => log(error.message),
          );`,
      "src/late.ts": `
        import "./once";
        globalThis.tries = (globalThis.tries ?? 0) + 1;
        if (globalThis.tries === 1) throw new Error("not yet");
        export const value = "loaded";`,
      "src/once.ts": 'log("once runs");',
    });
    await app.call("load");
    await app.call("load");
    await app.call("load");
    expect(app.takeLog()).toEqual(["once runs", "not yet", "loaded", "loaded"]);
  });
});

// The registry alone, with scripts written by hand.

/** Modules by key. `imports` maps a specifier to a key; `code` is the module's. */
type Modules = Readonly<
  Record<string, Partial<GraphModule> & { readonly code?: string }>
>;

/** An engine with nothing but the registry and `log`. */
async function engine() {
  const logged: unknown[] = [];
  const context = createContext({
    log: (value: unknown) => logged.push(value),
  });
  runInContext(await refreshRuntime(), context);
  return {
    /** The value of a script, and what it logged until then. */
    evaluate(script: string): unknown {
      return runInContext(script, context);
    },
    takeLog: () => logged.splice(0),
  };
}

/** A script for `modules`, which are all the app's own and hashed by their code. */
function scriptOf(modules: Modules, change: Partial<Graph> = {}): string {
  const graph: Graph = {
    entry: "entry",
    base: 1,
    modules: Object.fromEntries(
      Object.entries(modules).map(([key, { code, ...module }]) => [
        key,
        { hash: code ?? "", imports: {}, app: true, ...module },
      ]),
    ),
    ...change,
  };
  const definitions = Object.entries(modules).flatMap(([key, { code }]) =>
    code === undefined
      ? []
      : [
          `__dektoHot.define(${JSON.stringify(key)}, function (exports, module, require) { ${code} });`,
        ],
  );
  return `__dektoHot.begin(${JSON.stringify(graph)});${definitions.join("")}__dektoHot.run();`;
}

const PLAIN: Modules = {
  entry: {
    imports: { "./part": "part" },
    code: 'log("entry " + require("./part").value);',
  },
  part: { code: "exports.value = 1;" },
};

describe("a script that is broken", () => {
  test.each<[string, string, string]>([
    [
      "leaves out a module that changed",
      scriptOf({ ...PLAIN, part: { hash: "other" } }),
      "Fast Refresh: the script does not define part",
    ],
    [
      "imports a module its build does not have",
      scriptOf({
        ...PLAIN,
        part: { imports: { gone: "gone" }, code: "log('part runs');" },
      }),
      "Fast Refresh: the script has no module gone, which part imports",
    ],
    [
      "is for another full script",
      scriptOf({ ...PLAIN, part: { code: "log('part runs');" } }, { base: 2 }),
      "Fast Refresh: a script for build 2 cannot refresh build 1",
    ],
    [
      "has no entry",
      scriptOf(
        { ...PLAIN, part: { code: "log('part runs');" } },
        {
          entry: "toString",
        },
      ),
      "Fast Refresh: the script has no entry toString",
    ],
    [
      "runs without a build",
      "__dektoHot.run();",
      "Fast Refresh: no script to run",
    ],
    [
      "defines a module without a build",
      "__dektoHot.define('part', () => log('part runs'));",
      "Fast Refresh: part is defined outside a script",
    ],
  ])(
    "because it %s runs nothing and leaves the app refreshable",
    async (_why, script, message) => {
      const { evaluate, takeLog } = await engine();
      expect(evaluate(scriptOf(PLAIN))).toBe('{"loaded":2}');
      expect(takeLog()).toEqual(["entry 1"]);
      expect(() => evaluate(script)).toThrow(message);
      expect(takeLog()).toEqual([]);
      expect(
        evaluate(scriptOf({ ...PLAIN, part: { code: "exports.value = 2;" } })),
      ).toBe('{"refreshed":["part","entry"],"changed":1}');
      expect(takeLog()).toEqual(["entry 2"]);
    },
  );

  test.each([
    [
      "requires what its build did not resolve",
      'require("constructor");',
      "Fast Refresh: part requires constructor, which its build did not resolve",
    ],
    [
      "runs a script of its own",
      "__dektoHot.begin({ entry: 'x', base: 1, modules: { x: { hash: '', imports: {} } } }); __dektoHot.define('x', () => log('x runs')); __dektoHot.run();",
      "Fast Refresh: a script is running already",
    ],
  ])(
    "because a module %s leaves the app with the modules it had",
    async (_why, code, message) => {
      const { evaluate, takeLog } = await engine();
      evaluate(scriptOf(PLAIN));
      expect(() => evaluate(scriptOf({ ...PLAIN, part: { code } }))).toThrow(
        message,
      );
      takeLog();
      // entry.2 requires part, which is the one of the full script.
      expect(
        evaluate(
          scriptOf({
            ...PLAIN,
            entry: {
              ...PLAIN.entry,
              code: 'log("new entry " + require("./part").value);',
            },
          }),
        ),
      ).toBe('{"refreshed":["entry"],"changed":1}');
      expect(takeLog()).toEqual(["new entry 1"]);
    },
  );

  test("because the engine cut it off before its run counts for nothing", async () => {
    const { evaluate, takeLog } = await engine();
    evaluate(scriptOf(PLAIN));
    const changed = { ...PLAIN, part: { code: "exports.value = 2;" } };
    evaluate(scriptOf(changed).replace("__dektoHot.run();", ""));
    expect(evaluate(scriptOf(PLAIN))).toBe('{"refreshed":[],"changed":0}');
    expect(takeLog()).toEqual(["entry 1"]);
  });

  test("because the app threw while it started leaves nothing to refresh", async () => {
    const { evaluate } = await engine();
    expect(() =>
      evaluate(
        scriptOf({
          ...PLAIN,
          entry: { code: "Promise.resolve().then(() => 0); throw Error('no')" },
        }),
      ),
    ).toThrow("no");
    expect(evaluate(scriptOf(PLAIN))).toBe('{"loaded":2}');
  });
});

test("a CommonJS file has its exports as `this`, as in a bundle", async () => {
  const { evaluate, takeLog } = await engine();
  evaluate(scriptOf({ ...PLAIN, part: { code: "this.value = 3;" } }));
  expect(takeLog()).toEqual(["entry 3"]);
});

test("a module nothing uses any more does not run again, and runs when something does", async () => {
  const { evaluate, takeLog } = await engine();
  const entry = (code: string) => ({
    imports: { "./part": "part" },
    code: `${code}; globalThis.later = () => require("./part");`,
  });
  evaluate(
    scriptOf({ entry: entry('require("./part")'), part: { code: "log(1);" } }),
  );
  evaluate(scriptOf({ entry: entry("0"), part: { code: "log(2);" } }));
  expect(takeLog()).toEqual([1]);
  evaluate("later(); later();");
  expect(takeLog()).toEqual([2]);
});

test.each([
  ["that cannot be read yet is no component", "exports.__esModule = true;"],
  ["that a CommonJS file makes when asked is not asked for", ""],
])("an export %s, and stops nothing", async (_what, first) => {
  const { evaluate, takeLog } = await engine();
  const part = (code: string) => ({
    code: `${first} Object.defineProperty(exports, "Part", { enumerable: true, get() { ${first === "" ? "log('asked');" : ""} throw Error("${code}"); } });`,
  });
  const entry = { imports: { "./part": "part" }, code: 'require("./part");' };
  expect(evaluate(scriptOf({ entry, part: part("1") }))).toBe('{"loaded":2}');
  expect(evaluate(scriptOf({ entry, part: part("2") }))).toBe(
    '{"refreshed":["part","entry"],"changed":1}',
  );
  expect(takeLog()).toEqual([]);
});

describe("the runtime", () => {
  test("is in the built CLI with React's licence, and main.js needs no react-refresh", async () => {
    const directory = temporaryDirectory();
    await buildCli(directory);
    const built = join(directory, "refresh-runtime");
    expect(readdirSync(built)).toEqual(["LICENSE-react-refresh", "runtime.js"]);
    const script = readFileSync(join(built, "runtime.js"), "utf8");
    expect(script).toBe(await refreshRuntime());
    expect(script).toContain("@license React");
    expect(script).not.toMatch(/\brequire\(["']|\bprocess\b/);
    expect(
      readFileSync(join(built, "LICENSE-react-refresh"), "utf8"),
    ).toContain("Copyright (c) Meta Platforms, Inc. and affiliates.");
    expect(readFileSync(join(directory, "main.js"), "utf8")).not.toMatch(
      /(?:from|import|require)\W{1,2}react-refresh/,
    );
  });

  test("holds the react-refresh these tests are about, which a user does not install", () => {
    const manifest = (path: string) => JSON.parse(readFileSync(path, "utf8"));
    const here = createRequire(import.meta.url);
    expect(manifest(here.resolve("react-refresh/package.json")).version).toBe(
      "0.19.0",
    );
    const { dependencies, devDependencies } = manifest(
      here.resolve("../package.json"),
    );
    expect(devDependencies["react-refresh"]).toBe("0.19.0");
    expect(dependencies).not.toHaveProperty("react-refresh");
  });

  test("keeps the registry an engine has, and makes nothing after it strict", async () => {
    const { evaluate } = await engine();
    evaluate(scriptOf(PLAIN));
    const runtime = await refreshRuntime();
    expect(evaluate(`${runtime}\n${scriptOf(PLAIN)}`)).toBe(
      '{"refreshed":[],"changed":0}',
    );
    expect(
      evaluate(`${runtime}\n(function () { return this === undefined; })()`),
    ).toBe(false);
  });
});
