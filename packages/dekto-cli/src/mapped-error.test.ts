import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { build, type Message } from "esbuild";
import { describe, expect, test } from "vitest";
import { AppSources } from "./app-sources.js";
import { BundleMap } from "./bundle-map.js";
import { bundleOptions } from "./bundler.js";
import {
  bundlePath,
  consoleTexts,
  failure,
  scripts,
  sources,
} from "./engine-stacks.test-helper.js";
import {
  COMPONENT_STACK_HEADING,
  describeFrame,
  type FailureLine,
  type MappedFrame,
  mapBuildMessage,
  mapFailure,
  mapText,
  visibleFrames,
} from "./mapped-error.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

const context = { scripts, sources };

const shown = (frames: readonly MappedFrame[]) => frames.map(describeFrame);

const exception = (stack: string, message = "no"): FailureLine => ({
  type: "exception",
  session: 1,
  message,
  stack,
  rejection: false,
  truncated: false,
});

describe("exceptions", () => {
  test("have frames, an excerpt of the first place in the app, and no component stack", () => {
    const error = mapFailure(failure("native"), context);
    expect(error).toMatchObject({
      kind: "exception",
      title: "Uncaught exception",
      message: "native",
      componentStack: [],
      truncated: false,
    });
    expect(
      error.frames.map((frame) => [describeFrame(frame), frame.framework]),
    ).toEqual([
      ["at fail (src/odd (name)/fail.ts:2:19)", false],
      ["at src/index.ts:13:31", false],
      // A native function belongs to whoever called it.
      ["at map (native)", false],
      ["at native (src/index.ts:13:21)", false],
      ["at apply (native)", true],
      ["at eval_script:91:40", true],
    ]);
    expect(error.excerpt).toEqual({
      location: { file: "src/odd (name)/fail.ts", line: 2, column: 19 },
      firstLine: 1,
      lines: [
        "export function fail(message: string): never {",
        "  throw new Error(message);",
        "}",
      ],
      caret: 18,
    });
  });

  test("rejections are told apart and need no host frames", () => {
    const error = mapFailure(failure("async"), context);
    expect(error).toMatchObject({
      kind: "rejection",
      title: "Unhandled rejection",
    });
    expect(shown(error.frames)).toEqual([
      "at fail (src/odd (name)/fail.ts:2:19)",
      "at async (src/index.ts:19:5)",
    ]);
  });

  test("a frame of the bundle with no mapping is folded, with what it calls natively", () => {
    const error = mapFailure(failure("no mapping"), context);
    expect(shown(visibleFrames(error.frames).shown)).toEqual([
      "at src/module.cjs (src/module.cjs:1:11)",
      "at no mapping (src/index.ts:34:23)",
    ]);
    expect(shown(error.frames)).toContain(
      "at __require (node_modules/.cache/dekto/dev/run-7/app.1.js:6:88)",
    );
    const helper = `    at <eval> (${bundlePath}:6:88)`;
    const stack = `    at f (${bundlePath}:22:21)\n    at call (native)\n${helper}`;
    expect(visibleFrames(mapFailure(exception(stack), context).frames)) //
      .toMatchObject({ shown: [{ name: "f" }], hidden: 2 });
    expect(mapText(stack, context)).toEqual([
      { text: "    at f (src/odd (name)/fail.ts:2:19)", dimmed: false },
      { text: "    … 2 framework frames", dimmed: true },
    ]);
    // There is nothing else to show.
    const alone = mapFailure(exception(helper), context);
    expect(shown(visibleFrames(alone.frames).shown)).toEqual([
      "at <eval> (node_modules/.cache/dekto/dev/run-7/app.1.js:6:88)",
    ]);
    expect(alone.excerpt).toBeNull();
  });

  test("an unmapped frame of another file stays", () => {
    const stack = [
      `    at f (${bundlePath}:22:21)`,
      "    at <eval> (/other/app.1.js:1:1)",
      "    at <input>:1:5",
    ].join("\n");
    const { frames } = mapFailure(exception(stack), context);
    expect(visibleFrames(frames).hidden).toBe(0);
  });

  test("evaluated code keeps the engine's name, and the excerpt is of its caller", () => {
    const error = mapFailure(failure("expecting ';'"), context);
    expect(shown(visibleFrames(error.frames).shown)).toEqual([
      "at <input>:1:5",
      "at eval (native)",
      "at syntax error (src/index.ts:16:25)",
    ]);
    expect(error.excerpt?.location.line).toBe(16);
  });

  test("without a stack there are no frames and no excerpt", () => {
    expect(mapFailure(failure("a string"), context)).toMatchObject({
      frames: [],
      excerpt: null,
    });
  });

  test("without a map every frame keeps its place in the bundle", () => {
    const error = mapFailure(failure("async"), { scripts: new Map(), sources });
    expect(shown(error.frames)).toEqual([
      "at fail (node_modules/.cache/dekto/dev/run-7/app.1.js:22:21)",
      "at async (node_modules/.cache/dekto/dev/run-7/app.1.js:37:7)",
    ]);
    expect(error.excerpt).toBeNull();
  });

  test("frames of another bundle are not mapped through this one", () => {
    const error = mapFailure(
      exception(`    at f (${bundlePath.replace("app.1", "app.2")}:22:21)\n`),
      context,
    );
    expect(shown(error.frames)).toEqual([
      "at f (node_modules/.cache/dekto/dev/run-7/app.2.js:22:21)",
    ]);
    expect(error.excerpt).toBeNull();
  });

  test("a line that is no frame is kept as it is", () => {
    const stack = `Error: no\n    at f (${bundlePath}:22:21)\n\n    at g (${bundlePath}:2`;
    expect(shown(mapFailure(exception(stack), context).frames)).toEqual([
      "Error: no",
      "at f (src/odd (name)/fail.ts:2:19)",
      `at g (${bundlePath}:2`,
    ]);
  });

  test("a stack inside the message is mapped too", () => {
    const { message } = mapFailure(
      exception("", `wrapped: x\n    at f (${bundlePath}:22:21)`),
      context,
    );
    expect(message).toBe("wrapped: x\n    at f (src/odd (name)/fail.ts:2:19)");
  });

  test("the heading of a component stack is the renderer's", () => {
    const renderer = new URL("../../dekto/src/renderer.ts", import.meta.url);
    expect(readFileSync(renderer, "utf8")).toContain(
      `\\n${COMPONENT_STACK_HEADING}\${componentStack`,
    );
  });

  test("the component stack follows the last heading", () => {
    const stack = [
      `    at f (${bundlePath}:22:21)`,
      COMPONENT_STACK_HEADING,
      `    at Row (${bundlePath}:29:7)`,
      "    at View (<anonymous>)",
      `    at <anonymous> (${bundlePath}:31:18)`,
    ].join("\n");
    const error = mapFailure(exception(stack), context);
    expect(shown(error.frames)).toEqual(["at f (src/odd (name)/fail.ts:2:19)"]);
    expect(shown(error.componentStack)).toEqual([
      "at Row (src/index.ts:10:5)",
      "at View",
      "at src/index.ts:12:16",
    ]);
    const twice = mapFailure(
      exception(`${COMPONENT_STACK_HEADING}\n${stack}`),
      context,
    );
    expect(shown(twice.frames)).toEqual([
      COMPONENT_STACK_HEADING,
      "at f (src/odd (name)/fail.ts:2:19)",
    ]);
    expect(twice.componentStack).toEqual(error.componentStack);
  });
});

