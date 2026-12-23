import { mkdirSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, describe, expect, onTestFinished, test } from "vitest";
import type { Batch, Op } from "../../dekto/src/protocol.js";
import {
  createRealm,
  type RealmOptions,
} from "../../dekto/src/realm.test-helper.js";
import type { ScreenData } from "./error-screen/data.js";
import { sourceWidth } from "./error-screen/excerpt-fit.js";
import { LAYOUT } from "./error-screen/layout.js";
import { ErrorScreen, screenFailure } from "./error-screen.js";
import { buildFailure, type MappedError } from "./mapped-error.js";
import { screenData } from "./screen-data.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// The real screen, bundled as `dekto dev` does it, on the real reconciler.

const COUNTER = fileURLToPath(
  new URL("../../../examples/counter", import.meta.url),
);
const appIn = (app: string) => ({ app, entry: join(app, "src/index.tsx") });
const APP = appIn(COUNTER);

const screen = new ErrorScreen(APP);

afterAll(() => screen.dispose());

async function scriptOf(data: ScreenData): Promise<string> {
  return Buffer.from(await screen.build(data)).toString();
}

/** One node of the tree the batches make. */
interface Drawn {
  readonly kind: string;
  /** The props and the style of the node, as they cross the wire. */
  readonly props: Record<string, unknown>;
  readonly style: Record<string, unknown>;
  readonly text: string;
  readonly children: Drawn[];
}

/** The window's tree after `batches`, which only mount. */
function treeOf(batches: readonly Batch[]): Drawn {
  const root: Drawn = {
    kind: "root",
    props: {},
    style: {},
    text: "",
    children: [],
  };
  const nodes = new Map<number, Drawn>([[0, root]]);
  const get = (id: number) => {
    const node = nodes.get(id);
    if (node === undefined) throw new Error(`no node ${id}`);
    return node;
  };
  for (const op of batches.flatMap(({ ops }: { ops: Op[] }) => ops)) {
    if (op.op === "append") get(op.parent).children.push(get(op.child));
    else if (op.op === "create") nodes.set(op.id, drawn(op.kind));
    else throw new Error(`unexpected ${op.op}`);
  }
  return root;
}

function drawn(created: object): Drawn {
  const [[kind, value] = ["", {}]] = Object.entries(created);
  const text = kind === "raw" ? String(value) : "";
  const props: Record<string, unknown> = kind === "raw" ? {} : { ...value };
  return {
    kind,
    props,
    style: { ...(props.style ?? {}) },
    text,
    children: [],
  };
}

/** Every node below `node`, in order. */
function below(node: Drawn): Drawn[] {
  return node.children.flatMap((child) => [child, ...below(child)]);
}

/** The node of `root` that holds `node`. */
function parentOf(root: Drawn, node: Drawn): Drawn {
  const parent = [root, ...below(root)].find(({ children }) =>
    children.includes(node),
  );
  if (parent === undefined) throw new Error("no parent");
  return parent;
}

/** The text a paragraph draws, with that of its spans. */
function content(node: Drawn): string {
  return node.text + node.children.map(content).join("");
}

/** The paragraphs in order, spans not by themselves. */
function paragraphs(node: Drawn): Drawn[] {
  return node.children.flatMap((child) =>
    child.kind === "text" ? [child] : paragraphs(child),
  );
}

/** What the screen draws for `errors`. */
async function shown(
  errors: readonly MappedError[],
  environment: RealmOptions["environment"] = {},
) {
  const realm = createRealm(await scriptOf(screenData(errors)), {
    environmentService: true,
    environment,
    settle: true,
  });
  expect(realm.errors).toEqual([]);
  expect(realm.warnings).toEqual([]);
  expect(realm.caught).toEqual([]);
  expect(realm.batches).toHaveLength(1);
  const root = treeOf(realm.batches);
  const texts = paragraphs(root);
  const find = (text: string) => {
    const found = texts.find((node) => content(node) === text);
    if (found === undefined)
      throw new Error(`${text} is not among ${texts.map(content).join("|")}`);
    return found;
  };
  return { realm, root, texts: texts.map(content), find };
}

