import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import {
  type Batch,
  type EnvironmentSnapshot,
  MAX_WINDOWS,
  type Op,
} from "./protocol.js";
import {
  compile,
  createRealm,
  type RealmOptions,
  startupEnvironment,
} from "./realm.test-helper.js";

// The real reconciler and emitter run in a bare realm, so these tests see exactly the
// batches native would receive; native events are posted directly.
const source = `import React, {Activity, StrictMode, startTransition, Suspense, useState} from 'react';
import {Dimensions, Modal, render, Text, useIsKeyWindow, useMenuBar, useTitlebar, useWindowDimensions, useWindowTitle, View, Window} from './src/index.ts';
import {environmentListenerCount, WindowContext, windowEnvironmentCount} from './src/environment.ts';
import {dispatchServiceCallback} from './src/renderer.ts';
const h = React.createElement;
const log = [];
let ready = true;
const pending = new Promise(() => {});
function Suspend() { if (!ready) throw pending; return null; }
class Boundary extends React.Component {
  constructor(props) { super(props); this.state = {error: null}; }
  static getDerivedStateFromError(error) { return {error}; }
  componentDidCatch(error) { log.push(['caught', error.name, error.message]); }
  render() { return this.state.error ? null : this.props.children; }
}
function Menu() {
  useMenuBar({appItems: [{label: 'From a window', onSelect: () => log.push(['menu'])}]});
  return null;
}
function Title({title}) { useWindowTitle(title); return null; }
function Probe() {
  const container = React.useContext(WindowContext);
  React.useLayoutEffect(() => { log.push(['context', container === null ? null : container.container.id]); });
  return null;
}
// Every value each named Environment probe rendered, in order.
const seen = {};
function Environment({name}) {
  const size = useWindowDimensions(), titlebar = useTitlebar(), key = useIsKeyWindow();
  (seen[name] ??= []).push({size, titlebar, key});
  return null;
}
function child(item) {
  if (typeof item !== 'string') return item.window ? win(item.window) : item.environment ? h(Environment, {name: item.environment}) : h(Title, {title: item.title});
  if (item === 'text') return h(View, null, h(Text, null, 'content'));
  if (item === 'modal') return h(Modal, {accessibilityLabel: 'Dialog'}, h(Text, null, 'in a modal'));
  if (item === 'menu') return h(Menu);
  if (item === 'probe') return h(Probe);
  return h(Suspend);
}
function win({key, content = [], ...props}) { return h(Window, {key, ...props}, ...content.map(child)); }
function Documents({initial}) {
  const [open, setOpen] = useState(initial);
  return open.map((spec) => win({...spec, onRequestClose: () => setOpen((list) => list.filter((item) => item.key !== spec.key))}));
}
let boundary = 0;
function page(windows, options) {
  const inner = options.documents ? h(Documents, {initial: windows}) : windows.map(win);
  const suspended = options.suspense ? h(Suspense, {fallback: null}, inner, h(Suspend)) : inner;
  const shown = options.activity ? h(Activity, {mode: options.activity}, suspended) : suspended;
  const tree = h(Boundary, {key: options.reset ? ++boundary : boundary}, h(View, null, h(Text, null, 'main')), shown, options.mainProbe ? h(Probe) : null, options.mainEnvironment ? h(Environment, {name: 'main'}) : null);
  return options.strict ? h(StrictMode, null, tree) : tree;
}
globalThis.api = {
  log,
  seen,
  dimensions: () => Dimensions.get('window'),
  windowEnvironments: windowEnvironmentCount,
  listeners: environmentListenerCount,
  render(windows, options = {}) {
    if (options.ready !== undefined) ready = options.ready;
    const tree = page(windows, options);
    if (options.transition) startTransition(() => render(tree));
    else render(tree);
  },
  // Each render commits synchronously, in one task: no microtask runs between them.
  commitEach(pages) {
    for (const windows of pages) dispatchServiceCallback(() => render(page(windows, {})));
  },
};`;

const script = await compile(source);

/** A `<Window>` as `api.render` builds it; callbacks are host functions. */
interface WindowSpec {
  key: string;
  title?: unknown;
  edited?: unknown;
  width?: unknown;
  height?: unknown;
  minWidth?: unknown;
  minHeight?: unknown;
  resizable?: unknown;
  titlebar?: unknown;
  onRequestClose?: unknown;
  content?: readonly Content[];
}
type Content =
  | "text"
  | "modal"
  | "menu"
  | "probe"
  | "suspend"
  | { window: WindowSpec }
  | { environment: string }
  | { title: string };