describe("a React bundle", async () => {
  const app = new URL(
    "../../../examples/counter/",
    import.meta.url,
  ).pathname.slice(0, -1);
  const path = join(app, "node_modules/.cache/dekto/dev/run-1/app.1.js");
  const { entryPoints: _, ...options } = bundleOptions({
    entry: "",
    outfile: path,
    production: false,
    write: false,
  });
  const source = `import { render, Text } from "@dekto/core";
function Row() {
  throw new Error("row");
}
render(<Row />);
`;
  const built = await build({
    ...options,
    absWorkingDir: app,
    stdin: {
      contents: source,
      resolveDir: app,
      sourcefile: "src/app.tsx",
      loader: "tsx",
    },
  });
  const text = (extension: string) =>
    built.outputFiles?.find((file) => file.path.endsWith(extension))?.text ??
    "";
  const script = text(".js");
  const react = {
    scripts: new Map([
      [path, new BundleMap(path, Buffer.from(script), text(".map"))],
    ]),
    sources: new AppSources(app),
  };
  /** A frame in the engine's format for the first `code` in the bundle. */
  const frame = (name: string, code: string) => {
    const index = script.indexOf(code);
    if (index === -1) throw new Error(`the bundle has no ${code}`);
    const before = script.slice(0, index);
    const line = before.split("\n").length;
    const column = before.length - before.lastIndexOf("\n");
    return `    at ${name} (${path}:${line}:${column})`;
  };
  const row = frame("Row", 'Error("row")');
  const component = frame("Row", "function Row()");
  const reconciler = [
    frame("renderWithHooks", "function renderWithHooks("),
    "    at map (native)",
    frame("beginWork", "function beginWork("),
  ];
  const dekto = frame("validate", "Image source must have exactly one key");

  test("leaves out React, its reconciler and Dekto, and what they call natively", () => {
    const { frames } = mapFailure(
      exception([row, dekto, ...reconciler].join("\n")),
      react,
    );
    expect(visibleFrames(frames)).toMatchObject({
      shown: [
        { name: "Row", location: { file: "src/app.tsx", line: 3, column: 13 } },
      ],
      hidden: 4,
    });
  });

  test("shows framework frames if there are no others, with the excerpt of the component", () => {
    const { frames, excerpt } = mapFailure(
      exception(
        [dekto, ...reconciler, COMPONENT_STACK_HEADING, component].join("\n"),
      ),
      react,
    );
    expect(visibleFrames(frames)).toMatchObject({ shown: frames, hidden: 0 });
    expect(shown(frames)[0]).toMatch(
      /^at validate \(\.\.\/\.\.\/packages\/dekto\/src\/[\w-]+\.ts:\d+:\d+\)$/,
    );
    expect(excerpt?.location).toEqual({
      file: "src/app.tsx",
      line: 2,
      column: 1,
    });
  });

  test("has an excerpt of the framework if there is nothing else", () => {
    const { excerpt } = mapFailure(exception(dekto), react);
    expect(excerpt?.location.file).toMatch(
      /^\.\.\/\.\.\/packages\/dekto\/src\//,
    );
    expect(excerpt?.lines.join("\n")).toContain(
      "Image source must have exactly one key",
    );
  });

  test("maps React's console line in place", () => {
    const line = [
      "Dekto React error Error: row",
      row,
      ...reconciler,
      " {componentStack: ",
      component,
      "    at App (<anonymous>)}",
    ].join("\n");
    expect(mapText(line, react)).toEqual([
      { text: "Dekto React error Error: row", dimmed: false },
      { text: "    at Row (src/app.tsx:3:13)", dimmed: false },
      { text: "    … 3 framework frames", dimmed: true },
      { text: " {componentStack: ", dimmed: false },
      { text: "    at Row (src/app.tsx:2:1)", dimmed: false },
      { text: "    at App", dimmed: false },
      { text: "}", dimmed: false },
    ]);
  });
});