const location = { file: "src/app.tsx", line: 2, column: 5 };
const thrown: MappedError = {
  kind: "exception",
  title: "Uncaught exception",
  message: "TypeError: row 2",
  frames: [
    { name: "Row", location, note: null, framework: false },
    { name: "renderWithHooks", location, note: null, framework: true },
  ],
  excerpt: {
    location,
    firstLine: 1,
    lines: ["function Row() {", "  throw new TypeError();", ""],
    caret: 2,
  },
  componentStack: [
    { name: "Row", location, note: null, framework: false },
    { name: "App", location, note: null, framework: false },
  ],
  truncated: false,
};
const stopped = (title: string, message: string): MappedError => ({
  kind: "stopped",
  title,
  message,
  frames: [],
  excerpt: null,
  componentStack: [],
  truncated: false,
});

const FOOTER = "Save a fix to reload.";

describe("the screen shows", () => {
  test("an exception with its source, the app's frames and the components", async () => {
    const { texts } = await shown([thrown]);
    expect(texts).toEqual([
      "Uncaught exception",
      "TypeError: row 2",
      "src/app.tsx:2:5",
      "1",
      "2",
      "3",
      "function Row() {",
      "  ",
      "throw",
      "  throw new TypeError();",
      " ",
      "at Row (src/app.tsx:2:5)",
      "… 1 framework frame",
      "React component stack",
      "at Row (src/app.tsx:2:5)\nat App (src/app.tsx:2:5)",
      FOOTER,
    ]);
  });

  test.each([
    [
      "a rejection",
      { ...thrown, kind: "rejection", title: "Unhandled rejection" },
    ],
    ["a build error", buildFailure("Expected expression")],
    [
      "a rejected update",
      stopped("JavaScript stopped: the runner rejected an update", "op 3"),
    ],
    [
      "an update Dekto cannot read",
      stopped("JavaScript stopped: the app sent an update", "ops[0]"),
    ],
    [
      "a full heap",
      stopped(
        "JavaScript stopped: the JavaScript heap is full",
        "the limit is 256 MiB",
      ),
    ],
    ["an engine failure", stopped("JavaScript stopped: the engine failed", "")],
    [
      "a mismatch",
      stopped("JavaScript stopped: they do not match", "52 and 53"),
    ],
  ] satisfies [string, MappedError][])("%s", async (_name, error) => {
    const { texts } = await shown([error]);
    expect(texts[0]).toBe(error.title);
    if (error.message === "") expect(texts).toEqual([error.title, FOOTER]);
    else expect(texts[1]).toBe(error.message);
    expect(texts.at(-1)).toBe(FOOTER);
  });

  test("every error of a build, up to a limit", async () => {
    const errors = (count: number) =>
      Array.from({ length: count }, (_, index) => buildFailure(`${index}`));
    const few = await shown(errors(2));
    expect(few.texts).toEqual(["Build error", "0", "Build error", "1", FOOTER]);
    const many = await shown(errors(12));
    expect(many.texts.slice(-2)).toEqual([
      "… and 2 more; the terminal shows all of them.",
      FOOTER,
    ]);
  });

  test("what the runner cut", async () => {
    const { texts } = await shown([{ ...thrown, truncated: true }]);
    expect(texts[2]).toBe("… (cut by the runner)");
  });

  test("a message without a stack and a stack without a name", async () => {
    const frames = [
      { name: null, location: null, note: "native", framework: false },
    ];
    const bare = { ...thrown, excerpt: null, componentStack: [], frames };
    const { texts } = await shown([bare]);
    expect(texts).toEqual([thrown.title, thrown.message, "native", FOOTER]);
  });
});