interface RenderOptions {
  /** Whether the Suspend children render (they suspend while false). */
  ready?: boolean;
  /** Renders the windows inside a Suspense boundary with a Suspend after them. */
  suspense?: boolean;
  /** Renders from a startTransition. */
  transition?: boolean;
  /** A fresh error boundary, which renders its children again. */
  reset?: boolean;
  /** The windows as state an app's `onRequestClose` removes them from. */
  documents?: boolean;
  /** A context probe in the main window. */
  mainProbe?: boolean;
  /** An Environment probe named "main" in the main window. */
  mainEnvironment?: boolean;
  /** Wraps the windows in an Activity of this mode. */
  activity?: "visible" | "hidden";
  /** Wraps the page in StrictMode. */
  strict?: boolean;
}
/** What an Environment probe read in one render. */
interface Seen {
  size: { width: number; height: number; scale: number; fontScale: number };
  titlebar: EnvironmentSnapshot["titlebar"];
  key: boolean;
}
interface Api {
  readonly log: unknown[][];
  readonly seen: Record<string, Seen[]>;
  dimensions(): Seen["size"];
  windowEnvironments(): number;
  listeners(): number;
  render(windows: readonly WindowSpec[], options?: RenderOptions): void;
  commitEach(pages: readonly (readonly WindowSpec[])[]): void;
}

function realm(code = script, options: RealmOptions = {}) {
  // Modal reads the appearance, which a version 3 host serves.
  const realm = createRealm(code, { environmentService: true, ...options });
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    errors: realm.errors,
    warnings: realm.warnings,
    log: api.log,
    api,
    drain: realm.drain,
    render(windows: readonly WindowSpec[], options?: RenderOptions) {
      api.render(windows, options);
      realm.drain();
    },
    requestClose(root: number) {
      realm.event({ node: root, kind: "request_close", priority: "discrete" });
    },
    event: realm.event,
    commitEach(pages: readonly (readonly WindowSpec[])[]) {
      api.commitEach(pages);
      realm.drain();
    },
  };
}

const win = (key: string, rest: Partial<WindowSpec> = {}): WindowSpec => ({
  key,
  title: key,
  width: 480,
  height: 360,
  onRequestClose: () => {},
  ...rest,
});

const opsOf = (batch: Batch | undefined): readonly Op[] => batch?.ops ?? [];
const kinds = (batch: Batch | undefined) => opsOf(batch).map(({ op }) => op);
const windowOps = (batch: Batch | undefined) =>
  opsOf(batch).filter(
    (op) => op.op === "open_window" || op.op === "close_window",
  );
const caught = (log: readonly unknown[][]) =>
  log.filter((entry) => entry[0] === "caught").map((entry) => entry[2]);

test("mounting a Window is one batch that opens its root first, then fills and titles it", () => {
  const runtime = realm();
  runtime.render([win("settings", { content: ["text"] })]);
  expect(runtime.batches).toHaveLength(1);
  const [batch] = runtime.batches;
  expect(opsOf(batch)[0]).toEqual({
    op: "open_window",
    root: 1,
    window: { width: 480, height: 360 },
  });
  expect(opsOf(batch).filter((op) => op.op === "open_window")).toHaveLength(1);
  // The window's content goes to its own root, the page's to the main root.
  const appends = opsOf(batch).filter((op) => op.op === "append");
  expect(appends.filter((op) => op.parent === 1)).toHaveLength(1);
  expect(appends.filter((op) => op.parent === 0)).toHaveLength(1);
  expect(opsOf(batch).at(-1)).toEqual({
    op: "window",
    root: 1,
    title: "settings",
    edited: false,
  });
  expect(runtime.errors).toEqual([]);
});

test("unmounting a Window removes and destroys its content, then closes its root last", () => {
  const runtime = realm();
  runtime.render([win("settings", { content: ["text"] })]);
  const content = opsOf(runtime.batches[0]).find(
    (op) => op.op === "append" && op.parent === 1,
  );
  if (content?.op !== "append") throw new Error("no content append");
  runtime.render([]);
  expect(runtime.batches).toHaveLength(2);
  // No title reset goes to a closing root.
  expect(opsOf(runtime.batches[1])).toEqual([
    { op: "remove", parent: 1, child: content.child },
    { op: "destroy", id: content.child },
    { op: "close_window", root: 1 },
  ]);
});

test("a Window with no children is opened and titled by its own commit", () => {
  const runtime = realm();
  runtime.render([win("empty")]);
  const ops = opsOf(runtime.batches[0]);
  expect(ops[0]).toEqual({
    op: "open_window",
    root: 1,
    window: { width: 480, height: 360 },
  });
  expect(ops.at(-1)).toEqual({
    op: "window",
    root: 1,
    title: "empty",
    edited: false,
  });
  // Nothing else names the root.
  expect(ops.filter((op) => JSON.stringify(op).includes('"parent":1'))).toEqual(
    [],
  );
});