describe("a full script and a patch", () => {
  const app = "/apps/none";
  const run = join(app, "node_modules/.cache/dekto/dev/run-1");
  /** A script as the linker writes it: the first line of each module is that of its file. */
  function linked(name: string, modules: Readonly<Record<string, string>>) {
    const path = join(run, name);
    const script = `registry\n${Object.keys(modules)
      .map(() => "define {\ncode\nhelper\n}\n")
      .join("")}run\n`;
    const sections = Object.entries(modules).map(([file, text], index) => ({
      offset: { line: 2 + index * 4, column: 0 },
      map: {
        version: 3,
        sources: [join(app, file)],
        sourcesContent: [text],
        names: [],
        mappings: "AAAA",
      },
    }));
    return new BundleMap(path, Buffer.from(script), { version: 3, sections });
  }
  const full = linked("app.1.js", {
    "src/a.ts": "a as loaded",
    "src/b.ts": "b as loaded",
  });
  const patch = linked("patch.2.js", { "src/a.ts": "a as edited" });
  const live = {
    scripts: new Map([full, patch].map((script) => [script.path, script])),
    sources: new AppSources(app),
  };
  const at = (name: string, { path }: BundleMap, line: number) =>
    `    at ${name} (${path}:${line}:1)`;

  test("a frame and the excerpt are of the script the frame is in", () => {
    const error = (...stack: string[]) => {
      const { frames, excerpt } = mapFailure(exception(stack.join("\n")), live);
      return { frames: shown(frames), lines: excerpt?.lines };
    };
    const [old, edited, b] = [
      at("a", full, 3),
      at("a", patch, 3),
      at("b", full, 7),
    ];
    expect(error(edited, b, old)).toEqual({
      frames: [
        "at a (src/a.ts:1:1)",
        "at b (src/b.ts:1:1)",
        "at a (src/a.ts:1:1)",
      ],
      lines: ["a as edited"],
    });
    expect(error(old, edited).lines).toEqual(["a as loaded"]);
    expect(mapText(`Error: no\n${edited}\n${b}`, live)).toEqual([
      { text: "Error: no", dimmed: false },
      { text: "    at a (src/a.ts:1:1)", dimmed: false },
      { text: "    at b (src/b.ts:1:1)", dimmed: false },
    ]);
  });

  test("a frame of Fast Refresh is folded, and has its name if there is nothing else", () => {
    const runtime = [
      at("t", full, 1),
      "    at map (native)",
      at("<eval>", patch, 6),
    ];
    const around = mapFailure(
      exception([at("a", patch, 3), ...runtime].join("\n")),
      live,
    );
    expect(visibleFrames(around.frames)).toMatchObject({
      shown: [{ name: "a" }],
      hidden: 3,
    });
    const alone = mapFailure(exception(runtime.join("\n")), live);
    expect(shown(visibleFrames(alone.frames).shown)).toEqual([
      "at Fast Refresh",
      "at map (native)",
      "at Fast Refresh",
    ]);
    expect(alone.excerpt).toBeNull();
  });

  test("a helper of esbuild's in a module is folded, with its place in the script", () => {
    const helper = mapFailure(exception(at("__using", patch, 4)), live);
    expect(helper.frames).toEqual([
      {
        name: "__using",
        location: { file: relative(app, patch.path), line: 4, column: 1 },
        note: null,
        framework: true,
      },
    ]);
  });

  test("a script that is not known any more is named as the engine names it", () => {
    const gone = linked("patch.1.js", {});
    const { frames } = mapFailure(
      exception(`${at("late", gone, 3)}\n${at("a", patch, 3)}`),
      live,
    );
    expect(shown(visibleFrames(frames).shown)).toEqual([
      "at late (node_modules/.cache/dekto/dev/run-1/patch.1.js:3:1)",
      "at a (src/a.ts:1:1)",
    ]);
  });
});