describe("the screen", () => {
  test.each([
    ["light", [255, 255, 255, 255], [29, 29, 31, 255]],
    [null, [255, 255, 255, 255], [29, 29, 31, 255]],
    ["dark", [30, 30, 30, 255], [240, 240, 240, 255]],
  ] as const)("draws %s", async (scheme, background, ink) => {
    const { root, find, realm } = await shown([thrown], {
      color_scheme: scheme,
    });
    expect(root.children[0]?.style.background).toEqual(background);
    expect(find("TypeError: row 2").style.color).toEqual(ink);
    // The label ink of the window is not relied on: every text has a colour of its own.
    const uncoloured = paragraphs(root).filter(
      (node) => node.style.color === undefined && content(node).trim() !== "",
    );
    expect(uncoloured.map(content)).toEqual([]);
    // A change while it is shown changes it, and creates nothing.
    realm.publish({ color_scheme: scheme === "dark" ? "light" : "dark" });
    expect(realm.batches).toHaveLength(2);
    const changes = realm.batches[1]?.ops ?? [];
    expect(changes.length).toBeGreaterThan(5);
    expect(changes.every(({ op }) => op === "patch")).toBe(true);
  });

  test("scrolls, and keeps the last line in view", async () => {
    const { root } = await shown([thrown]);
    const [page] = root.children;
    const [scroll, , footer] = page?.children ?? [];
    expect(page?.style).toMatchObject({ grow: 1, min_height: { points: 0 } });
    expect(scroll?.props.scroll).toBe("vertical");
    expect(scroll?.style).toMatchObject({
      grow: 1,
      basis: { points: 0 },
      min_height: { points: 0 },
    });
    expect(footer && content(footer)).toBe(FOOTER);
  });

  test("lets every text but the numbers and the mark be selected and read out", async () => {
    const { root } = await shown([thrown]);
    const selectable = paragraphs(root)
      .filter(({ props }) => props.selectable === true)
      .map(content);
    expect(selectable).toEqual([
      "Uncaught exception",
      "TypeError: row 2",
      "src/app.tsx:2:5",
      "function Row() {",
      "  throw new TypeError();",
      " ",
      "at Row (src/app.tsx:2:5)",
      "at Row (src/app.tsx:2:5)\nat App (src/app.tsx:2:5)",
    ]);
    const silent = below(root)
      .filter(({ props }) => JSON.stringify(props).includes('"hidden":true'))
      .flatMap((node) => paragraphs(node).map(content));
    expect(silent).toEqual(["1", "2", "3", "  ", "throw"]);
  });

  test("underlines what is marked, behind its line and in no more space", async () => {
    const { root, find } = await shown([thrown]);
    const line = find("  throw new TypeError();");
    const row = parentOf(root, line);
    const [mark] = row.children;
    expect(row.children).toEqual([mark, line]);
    expect(row.style).toEqual(parentOf(root, find("function Row() {")).style);
    expect(mark?.style).toMatchObject({
      position: "absolute",
      inset: [{ points: 0 }, "auto", { points: 0 }, { points: 0 }],
      direction: "row",
    });
    // The texts that push the underline into place and give it its width are those of the line.
    const [before, underlined] = mark?.children ?? [];
    const [marked, underline] = underlined?.children ?? [];
    for (const part of [before, marked]) {
      expect(part?.style).toMatchObject({
        font_size: line.style.font_size,
        line_height: line.style.line_height,
        color: [0, 0, 0, 0],
        shrink: 0,
      });
      expect(part?.style.font_weight).toBe(line.style.font_weight);
      // In the line's monospaced font, so the underline sits under what it marks.
      expect(part?.style.font_family).toBe("monospace");
      expect(part?.style.font_family).toBe(line.style.font_family);
    }
    expect(before && content(before)).toBe("  ");
    expect(marked && content(marked)).toBe("throw");
    expect(underlined?.style).toMatchObject({
      shrink: 0,
      min_width: { points: LAYOUT.markWidth },
    });
    expect(underline?.style).toMatchObject({
      position: "absolute",
      inset: ["auto", { points: 0 }, { points: 0 }, { points: 0 }],
      height: { points: 2 },
      background: [196, 0, 26, 255],
    });
  });

  test("has its lines as far apart as their numbers, and no row for the mark", async () => {
    const { root, find } = await shown([thrown]);
    const heights = (node: Drawn) =>
      paragraphs(node).map(({ style }) => style.line_height);
    const numbers = parentOf(root, find("2"));
    expect(heights(numbers)).toEqual([18, 18, 18]);
    expect(numbers.children.map(({ kind }) => kind)).toEqual([
      "text",
      "text",
      "text",
    ]);
    const lines = parentOf(root, parentOf(root, find("function Row() {")));
    expect(lines.children).toHaveLength(3);
    for (const column of [numbers, lines])
      expect(column.style.gap).toBeUndefined();
  });

  test("scrolls long source lines sideways in their own box, beside the numbers", async () => {
    const { root, find } = await shown([thrown]);
    const box = below(root).find(
      (node) =>
        node.props.scroll === "horizontal" &&
        below(node).includes(find("function Row() {")),
    );
    if (box === undefined) throw new Error("no box");
    const inside = below(box);
    expect(inside.includes(find("TypeError: row 2"))).toBe(false);
    const code = parentOf(root, box);
    expect(code.style.direction).toBe("row");
    expect(code.children).toEqual([parentOf(root, find("1")), box]);
    expect(code.children[0]?.style.shrink).toBe(0);
    expect(box.style).toMatchObject({ grow: 1, min_width: { points: 0 } });
    // A mark after the longest line is in view at the end of the way.
    expect(box.children[0]?.style.padding).toEqual([0, LAYOUT.markWidth, 0, 0]);
  });

  test("cuts the line of the place to the window, also after a resize", async () => {
    const text =
      "  const total = orders.reduce((sum, order) => sum + order.lines.length, 0;";
    const excerpt = {
      location: { ...location, line: 12 },
      firstLine: 11,
      lines: ["function App() {", text, "  return <Text>{total}</Text>;"],
      caret: text.length - 1,
    };
    const window = (width: number) => ({
      window: { width, height: 300, scale: 2, font_scale: 1 as const },
    });
    const { texts, realm } = await shown([{ ...thrown, excerpt }], window(400));
    const cutText = "…, order) => sum + order.lines.length, 0";
    expect(texts).toContain(`${cutText};`);
    expect(texts).toContain(cutText);
    expect(texts).toContain("  return <Text>{total}</Text>;");
    expect(texts).not.toContain(text);

    const changes = () =>
      (realm.batches.at(-1)?.ops ?? []).map((op) =>
        op.op === "text" || op.op === "append_text" ? op.text : op.op,
      );
    realm.publish(window(640));
    expect(realm.batches).toHaveLength(2);
    expect(changes().sort()).toEqual([text.slice(0, -1), text].sort());
    // Nothing more of it is cut or shown.
    realm.publish(window(1000));
    expect(realm.batches).toHaveLength(2);
    realm.publish(window(400));
    expect(changes().sort()).toEqual([cutText, `${cutText};`].sort());
  });

  test("leaves the source the width that it is cut to", async () => {
    const { root, find } = await shown([thrown]);
    const [page] = root.children;
    const [scroll] = page?.children ?? [];
    const code = parentOf(root, parentOf(root, find("1")));
    const box = parentOf(root, code);
    expect(scroll?.children[0]?.style.padding).toEqual([16, 16, 16, 16]);
    expect(box.style.padding).toEqual([10, 10, 10, 10]);
    expect(code.style.gap).toBe(10);
    const padded = 2 * 16 + 2 * 10 + 10;
    // A digit, bold in the line of the place, is one SF Mono advance: 7.418 points.
    expect(sourceWidth(400, 1)).toBeLessThanOrEqual(400 - padded - 7.42);
    expect(sourceWidth(400, 1)).toBeGreaterThan(400 - padded - 8);
    // Numbers and code are monospaced, so columns line up and the mark sits under
    // the characters it marks.
    expect(find("2").style).toMatchObject({
      font_size: 12,
      font_weight: "bold",
      font_family: "monospace",
      color: [196, 0, 26, 255],
    });
    expect(find("function Row() {").style).toMatchObject({
      font_size: 12,
      font_family: "monospace",
    });
  });

  test("shows the first line of a message bold and what follows regular", async () => {
    const text = 'Expected ")"\nSuggested: )\na note';
    const { find } = await shown([buildFailure(text), buildFailure("one")]);
    const message = find(text);
    expect(message.props.selectable).toBe(true);
    expect(message.style.font_weight).toBeUndefined();
    const [first, rest, ...others] = message.children;
    expect(first?.style.font_weight).toBe("semibold");
    expect(first && content(first)).toBe('Expected ")"');
    expect(rest).toMatchObject({ kind: "raw", text: "\nSuggested: )\na note" });
    expect(others).toEqual([]);
    const [only] = find("one").children;
    expect(only?.style.font_weight).toBe("semibold");
    expect(only && content(only)).toBe("one");
    expect((await shown([buildFailure("\nsecond")])).texts).toContain(
      "\nsecond",
    );
  });

  test("has room below its last line at the end of the way", async () => {
    const { root } = await shown([thrown]);
    const scrolled = root.children[0]?.children[0]?.children[0];
    expect(scrolled?.style).toMatchObject({
      padding: [16, 16, 16, 16],
      shrink: 0,
    });
  });

  test("leaves room for a titlebar it draws under", async () => {
    const standard = await shown([thrown]);
    expect(standard.root.children[0]?.style.padding).toEqual([0, 0, 0, 0]);
    const transparent = await shown([thrown], {
      titlebar: { style: "transparent", height: 40, leading: 78 },
    });
    expect(transparent.root.children[0]?.style.padding).toEqual([40, 0, 0, 0]);
  });

  test("draws hostile data as text", async () => {
    const hostile = '\0\u001b]0;x\u0007\ud800 </script> `\\ " __proto__';
    const name = "n".repeat(100_000);
    const frames = Array.from({ length: 10_000 }, () => ({
      name,
      location: { ...location, file: hostile },
      note: null,
      framework: false,
    }));
    const { texts, root } = await shown([
      {
        ...thrown,
        title: hostile,
        message: hostile + "x".repeat(1 << 20),
        frames,
        componentStack: frames,
        excerpt: {
          location,
          firstLine: 2,
          lines: [hostile.repeat(1000)],
          caret: 4_000,
        },
        truncated: true,
      },
    ]);
    expect(texts[0]).toBe(
      '\uFFFD\uFFFD]0;x\uFFFD\uFFFD </script> `\\ " __proto__',
    );
    expect(texts[1]?.length).toBeLessThan(9000);
    expect(below(root).length).toBeLessThan(100);
  });
});