test("windows opened in one commit open first, in increasing root order, nested ones too", () => {
  const runtime = realm();
  runtime.render([
    win("outer", {
      content: ["text", { window: win("inner", { content: ["text"] }) }],
    }),
    win("second", { content: ["text"] }),
  ]);
  const ops = opsOf(runtime.batches[0]);
  expect(ops.slice(0, 3)).toEqual([
    { op: "open_window", root: 1, window: { width: 480, height: 360 } },
    { op: "open_window", root: 2, window: { width: 480, height: 360 } },
    { op: "open_window", root: 3, window: { width: 480, height: 360 } },
  ]);
  expect(windowOps(runtime.batches[0])).toHaveLength(3);
  // React appends the inner window's content before the outer's, so the inner root
  // is named first: each root is titled once, whichever ID it got.
  const titles = ops.flatMap((op) =>
    op.op === "window" ? [[op.root, op.title]] : [],
  );
  expect(titles.sort()).toEqual([
    [1, "inner"],
    [2, "outer"],
    [3, "second"],
  ]);
  // Unmounting both closes the three roots after every removal.
  runtime.render([]);
  const closing = kinds(runtime.batches[1]);
  expect(closing.slice(-3)).toEqual([
    "close_window",
    "close_window",
    "close_window",
  ]);
  expect(closing.slice(0, -3)).not.toContain("close_window");
});

test("a key change closes the window and opens a new root; IDs are never reused", () => {
  const runtime = realm();
  runtime.render([win("a", { content: ["text"] })]);
  runtime.render([win("b", { content: ["text"] })]);
  expect(windowOps(runtime.batches[1])).toEqual([
    { op: "open_window", root: 2, window: { width: 480, height: 360 } },
    { op: "close_window", root: 1 },
  ]);
  expect(kinds(runtime.batches[1])[0]).toBe("open_window");
  expect(kinds(runtime.batches[1]).at(-1)).toBe("close_window");
  runtime.render([]);
  runtime.render([win("a")]);
  expect(windowOps(runtime.batches[3])).toEqual([
    { op: "open_window", root: 3, window: { width: 480, height: 360 } },
  ]);
});

test("a re-render of an open window sends only what changed", () => {
  const runtime = realm();
  runtime.render([win("a", { content: ["text"] })]);
  runtime.render([win("a", { content: ["text"] })]);
  expect(runtime.batches).toHaveLength(1);
  runtime.render([win("a", { title: "renamed", content: ["text"] })]);
  expect(opsOf(runtime.batches[1])).toEqual([
    { op: "window", root: 1, title: "renamed", edited: false },
  ]);
});

test("a suspended render takes no root ID; the commit that reveals the window takes the first", () => {
  const runtime = realm();
  runtime.render([win("a", { content: ["text"] })], {
    suspense: true,
    ready: false,
  });
  for (const batch of runtime.batches) expect(windowOps(batch)).toEqual([]);
  runtime.render([win("a", { content: ["text"] })], {
    suspense: true,
    ready: true,
  });
  const opens = runtime.batches.flatMap(windowOps);
  expect(opens).toEqual([
    { op: "open_window", root: 1, window: { width: 480, height: 360 } },
  ]);
});

test("windows of a transition that suspends count once when it renders again", () => {
  const runtime = realm();
  const windows = Array.from({ length: 15 }, (_, index) =>
    win(`w${index}`, { content: ["suspend"] }),
  );
  runtime.render(windows, { transition: true, ready: false });
  expect(runtime.batches.flatMap(windowOps)).toEqual([]);
  runtime.render(windows, { transition: true, ready: true });
  expect(caught(runtime.log)).toEqual([]);
  expect(
    runtime.batches.flatMap(windowOps).map((op) => op.op === "open_window"),
  ).toEqual(Array(15).fill(true));
});

test("a Window beyond the 15 besides the main one throws at render, alone or in one commit", () => {
  const runtime = realm();
  const fifteen = Array.from({ length: 15 }, (_, index) => win(`w${index}`));
  runtime.render(fifteen);
  expect(windowOps(runtime.batches[0])).toHaveLength(15);
  runtime.render([...fifteen, win("w15")]);
  expect(caught(runtime.log)).toEqual([
    "Dekto opens at most 15 windows besides the main one",
  ]);
  // The boundary unmounted the 15: no batch ever had a 16th open.
  expect(runtime.batches.flatMap(windowOps).filter(isOpen)).toHaveLength(15);

  const atOnce = realm();
  atOnce.render([...fifteen, win("w15")]);
  expect(caught(atOnce.log)).toEqual([
    "Dekto opens at most 15 windows besides the main one",
  ]);
  expect(atOnce.batches.flatMap(windowOps)).toEqual([]);
});

const isOpen = (op: Op) => op.op === "open_window";

test("re-rendering open windows claims nothing", () => {
  const runtime = realm();
  const fifteen = Array.from({ length: 15 }, (_, index) =>
    win(`w${index}`, { content: ["text"] }),
  );
  runtime.render(fifteen);
  runtime.render(fifteen.map((spec) => ({ ...spec, title: "again" })));
  expect(caught(runtime.log)).toEqual([]);
  expect(runtime.batches).toHaveLength(2);
});