describe("excerpts", () => {
  const mapWith = (path: string, contents: string | null) =>
    new BundleMap(
      path,
      Buffer.from("x"),
      JSON.stringify({
        version: 3,
        sources: ["a.ts"],
        sourcesContent: [contents],
        mappings: "AAAA",
        names: [],
      }),
    );

  test("show the source as built, else as on disk, else nothing", () => {
    const app = temporaryDirectory();
    const path = join(app, "app.1.js");
    const line = exception(`    at f (${path}:1:1)`);
    const excerpt = (contents: string | null) =>
      mapFailure(line, {
        scripts: new Map([[path, mapWith(path, contents)]]),
        sources: new AppSources(app),
      }).excerpt?.lines;
    expect(excerpt(null)).toBeUndefined();
    writeFileSync(join(app, "a.ts"), "on disk\n");
    expect(excerpt(null)).toEqual(["on disk"]);
    expect(excerpt("as built\n")).toEqual(["as built"]);
    expect(excerpt("")).toEqual([""]);
  });
});

describe("stops", () => {
  test.each([
    ["decode", "the app sent an update Dekto cannot read"],
    ["version", "the bundle and the runner do not match"],
    ["apply", "the runner rejected an update"],
    ["engine", "the engine failed"],
    ["out_of_memory", "the JavaScript heap is full"],
  ] as const)("%s says what stopped and gives the detail", (reason, title) => {
    expect(
      mapFailure(
        {
          type: "stopped",
          session: 1,
          reason,
          detail: `ops[2].style.width: expected a number\n    at f (${bundlePath}:22:21)`,
          truncated: true,
        },
        context,
      ),
    ).toEqual({
      kind: "stopped",
      title: `JavaScript stopped: ${title}`,
      message:
        "ops[2].style.width: expected a number\n    at f (src/odd (name)/fail.ts:2:19)",
      frames: [],
      excerpt: null,
      componentStack: [],
      truncated: true,
    });
  });
});

