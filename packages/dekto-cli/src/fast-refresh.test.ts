import { readdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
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
import { loudRunner, missing } from "./real-runner.test-helper.js";

// What a save does to an app that runs: the built CLI, its watcher and its clock. Every wait is
// for printed text or an event, and no test asserts a time.

const ENTRY = "src/index.tsx";
const APP = "src/app.tsx";
const CACHE = "node_modules/.cache/dekto/dev";

const RELOADED = `Reloaded ${ENTRY}`;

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

/** How often the output has `text`. */
const count = (run: DevRun, text: string) => run.output.split(text).length - 1;

describe.skipIf(missing)("with the real runner", () => {
  const RENDERS_APP = `
import { render } from "@dekto/core";
import { App } from "./app";
render(<App />);
`;

  /**
   * A component that logs what its code says and the first thing that its state was, with
   * `inside` in its body and `outside` before it.
   */
  const app = (label: string, inside = "", outside = "") => `
import { Text } from "@dekto/core";
import { useState } from "react";
const LABEL = "${label}";
${outside}
export function App() {
  const [kept] = useState(LABEL);
  ${inside}
  console.log(\`\${LABEL} \${kept}\`);
  return <Text>{LABEL}</Text>;
}
`;

  /** The app \`first\`, loaded and rendered. The runner's lines are in the output too. */
  async function startApp(
    files: Readonly<Record<string, string>> = {},
    options: Partial<DevRunOptions> = {},
  ): Promise<DevRun> {
    const run = await start({
      files: { [ENTRY]: RENDERS_APP, [APP]: app("first"), ...files },
      dekto: true,
      runner: loudRunner(),
      ...options,
    });
    await run.printed("[log] first first\n");
    await run.printed(`Loaded ${ENTRY}.\n`);
    return run;
  }

  const sessions = (run: DevRun) => count(run, '{"type":"started"');

  test("a save runs the new code with the state the app has", async () => {
    const run = await startApp();
    run.write(APP, app("second"));
    await run.printed("[log] second first\n");
    await run.printed(`Refreshed ${APP}.\n`);
    expect(sessions(run)).toBe(1);
    expect(run.output).not.toContain("Reloaded");
  });

  test("the files of the run are the scripts that live code is in", async () => {
    const other = (label: string) => `export const other = "${label}";\n`;
    const run = await startApp({
      [ENTRY]: `import { other } from "./other";\nconsole.log(other);\n${RENDERS_APP}`,
      "src/other.ts": other("other"),
    });
    const written = () =>
      readdirSync(join(run.app, CACHE, `run-${run.pid}`)).sort();
    expect(written()).toEqual(["app.1.js"]);
    run.write(APP, app("second"));
    await run.printed(`Refreshed ${APP}.\n`);
    run.write("src/other.ts", other("edited"));
    await run.printed("Refreshed src/other.ts and 1 module that uses it.\n");
    // The newest full script is there for `r`.
    const both = ["app.1.js", "app.3.js", "patch.2.js", "patch.3.js"];
    expect(written()).toEqual([...both, "settle.js"]);
    run.write(APP, app("third"));
    await run.printed(`Refreshed ${APP}.\n`, 2);
    expect(written()).toEqual([
      "app.1.js",
      "app.4.js",
      "patch.3.js",
      "patch.4.js",
      "settle.js",
    ]);
    expect(sessions(run)).toBe(1);
  });

  test("the scroll offset and the focus of other components survive", async () => {
    const label = (text: string) => `
import { Text } from "@dekto/core";
import { useEffect } from "react";
export function Label() {
  useEffect(() => {
    console.log("${text}");
    globalThis.saved?.();
  });
  return <Text>${text}</Text>;
}
`;
    const run = await start({
      files: {
        [ENTRY]: `
import { render, View } from "@dekto/core";
import { Label } from "./label";
import { Native } from "./native";
render(<View><Label /><Native /></View>);
`,
        "src/label.tsx": label("one"),
        "src/native.tsx": `
import { ScrollView, TextInput, View } from "@dekto/core";
import { useEffect, useRef } from "react";
export function Native() {
  const scrolled = useRef(null);
  const field = useRef(null);
  useEffect(() => {
    globalThis.saved = () => {
      console.log("focused: " + field.current.isFocused());
      scrolled.current.scrollTo({ y: 0 });
    };
  }, []);
  return (
    <View style={{ height: 300 }}>
      <ScrollView
        ref={scrolled}
        style={{ height: 200 }}
        onAtEndChange={(atEnd) => {
          console.log("at its end: " + atEnd);
          if (!atEnd) scrolled.current.scrollToEnd();
        }}
      >
        <View style={{ height: 2000 }} />
      </ScrollView>
      <TextInput
        ref={field}
        autoFocus
        onFocus={() => console.log("focus")}
        onBlur={() => console.log("blur")}
      />
    </View>
  );
}
`,
      },
      dekto: true,
      runner: loudRunner(),
    });
    await run.printed("[log] focus\n");
    await run.printed("[log] at its end: true\n");
    run.write("src/label.tsx", label("two"));
    await run.printed("Refreshed src/label.tsx.\n");
    // It only leaves its end now if it was there.
    await run.printed("[log] at its end: false\n", 2);
    const said = [...run.output.matchAll(/^\[log\] (.*)$/gm)].map(
      ([, text]) => text,
    );
    const fromSave = said.slice(said.indexOf("two"));
    expect(fromSave.slice(0, 3)).toEqual([
      "two",
      "focused: true",
      "at its end: false",
    ]);
    expect(said).not.toContain("blur");
    expect(count(run, "[log] focus\n")).toBe(1);
    expect(sessions(run)).toBe(1);
  });

  test("every window keeps its state", async () => {
    const windows = (label: string) => `
import { Text, Window } from "@dekto/core";
import { useState } from "react";
const LABEL = "${label}";
function Pane({ name }) {
  const [kept] = useState(LABEL);
  console.log(name + ": " + LABEL + " " + kept);
  return <Text>{LABEL}</Text>;
}
export const App = () => (
  <>
    <Pane name="main" />
    <Window title="Notes" width={300} height={200}><Pane name="notes" /></Window>
  </>
);
`;
    const run = await start({
      files: { [ENTRY]: RENDERS_APP, [APP]: windows("first") },
      dekto: true,
      runner: loudRunner(),
    });
    await run.printed("[log] notes: first first\n");
    await run.printed(`Loaded ${ENTRY}.\n`);
    run.write(APP, windows("second"));
    await run.printed("[log] main: second first\n");
    await run.printed("[log] notes: second first\n");
    await run.printed(`Refreshed ${APP}.\n`);
    expect(sessions(run)).toBe(1);
  });

  test("a save that does not build leaves the app as it is, for the fix to refresh", async () => {
    const run = await startApp();
    run.write(APP, app("second", "const broken = ;"));
    await run.printed(
      "The build failed. The app keeps running; waiting for a fix.\n",
    );
    expect(run.output).toContain(`${APP}:8:18`);
    run.write(APP, app("first"));
    await run.printed("Nothing to refresh: the app runs this code.\n");
    run.write(APP, app("third"));
    await run.printed("[log] third first\n");
    await run.printed(`Refreshed ${APP}.\n`);
    expect(sessions(run)).toBe(1);
  });

  test("an error in a render after a refresh is shown where it is, and the fix is a working app", async () => {
    const run = await startApp();
    const broken = app("second", 'throw new TypeError("broken");', "\n");
    run.write(APP, broken);
    await run.printed(`Uncaught exception: TypeError: broken

  ${APP}:9:13
     8 |   const [kept] = useState(LABEL);
  >  9 |   throw new TypeError("broken");
       |             ^
`);
    await run.printed(`    at App (${APP}:9:13)`);
    // Session 2 is the error screen.
    await run.printed('{"type":"applied","session":2}');
    expect(run.output).not.toContain("Refreshed");
    run.write(APP, app("third"));
    await run.printed(`${RELOADED}: it was not running.\n`);
    await run.printed("[log] third third\n");
    run.write(APP, app("fourth"));
    await run.printed("[log] fourth third\n");
    await run.printed(`Refreshed ${APP}.\n`);
    expect(sessions(run)).toBe(3);
  });

  test("an error that the new code puts off until after the refresh is shown too", async () => {
    // The last answer clears this global, and the timer is over after that.
    const late = `
let settling;
Object.defineProperty(globalThis, "__dektoSettling", {
  get: () => settling,
  set(value) {
    settling = value;
    if (value === undefined) setTimeout(() => { throw new Error("late"); }, 1);
  },
});
`;
    const run = await startApp();
    run.write(APP, app("second", "", late));
    await run.printed(`Refreshed ${APP}.\n`);
    await run.printed("Uncaught exception: Error: late\n");
    await run.printed('{"type":"applied","session":2}');
    // The runner's own lines, which come through one pipe.
    const { output } = run;
    const thrown = output.indexOf('{"type":"exception","session":1');
    expect(output.indexOf('"result":"settled"')).toBeLessThan(thrown);
  });

  test("r loads the newest build, and the next save refreshes that", async () => {
    const run = await startApp({}, { interactive: true });
    run.write(APP, app("second"));
    await run.printed(`Refreshed ${APP}.\n`);
    run.type("r");
    await run.printed("[log] second second\n");
    await run.printed(`${RELOADED}.\n`);
    run.write(APP, app("third"));
    await run.printed("[log] third second\n");
    await run.printed(`Refreshed ${APP}.\n`, 2);
    expect(sessions(run)).toBe(2);
  });

  test("a change of package.json, of an asset or of what tsconfig.json extends loads the app", async () => {
    const run = await startApp({
      "assets/logo.png": "one",
      "tsconfig.json": '{ "extends": "./tsconfig.base.json" }',
      "tsconfig.base.json": "{}",
    });
    run.write("package.json", '{ "name": "edited" }');
    await run.printed(`${RELOADED}: package.json changed.\n`);
    run.write("assets/logo.png", "two");
    await run.printed(`${RELOADED}: assets/logo.png changed.\n`);
    // Nothing watches it, so it counts with the next save.
    run.write("tsconfig.base.json", '{ "compilerOptions": {} }');
    run.write(APP, app("second"));
    await run.printed(`${RELOADED}: tsconfig.base.json changed.\n`);
    await run.printed("[log] second second\n");
    expect(sessions(run)).toBe(4);
  });
});

describe("with a runner the test answers for", () => {
  test.each([
    [
      "a failure whose reason never comes",
      {
        type: "refresh_failed",
        reason: "failed",
        message: "the session has failed",
      },
      "it had failed",
    ],
    [
      "an answer after which nothing comes",
      {
        type: "refreshed",
        result: JSON.stringify({ refreshed: [ENTRY], changed: 1 }),
      },
      "it did not answer within 2 seconds",
    ],
  ] as const)(
    "%s ends in a load once the time is over",
    async (_, answer, reason) => {
      const run = await start({ files: { [ENTRY]: 'console.log("one");' } });
      await run.loadWith('"one"');
      await run.printed(`Loaded ${ENTRY}.\n`);
      run.write(ENTRY, 'console.log("two");');
      const refresh = await run.event("refresh");
      expect(refresh.source).toContain('"two"');
      run.order({ order: "answer_refresh", answer });
      expect((await run.loadWith('"two"')).session).toBe(2);
      await run.printed(`${RELOADED}: ${reason}.\n`);
      expect(run.output).not.toContain("Refreshed");
    },
  );

  test("an app that cannot refresh runs as its bundle, and that is said once", async () => {
    const source = (label: string) =>
      `import text from "data:text/javascript,export default 1"; console.log("${label}", text);`;
    const run = await start({ files: { [ENTRY]: source("one") } });
    expect((await run.loadWith('"one"')).source).not.toContain("__dektoHot");
    run.write(ENTRY, source("two"));
    await run.loadWith('"two"');
    await run.printed(`${RELOADED}.\n`);
    run.write(ENTRY, source("three"));
    await run.loadWith('"three"');
    await run.printed(`${RELOADED}.\n`, 2);
    expect(run.output.match(/^Fast Refresh .*$/gm)).toEqual([
      "Fast Refresh is off, so every save reloads the app: <data:text/javascript,export default 1> cannot be compiled by itself, because it is no file.",
    ]);
  });

  test.each([
    [
      "oxc-transform",
      { without: ["oxc-transform"] },
      () => {},
      /^Fast Refresh is off, so every save reloads the app: oxc-transform cannot be loaded \(Cannot find package 'oxc-transform' .*\); install dekto-cli with its optional dependencies\.$/,
    ],
    [
      "the registry's script",
      {},
      ({ bin }: InstalledCli) =>
        rmSync(join(dirname(bin), "../dist/refresh-runtime/runtime.js")),
      /^Fast Refresh is off, so every save reloads the app: \/.*\/dist\/refresh-runtime\/runtime\.js cannot be read \(ENOENT.*\); install dekto-cli again\.$/,
    ],
  ])(
    "an installation without %s loads the app at every save, and that is said once",
    async (_, options, remove, said) => {
      const bare = await installCli(options);
      onTestFinished(() => bare.remove());
      remove(bare);
      const run = await DevRun.start(bare, {
        files: { [ENTRY]: 'console.log("one");' },
      });
      onTestFinished(() => run.dispose());
      expect((await run.loadWith('"one"')).source).not.toContain("__dektoHot");
      run.write(ENTRY, 'console.log("two");');
      expect((await run.loadWith('"two"')).session).toBe(2);
      await run.printed(`${RELOADED}.\n`);
      expect(run.output.match(/^Fast Refresh .*$/gm)).toEqual([
        expect.stringMatching(said),
      ]);
    },
  );
});