test("closing windows makes room: 15 close and 15 more open", () => {
  const runtime = realm();
  const fifteen = (prefix: string) =>
    Array.from({ length: 15 }, (_, index) => win(`${prefix}${index}`));
  runtime.render(fifteen("a"));
  runtime.render([]);
  runtime.render(fifteen("b"));
  expect(caught(runtime.log)).toEqual([]);
  expect(windowOps(runtime.batches[2]).filter(isOpen)).toHaveLength(15);
});

test("windows a commit opened count once in a later commit of the same task", () => {
  const runtime = realm();
  const eight = Array.from({ length: 8 }, (_, index) => win(`a${index}`));
  const seven = Array.from({ length: 7 }, (_, index) => win(`b${index}`));
  runtime.commitEach([eight, [...eight, ...seven]]);
  expect(caught(runtime.log)).toEqual([]);
  expect(runtime.batches.flatMap(windowOps).filter(isOpen)).toHaveLength(15);
});

test("StrictMode opens each of 15 windows once and closes none", () => {
  const runtime = realm();
  runtime.render(
    Array.from({ length: 15 }, (_, index) =>
      win(`w${index}`, { content: ["text"] }),
    ),
    { strict: true },
  );
  expect(caught(runtime.log)).toEqual([]);
  const ops = runtime.batches.flatMap(windowOps);
  expect(ops.filter(isOpen)).toHaveLength(15);
  expect(ops.filter((op) => op.op === "close_window")).toEqual([]);
});