describe("console text", () => {
  const mapped = (text: string) => mapText(text, context);

  test("has its stacks mapped in place", () => {
    expect(consoleTexts.map(mapped)).toEqual([
      [
        { text: "failed: Error: console error", dimmed: false },
        { text: "    at console error (src/index.ts:42:55)", dimmed: false },
        { text: "    … 2 framework frames", dimmed: true },
        { text: "", dimmed: false },
      ],
      [
        { text: "{error: Error: console object", dimmed: false },
        { text: "    at console object (src/index.ts:43:53)", dimmed: false },
        { text: "    … 2 framework frames", dimmed: true },
        { text: "}", dimmed: false },
      ],
    ]);
  });

  test("keeps what is no stack of the bundle", () => {
    for (const text of [
      "",
      "plain\n\ntext\n",
      "    at noon (native)",
      "meet\n    at f (/other.js:1:2)\n    at <input>:1:2",
      `see ${bundlePath}:22:21`,
      "    at work (and more)}",
    ])
      expect(mapped(text)).toEqual(
        text.split("\n").map((line) => ({ text: line, dimmed: false })),
      );
    const stack = `    at f (${bundlePath}:22:21)`;
    expect(mapText(stack, { scripts: new Map(), sources })).toEqual([
      { text: stack, dimmed: false },
    ]);
  });

  test("a frame keeps what follows it", () => {
    const frame = `    at f (${bundlePath}:22:21)`;
    expect(mapped(`${frame}, errorBoundary: {a: (1)}}`)).toEqual([
      { text: "    at f (src/odd (name)/fail.ts:2:19)", dimmed: false },
      { text: ", errorBoundary: {a: (1)}}", dimmed: false },
    ]);
  });
});

describe("build messages", () => {
  const message = (more: Partial<Message>): Message => ({
    id: "",
    pluginName: "",
    text: "Unexpected",
    location: null,
    notes: [],
    detail: undefined,
    ...more,
  });
  const location = (more: Partial<NonNullable<Message["location"]>>) => ({
    file: "src/a.ts",
    namespace: "file",
    line: 2,
    column: 6,
    length: 1,
    lineText: "const 日 = ;",
    suggestion: "",
    ...more,
  });

  function appWith(text: string) {
    const app = temporaryDirectory();
    const path = join(app, "src/a.ts");
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, text);
    return new AppSources(app);
  }

  test("have esbuild's place as a 1-based UTF-16 column, and the lines around it", () => {
    const files = appWith("one\nconst 日 = ;\nthree\n");
    // Column 12 is after three bytes of 日.
    expect(
      mapBuildMessage(
        message({ location: location({ column: 12 }) }),
        "build",
        files,
      ),
    ).toEqual({
      kind: "build",
      title: "Build error",
      message: "Unexpected",
      frames: [
        {
          name: null,
          location: { file: "src/a.ts", line: 2, column: 11 },
          note: null,
          framework: false,
        },
      ],
      excerpt: {
        location: { file: "src/a.ts", line: 2, column: 11 },
        firstLine: 1,
        lines: ["one", "const 日 = ;", "three"],
        caret: 10,
      },
      componentStack: [],
      truncated: false,
    });
  });

  test("have esbuild's own line alone once the file is another", () => {
    for (const text of ["one\nchanged\n", "one\n"])
      expect(
        mapBuildMessage(
          message({ location: location({}) }),
          "build",
          appWith(text),
        ).excerpt,
      ).toEqual({
        location: { file: "src/a.ts", line: 2, column: 7 },
        firstLine: 2,
        lines: ["const 日 = ;"],
        caret: 6,
      });
  });

  test("say which plugin, suggestion and notes belong to them", () => {
    const {
      message: text,
      title,
      kind,
    } = mapBuildMessage(
      message({
        pluginName: "my-plugin",
        location: location({ suggestion: "{'}'}" }),
        notes: [
          { text: "a note", location: null },
          { text: "declared here", location: location({ line: 9 }) },
        ],
      }),
      "warning",
      appWith(""),
    );
    expect({ text, title, kind }).toEqual({
      text: "Unexpected [my-plugin]\nSuggested: {'}'}\na note\ndeclared here (src/a.ts:9:7)",
      title: "Build warning",
      kind: "warning",
    });
  });

  test("may have no place", () => {
    expect(mapBuildMessage(message({}), "build", appWith(""))).toMatchObject({
      message: "Unexpected",
      frames: [],
      excerpt: null,
    });
  });
});