describe("a bundle of the screen", () => {
  const note = (message: string): ScreenData =>
    screenData([buildFailure(message)]);

  test("holds its own data, also if builds overlap", async () => {
    const overlapping = ["first", "second", "third"].map((message) =>
      scriptOf(note(`the ${message} message`)),
    );
    const scripts = await Promise.all(overlapping);
    for (const [index, message] of ["first", "second", "third"].entries())
      expect(scripts[index]?.match(/the \w+ message/g)).toEqual([
        `the ${message} message`,
      ]);
  });

  test("is built ahead with no data", async () => {
    const prepared = new ErrorScreen(APP);
    await prepared.prepare();
    expect(
      Buffer.from(await prepared.build(note("later"))).toString(),
    ).toContain('"later"');
    await prepared.dispose();
  });

  /** An app whose `@dekto/core` and `react` are `modules`, in a fresh directory. */
  function appWith(modules: Readonly<Record<string, string>>): string {
    const root = temporaryDirectory();
    for (const [path, text] of Object.entries(modules)) {
      const file = join(root, "node_modules", path);
      mkdirSync(join(file, ".."), { recursive: true });
      writeFileSync(file, text);
    }
    mkdirSync(join(root, "src"));
    writeFileSync(join(root, "src/index.tsx"), 'console.log("the app");');
    return root;
  }

  test("is built on the app's own dekto and react and on no code of the app", async () => {
    const app = appWith({
      "@dekto/core/index.js": `
        export const ScrollView = "ours", Text = "ours", View = "ours";
        export const StyleSheet = {}, useColorScheme = null, useTitlebar = null;
        export const useWindowDimensions = null;
        export function render() { console.log("the app's dekto") }`,
      "react/index.js": "",
      "react/jsx-runtime.js":
        'export const jsx = "the app\'s react", jsxs = "", Fragment = "";',
    });
    const own = new ErrorScreen(appIn(app));
    onTestFinished(() => own.dispose());
    const script = Buffer.from(await own.build(note("x"))).toString();
    expect(script).toContain("the app's dekto");
    expect(script).toContain("the app's react");
    expect(script).not.toContain('"the app"');
    // Neither the repository's dekto nor its react is in it.
    expect(script.length).toBeLessThan(20_000);
  });

  test("is built on what the entry finds, wherever the command runs", async () => {
    const workspace = appWith({});
    const member = appWith({
      "@dekto/core/index.js": `
        export const ScrollView = "ours", Text = "ours", View = "ours";
        export const StyleSheet = {}, useColorScheme = null, useTitlebar = null;
        export const useWindowDimensions = null;
        export function render() { console.log("the member's dekto") }`,
      "react/jsx-runtime.js": 'export const jsx = "", jsxs = "";',
    });
    const entry = join(member, "src/index.tsx");
    const own = new ErrorScreen({ app: workspace, entry });
    onTestFinished(() => own.dispose());
    const script = Buffer.from(await own.build(note("x"))).toString();
    expect(script).toContain("the member's dekto");
  });

  test("that cannot be built is one line, and one that can be is built later", async () => {
    const app = appWith({});
    const broken = new ErrorScreen(appIn(app));
    onTestFinished(() => broken.dispose());
    await broken.prepare();
    const reason = await broken.build(note("x")).catch(screenFailure);
    expect(reason).toMatch(/^Could not resolve "(@dekto\/core|react)[^\n]*$/);
    for (const name of ["@dekto/core", "react"]) {
      const link = join(app, "node_modules", name);
      mkdirSync(dirname(link), { recursive: true });
      symlinkSync(realpathSync(join(COUNTER, "node_modules", name)), link);
    }
    const script = Buffer.from(await broken.build(note("now"))).toString();
    expect(script).toContain('"now"');
  });

  test("is refused once the command is ending", async () => {
    const ending = new ErrorScreen(APP);
    const running = ending.build(note("running"));
    // The first has started, the second waits for it.
    const waiting = ending.build(note("waiting"));
    await Promise.resolve();
    const refused = expect(waiting).rejects.toThrow("the command is ending");
    await ending.dispose();
    expect(Buffer.from(await running).toString()).toContain('"running"');
    await refused;
    await expect(ending.build(note("x"))).rejects.toThrow(
      "the command is ending",
    );
    // Never started, so there is nothing to end.
    await new ErrorScreen(APP).dispose();
  });

  test("that failed in another way says how", () => {
    expect(screenFailure(new Error("ENOSPC"))).toBe("ENOSPC");
    expect(screenFailure("odd")).toBe("odd");
    expect(screenFailure({ errors: [] })).toBe("[object Object]");
    expect(screenFailure({ errors: [{ text: 1 }] })).toBe("[object Object]");
  });
});