test("a Window in a hidden Activity opens with its content hidden, and stays open while hidden", () => {
  const runtime = realm();
  runtime.render([win("a", { content: ["text"] })], { activity: "hidden" });
  // React commits the hidden subtree after the page, in a batch of its own.
  const opening = runtime.batches.at(-1);
  expect(windowOps(opening)).toEqual([
    { op: "open_window", root: 1, window: { width: 480, height: 360 } },
  ]);
  const content = opsOf(opening).find(
    (op) => op.op === "append" && op.parent === 1,
  );
  if (content?.op !== "append") throw new Error("no content");
  expect(opsOf(opening)).toContainEqual({
    op: "patch",
    id: content.child,
    props: { hidden: { set: true } },
  });
  const count = runtime.batches.length;
  runtime.render([win("a", { content: ["text"] })], { activity: "visible" });
  runtime.render([win("a", { content: ["text"] })], { activity: "hidden" });
  expect(runtime.batches.slice(count).map(opsOf)).toEqual([
    [{ op: "patch", id: content.child, props: { hidden: { set: false } } }],
    [{ op: "patch", id: content.child, props: { hidden: { set: true } } }],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("the last window root ID is used, and the next window throws at render", () => {
  const runtime = realm(script, { roots: [65_534] });
  runtime.render([win("last")]);
  expect(windowOps(runtime.batches[0])).toEqual([
    { op: "open_window", root: 65_535, window: { width: 480, height: 360 } },
  ]);
  runtime.render([]);
  runtime.render([win("beyond")], { reset: true });
  expect(caught(runtime.log)).toEqual([
    "Window identity space exhausted; restart runtime",
  ]);
  expect(runtime.batches.flatMap(windowOps).filter(isOpen)).toHaveLength(1);
});

test("the spec carries each declared field, and only those that differ from the wire defaults", () => {
  const runtime = realm();
  runtime.render([
    win("a", {
      minWidth: 240,
      minHeight: 360,
      resizable: false,
      onRequestClose: undefined,
      titlebar: { transparent: true },
    }),
    win("b", { resizable: true, titlebar: "standard", minWidth: null }),
    win("c", { titlebar: { transparent: true, height: 28 } }),
  ]);
  expect(windowOps(runtime.batches[0])).toEqual([
    {
      op: "open_window",
      root: 1,
      window: {
        width: 480,
        height: 360,
        min_width: 240,
        min_height: 360,
        resizable: false,
        closable: false,
        titlebar: { transparent: { height: 52 } },
      },
    },
    { op: "open_window", root: 2, window: { width: 480, height: 360 } },
    {
      op: "open_window",
      root: 3,
      window: {
        width: 480,
        height: 360,
        titlebar: { transparent: { height: 28 } },
      },
    },
  ]);
});

test.each([
  [{ width: 0 }, "Window width must be a number above 0"],
  [{ width: -1 }, "Window width must be a number above 0"],
  [{ height: Number.NaN }, "Window height must be a number above 0"],
  [{ height: Number.POSITIVE_INFINITY }, "Window height must be a number"],
  [{ width: 2 ** 24 + 1 }, "Window width must be a number"],
  [{ width: "480" }, "Window width must be a number"],
  [{ minWidth: 481 }, "Window minWidth is above the size it opens with"],
  [{ minHeight: 0 }, "Window minHeight must be a number above 0"],
  [{ titlebar: { transparent: true, height: 27 } }, "titlebar height must be"],
  [{ titlebar: { transparent: true, height: 97 } }, "titlebar height must be"],
  [{ titlebar: { transparent: true, height: Number.NaN } }, "titlebar height"],
  [{ titlebar: "hidden" }, "titlebar"],
  [{ titlebar: { transparent: false } }, "titlebar"],
  [{ resizable: "yes" }, "resizable must be a boolean"],
  [{ edited: 1 }, "edited must be a boolean"],
  [{ onRequestClose: "close" }, "onRequestClose must be a function"],
])("%j throws at render and sends nothing", (props, message) => {
  const runtime = realm();
  runtime.render([win("bad", props)]);
  const [error] = caught(runtime.log);
  expect(String(error)).toContain(message);
  expect(runtime.batches.flatMap(windowOps)).toEqual([]);
});

test("the largest size, a minimum equal to it and the titlebar bounds open", () => {
  const runtime = realm();
  runtime.render([
    win("a", { width: 2 ** 24, minWidth: 2 ** 24, height: 0.5 }),
    win("b", { titlebar: { transparent: true, height: 96 } }),
  ]);
  expect(caught(runtime.log)).toEqual([]);
  expect(windowOps(runtime.batches[0])).toHaveLength(2);
});

test("request_close on a window root calls its latest committed onRequestClose", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render([win("a", { onRequestClose: () => calls.push("first") })]);
  runtime.render([win("a", { onRequestClose: () => calls.push("second") })]);
  runtime.requestClose(1);
  expect(calls).toEqual(["second"]);
  // A root that has no window, or one with no handler, is ignored.
  runtime.requestClose(2);
  runtime.render([win("a", { onRequestClose: undefined })]);
  runtime.requestClose(1);
  expect(calls).toEqual(["second"]);
  expect(runtime.errors).toEqual([]);
});

test("onRequestClose that unmounts its window closes it in the next batch", () => {
  const runtime = realm();
  runtime.render([win("a", { content: ["text"] }), win("b")], {
    documents: true,
  });
  runtime.requestClose(1);
  expect(runtime.batches).toHaveLength(2);
  expect(kinds(runtime.batches[1])).toEqual([
    "remove",
    "destroy",
    "close_window",
  ]);
  // After the close, its root takes no request.
  runtime.requestClose(1);
  expect(runtime.batches).toHaveLength(2);
});

test("useMenuBar inside a Window declares the app's menu bar on the main root", () => {
  const runtime = realm();
  runtime.render([win("a", { content: ["menu"] })]);
  const menus = opsOf(runtime.batches[0]).filter((op) => op.op === "menu_bar");
  expect(menus).toHaveLength(1);
  const [menu] = menus;
  if (menu?.op !== "menu_bar" || !menu.menu) throw new Error("no menu");
  expect(menu.root).toBe(0);
  const [item] = menu.menu.app_items;
  if (!item || !("item" in item)) throw new Error("no item");
  // The menu's command is routed from the main root.
  runtime.event({
    node: 0,
    kind: "menu_select",
    item: item.item,
    priority: "discrete",
  });
  expect(runtime.log).toContainEqual(["menu"]);
  // A window root routes no menu command.
  runtime.event({
    node: 1,
    kind: "menu_select",
    item: item.item,
    priority: "discrete",
  });
  expect(runtime.log.filter((entry) => entry[0] === "menu")).toHaveLength(1);
});

test("a Modal inside a Window appends its layer to the window root", () => {
  const runtime = realm();
  runtime.render([win("a", { content: ["modal"] })]);
  const layer = opsOf(runtime.batches[0]).find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view.layer,
  );
  if (layer?.op !== "create") throw new Error("no layer");
  expect(opsOf(runtime.batches[0])).toContainEqual({
    op: "append",
    parent: 1,
    child: layer.id,
  });
});

test("useWindowTitle inside a Window titles that window, and the most recent owner wins", () => {
  const runtime = realm();
  runtime.render([win("a", { content: [{ title: "from a child" }] })]);
  expect(opsOf(runtime.batches[0]).filter((op) => op.op === "window")).toEqual([
    { op: "window", root: 1, title: "from a child", edited: false },
  ]);
  runtime.render([win("a", { edited: true })]);
  expect(opsOf(runtime.batches[1])).toEqual([
    { op: "window", root: 1, title: "a", edited: true },
  ]);
});

test("WindowContext gives a window's children its root, and null in the main window", () => {
  const runtime = realm();
  runtime.render([win("a", { content: ["probe"] })], { mainProbe: true });
  expect(runtime.log.filter((entry) => entry[0] === "context")).toEqual([
    ["context", 1],
    ["context", null],
  ]);
});

test("changing a prop fixed at open warns once in development and sends nothing", () => {
  const runtime = realm();
  runtime.render([win("a")]);
  runtime.render([win("a", { width: 500 })]);
  runtime.render([win("a", { width: 520, resizable: false })]);
  expect(runtime.batches).toHaveLength(1);
  const fixed = runtime.warnings.filter((warning) =>
    String(warning[0]).includes("read when the window opens"),
  );
  expect(fixed).toHaveLength(1);
});

test("a Window without onRequestClose warns in development when it opens", () => {
  const runtime = realm();
  runtime.render([win("a", { onRequestClose: undefined })]);
  runtime.render([win("a", { onRequestClose: undefined, title: "b" })]);
  expect(
    runtime.warnings.filter((warning) =>
      String(warning[0]).includes("without onRequestClose"),
    ),
  ).toHaveLength(1);
});

test("development warnings are stripped in production", async () => {
  const code = await compile(source, { production: true, minify: true });
  expect(code).not.toContain("read when the window opens");
  expect(code).not.toContain("without onRequestClose");
  const runtime = realm(code);
  runtime.render([win("a", { onRequestClose: undefined })]);
  runtime.render([win("a", { width: 500 })]);
  expect(runtime.warnings).toEqual([]);
  expect(runtime.batches.flatMap(windowOps).filter(isOpen)).toHaveLength(1);
});

test("golden window-open", () => {
  const runtime = realm();
  runtime.render(
    [
      win("editor", {
        edited: true,
        minWidth: 320,
        minHeight: 240,
        content: ["text", "menu", "modal"],
      }),
      win("palette", {
        width: 240,
        height: 400,
        resizable: false,
        titlebar: { transparent: true, height: 40 },
        content: ["text"],
      }),
    ],
    { documents: true },
  );
  // The user closes the editor; its handler unmounts it.
  runtime.requestClose(1);
  runtime.render([], { reset: true });
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
  expectGolden("window-open", runtime.batches);
});

test("public package gzip delta and unused Window leaves 0 B", async () => {
  const full = await measure("export * from './index.ts'");
  const baseline = await measure("export * from './index.ts'", {
    omit: ["window"],
  });
  expectWithinBudget(
    "window",
    full.gzip - baseline.gzip,
    `gzip full=${full.gzip} without=${baseline.gzip}`,
  );
  await expectUnused(full, ["window.ts"], "Window must be rendered");
});

/**
 * The window roots host.js keeps besides the startup root: dekto-js's
 * MAX_ENVIRONMENT_ROOTS (2 × MAX_WINDOWS) less the startup root (MW-1).
 */
const HELD_WINDOW_ROOTS = 2 * MAX_WINDOWS - 1;

/**
 * A realm whose host keeps the environment as host.js does since host interface 8: the
 * startup root's snapshot plus at most 31 window roots' (the lowest forgotten first),
 * per-root revisions, `getEnvironment(root)` throwing `invalid_argument` for a root it
 * does not hold, and one listener for every root. It counts window-root reads.
 */
function laneRealm() {
  let main = startupEnvironment();
  const held = new Map<number, EnvironmentSnapshot>();
  const reads = new Map<number, number>();
  /** Native's own revision counter per root, which outlives the host cache. */
  const revisions = new Map<number, number>();
  let listener: ((snapshot: EnvironmentSnapshot) => void) | undefined;
  const runtime = realm(script, {
    services: () => ({
      getEnvironment(root?: number) {
        if (root === undefined || root === main.root) return main;
        reads.set(root, (reads.get(root) ?? 0) + 1);
        const snapshot = held.get(root);
        if (snapshot === undefined)
          throw Object.assign(new Error("host API: invalid_argument"), {
            code: "invalid_argument",
          });
        return snapshot;
      },
      listenEnvironment(callback: (snapshot: EnvironmentSnapshot) => void) {
        listener = callback;
      },
    }),
  });
  return {
    ...runtime,
    reads: (root: number) => reads.get(root) ?? 0,
    holds: (root: number) => held.has(root),
    /** Native samples `root`: one engine turn, cache first, then the listener. */
    sample(root: number, change: Partial<EnvironmentSnapshot> = {}) {
      const previous = root === main.root ? main : held.get(root);
      const revision = change.revision ?? (revisions.get(root) ?? 0) + 1;
      revisions.set(root, revision);
      const snapshot: EnvironmentSnapshot = {
        ...(previous ?? startupEnvironment({ root })),
        ...change,
        root,
        revision,
      };
      if (previous !== undefined && revision <= previous.revision) return;
      if (root === main.root) main = snapshot;
      else {
        if (previous === undefined && held.size >= HELD_WINDOW_ROOTS)
          held.delete(Math.min(...held.keys()));
        held.set(root, snapshot);
      }
      listener?.(snapshot);
      runtime.drain();
    },
  };
}

const latest = (runtime: { api: Api }, name: string) =>
  runtime.api.seen[name]?.at(-1);
const size = (width: number, height: number, scale: number) => ({
  width,
  height,
  scale,
  fontScale: 1,
});
const windowOf = (width: number, height: number, scale: number) => ({
  window: { width, height, scale, font_scale: 1 as const },
});

test("until its first snapshot a window's hooks read its declared size and titlebar with the main window's scale", () => {
  const runtime = laneRealm();
  runtime.render(
    [
      win("a", {
        width: 480,
        height: 360,
        titlebar: { transparent: true, height: 40 },
        content: [{ environment: "a" }],
      }),
      win("b", { width: 300, height: 200, content: [{ environment: "b" }] }),
    ],
    { mainEnvironment: true },
  );
  expect(runtime.api.seen.a?.[0]).toEqual({
    size: size(480, 360, 1),
    titlebar: { style: "transparent", height: 40, leading: 0 },
    key: true,
  });
  expect(latest(runtime, "b")?.size).toEqual(size(300, 200, 1));
  expect(latest(runtime, "b")?.titlebar).toEqual({
    style: "standard",
    height: 0,
    leading: 0,
  });
  expect(latest(runtime, "main")?.size).toEqual(size(800, 600, 1));
  // The main window's scale reaches a window that has no snapshot of its own yet.
  runtime.sample(0, windowOf(800, 600, 2));
  expect(latest(runtime, "a")?.size).toEqual(size(480, 360, 2));
  expect(latest(runtime, "main")?.size).toEqual(size(800, 600, 2));
  expect(runtime.reads(1)).toBe(0);
  expect(runtime.errors).toEqual([]);
});

test("after its first snapshot a window's hooks follow its root only, and the main window's never see it", () => {
  const runtime = laneRealm();
  runtime.render([win("a", { content: [{ environment: "a" }] })], {
    mainEnvironment: true,
  });
  const mainRenders = runtime.api.seen.main?.length;
  runtime.sample(1, {
    ...windowOf(500, 400, 2),
    titlebar: { style: "transparent", height: 52, leading: 78 },
    // Revisions count per root: far ahead of the main root's.
    revision: 50,
  });
  expect(latest(runtime, "a")?.size).toEqual(size(500, 400, 2));
  expect(latest(runtime, "a")?.titlebar).toEqual({
    style: "transparent",
    height: 52,
    leading: 78,
  });
  expect(runtime.api.seen.main).toHaveLength(mainRenders ?? 0);
  expect(runtime.api.dimensions()).toEqual(size(800, 600, 1));
  // The main window changes; the window keeps its own numbers.
  runtime.sample(0, windowOf(1024, 768, 3));
  expect(latest(runtime, "main")?.size).toEqual(size(1024, 768, 3));
  expect(runtime.api.dimensions()).toEqual(size(1024, 768, 3));
  expect(latest(runtime, "a")?.size).toEqual(size(500, 400, 2));
  // The window's next revision applies; a main root revision beyond it changes
  // nothing in the window.
  const renders = runtime.api.seen.a?.length;
  runtime.sample(1, { ...windowOf(10, 10, 1), revision: 51 });
  runtime.sample(0, { revision: 52 });
  expect(latest(runtime, "a")?.size).toEqual(size(10, 10, 1));
  expect(runtime.api.seen.a).toHaveLength((renders ?? 0) + 1);
  expect(runtime.reads(1)).toBe(0);
});

test("a window holds its environment from the commit that opens it, before any hook in it reads it", () => {
  const runtime = laneRealm();
  runtime.render([win("a", { content: ["text"] })]);
  expect(runtime.api.windowEnvironments()).toBe(1);
  runtime.sample(1, windowOf(640, 480, 2));
  runtime.render([win("a", { content: ["text", { environment: "late" }] })]);
  expect(runtime.api.seen.late).toEqual([
    {
      size: size(640, 480, 2),
      titlebar: { style: "standard", height: 0, leading: 0 },
      key: true,
    },
  ]);
  expect(runtime.reads(1)).toBe(0);
});

test("closing a window drops its environment, and later snapshots of its root are ignored", () => {
  const runtime = laneRealm();
  runtime.render([win("a", { content: [{ environment: "a" }] })], {
    mainEnvironment: true,
  });
  runtime.sample(1, windowOf(500, 400, 2));
  expect(runtime.api.windowEnvironments()).toBe(1);
  runtime.render([], { mainEnvironment: true });
  expect(runtime.api.windowEnvironments()).toBe(0);
  const mainRenders = runtime.api.seen.main?.length;
  runtime.sample(1, windowOf(900, 900, 4));
  expect(runtime.api.windowEnvironments()).toBe(0);
  expect(runtime.api.seen.main).toHaveLength(mainRenders ?? 0);
  expect(runtime.api.dimensions()).toEqual(size(800, 600, 1));
  expect(runtime.errors).toEqual([]);
});

test("a long-open window keeps its environment while 40 others open and close, after the host cache forgot it", () => {
  const runtime = laneRealm();
  const long = win("long", { content: [{ environment: "long" }] });
  runtime.render([long]);
  const listeners = runtime.api.listeners();
  runtime.sample(1, windowOf(700, 500, 2));
  for (let cycle = 0; cycle < 40; cycle++) {
    const root = cycle + 2;
    const other = win(`w${root}`, { content: [{ environment: "other" }] });
    runtime.render([long, other]);
    expect(runtime.api.windowEnvironments()).toBe(2);
    runtime.sample(root, windowOf(100 + cycle, 100, 1));
    expect(latest(runtime, "other")?.size).toEqual(size(100 + cycle, 100, 1));
    runtime.render([long]);
  }
  // The host cache keeps 31 window roots, so it forgot root 1 long ago.
  expect(runtime.holds(1)).toBe(false);
  expect(runtime.api.windowEnvironments()).toBe(1);
  expect(runtime.api.listeners()).toBe(listeners);
  expect(latest(runtime, "long")?.size).toEqual(size(700, 500, 2));
  // With root 1 forgotten, the host passes an old revision on; the window ignores it.
  const renders = runtime.api.seen.long?.length;
  runtime.sample(1, { ...windowOf(1, 1, 1), revision: 1 });
  expect(runtime.api.seen.long).toHaveLength(renders ?? 0);
  // A later sample of the long-open window still reaches its hooks.
  runtime.sample(1, { ...windowOf(720, 520, 2), revision: 3 });
  expect(latest(runtime, "long")?.size).toEqual(size(720, 520, 2));
  // A hook mounted now reads that sample, not the declared size.
  runtime.render([
    win("long", {
      content: [{ environment: "long" }, { environment: "late" }],
    }),
  ]);
  expect(latest(runtime, "late")?.size).toEqual(size(720, 520, 2));
  expect(runtime.reads(1)).toBeLessThanOrEqual(1);
  expect(runtime.errors).toEqual([]);
});

test("useIsKeyWindow follows the window native made key, starting with the main one", () => {
  const runtime = laneRealm();
  const key = (name: string) => latest(runtime, name)?.key;
  const keys = (...names: string[]) => names.map(key);
  runtime.render([], { mainEnvironment: true });
  expect(key("main")).toBe(true);
  // A window is key from the render that opens it: native makes it key.
  const a = win("a", { content: [{ environment: "a" }] });
  runtime.render([a], { mainEnvironment: true });
  expect(runtime.api.seen.a?.map((entry) => entry.key)).toEqual([true]);
  expect(key("main")).toBe(false);
  runtime.event({ node: 0, kind: "window_key", priority: "discrete" });
  expect(keys("main", "a")).toEqual([true, false]);
  runtime.event({ node: 1, kind: "window_key", priority: "discrete" });
  expect(keys("main", "a")).toEqual([false, true]);
  // Of two windows opened in one commit, native opens the second last.
  const b = win("b", { content: [{ environment: "b" }] });
  const c = win("c", { content: [{ environment: "c" }] });
  runtime.render([a, b, c], { mainEnvironment: true });
  expect(keys("main", "a", "b", "c")).toEqual([false, false, false, true]);
  // When the key window closes, the one key before it is key again.
  runtime.render([a, b], { mainEnvironment: true });
  expect(keys("main", "a", "b")).toEqual([false, false, true]);
  runtime.event({ node: 0, kind: "window_key", priority: "discrete" });
  expect(keys("main", "a", "b")).toEqual([true, false, false]);
  // Closing a window that is not key changes nothing.
  runtime.render([a], { mainEnvironment: true });
  expect(keys("main", "a")).toEqual([true, false]);
  // A window that opens and closes again (as one native failed to open does) leaves
  // the key where it was.
  runtime.render([a, win("d", { content: [{ environment: "d" }] })], {
    mainEnvironment: true,
  });
  expect(keys("main", "a", "d")).toEqual([false, false, true]);
  runtime.render([a], { mainEnvironment: true });
  expect(keys("main", "a")).toEqual([true, false]);
  // A closed root's late window_key is ignored.
  runtime.event({ node: 3, kind: "window_key", priority: "discrete" });
  expect(keys("main", "a")).toEqual([true, false]);
  expect(runtime.errors).toEqual([]);
});

test("useIsKeyWindow rerenders only the windows whose answer changed", () => {
  const runtime = laneRealm();
  const a = win("a", { content: [{ environment: "a" }] });
  const b = win("b", { content: [{ environment: "b" }] });
  runtime.render([a, b], { mainEnvironment: true });
  const renders = () =>
    ["main", "a", "b"].map((name) => runtime.api.seen[name]?.length);
  const before = renders();
  runtime.event({ node: 1, kind: "window_key", priority: "discrete" });
  const [main, first, second] = before;
  expect(renders()).toEqual([main, (first ?? 0) + 1, (second ?? 0) + 1]);
  runtime.event({ node: 1, kind: "window_key", priority: "discrete" });
  expect(renders()).toEqual([main, (first ?? 0) + 1, (second ?? 0) + 1]);
});
