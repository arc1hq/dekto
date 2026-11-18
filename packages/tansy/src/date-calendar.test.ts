import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import { isoToDays } from "./date-iso.js";
import type { Host } from "./host.js";
import { enUSLocale } from "./locale.test-helper.js";
import {
  type Batch,
  type EnvironmentSnapshot,
  type Event,
  type Locale,
  type Modifiers,
  type Op,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";

// The real reconciler and emitter run in a bare realm, as in date-picker.test.ts,
// with a settable clock, delayed timers held apart, and environment deliveries.
const source = `import React, {useState} from 'react';
import {createRoot, DateCalendar, DatePicker, Text, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
function Accepting({record, initial, component, ...rest}) {
  const [value, setValue] = useState(initial);
  return h(View, null,
    h(Text, null, value),
    h(component === 'picker' ? DatePicker : DateCalendar, {...rest, value,
      onChange: next => {record(next); setValue(next)}}));
}
globalThis.api = {
  calendar(props, mode) {
    root.render(mode === 'unmount' ? null : h(View, null, h(DateCalendar, props)));
  },
  picker(props, mode) {
    root.render(mode === 'unmount' ? null : h(View, null, h(DatePicker, props)));
  },
  accepting(props) { root.render(h(Accepting, props)) },
};`;

const bundle = await (async () => {
  const result = await build({
    stdin: {
      contents: source,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    define: hostDefines(false),
    plugins: hostPlugins(),
  });
  const code = result.outputFiles[0]?.text;
  if (!code) throw new Error("Missing test bundle");
  return code;
})();

type Props = Record<string, unknown>;
interface Api {
  calendar(props: Props, mode?: string): void;
  picker(props: Props, mode?: string): void;
  accepting(props: Props): void;
}

/** One node of the native tree, as the batches built it. */
interface Mirrored {
  kind: string;
  props: Props;
  children: number[];
  parent: number | null;
}

const NONE: Modifiers = {
  control: false,
  alt: false,
  shift: false,
  platform: false,
  function: false,
};

/** The host's local time on `iso`, 09:30 unless given. */
const local = (iso: string, hour = 9, minute = 30) => {
  const [year, month, day] = iso.split("-").map(Number);
  return new Date(
    year ?? 0,
    (month ?? 1) - 1,
    day ?? 1,
    hour,
    minute,
  ).getTime();
};

function realm(locale: Locale = enUSLocale, now = local("2026-11-17")) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  /** Timers with a positive delay; only `fire` runs them. */
  const timers = new Map<number, { callback: () => void; delay: number }>();
  let timer = 0;
  const clock = { now };
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let environment: EnvironmentSnapshot = {
    root: 0,
    revision: 0,
    color_scheme: null,
    titlebar: { style: "standard" as const, height: 0, leading: 0 },
    locale,
    window: { width: 800, height: 600, scale: 1, font_scale: 1 },
  };
  let deliver: ((snapshot: EnvironmentSnapshot) => void) | undefined;
  const host: Host = {
    startup: { environment, version: PROTOCOL_VERSION, roots: [0] },
    acknowledge() {},
    caught(error) {
      errors.push([error]);
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen(handlers) {
      receivers = handlers;
    },
  };
  const schedule = (callback: () => void, delay?: number) => {
    timer++;
    if (delay !== undefined && delay > 0)
      timers.set(timer, { callback, delay });
    else tasks.set(timer, callback);
    return timer;
  };
  const cancel = (id: number) => {
    tasks.delete(id);
    timers.delete(id);
  };
  const globals: Record<string, unknown> = {
    ...runInNewContext(
      "Object.fromEntries(Object.getOwnPropertyNames(globalThis).map(key => [key, globalThis[key]]))",
    ),
    Date: runInNewContext(
      "(clock => class extends Date { constructor(...parts) { if (parts.length) super(...parts); else super(clock.now); } static now() { return clock.now; } })",
    )(clock),
    __tansy: {
      ...host,
      getEnvironment: () => environment,
      listenEnvironment(callback: (snapshot: EnvironmentSnapshot) => void) {
        deliver = callback;
      },
    },
    console: {
      log() {},
      info() {},
      warn(...args: unknown[]) {
        warnings.push(args);
      },
      debug() {},
      error(...args: unknown[]) {
        errors.push(args);
      },
    },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: cancel,
    setInterval: schedule,
    clearInterval: cancel,
    setImmediate: schedule,
    clearImmediate: cancel,
    queueMicrotask: schedule,
  };
  globals.globalThis = globals;
  runInContext(bundle, createContext(globals));
  const api = globals.api as Api;
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  drain();
  const nodes = new Map<number, Mirrored>([
    [0, { kind: "root", props: {}, children: [], parent: null }],
  ]);
  let applied = 0;
  /** Replays every new batch the way core applies it. */
  function mirror() {
    for (; applied < batches.length; applied++)
      for (const op of batches[applied]?.ops ?? []) apply(op);
  }
  function node(id: number): Mirrored {
    const found = nodes.get(id);
    if (!found) throw new Error(`Missing node ${id}`);
    return found;
  }
  function apply(op: Op) {
    if (op.op === "create") {
      const [kind, value] = Object.entries(op.kind)[0] ?? ["", {}];
      nodes.set(op.id, {
        kind,
        props: typeof value === "object" ? { ...value } : { raw: value },
        children: [],
        parent: null,
      });
    } else if (op.op === "patch") {
      const target = node(op.id);
      for (const [key, change] of Object.entries(op.props)) {
        if (change === "reset") delete target.props[key];
        else if (
          typeof change === "object" &&
          change !== null &&
          "set" in change
        )
          target.props[key] = change.set;
      }
    } else if (op.op === "text") node(op.id).props.raw = op.text;
    else if (op.op === "append" || op.op === "insert") {
      const parent = node(op.parent);
      const at = op.op === "insert" ? parent.children.indexOf(op.before) : -1;
      if (at < 0) parent.children.push(op.child);
      else parent.children.splice(at, 0, op.child);
      node(op.child).parent = op.parent;
    } else if (op.op === "remove") {
      const parent = node(op.parent);
      parent.children.splice(parent.children.indexOf(op.child), 1);
      node(op.child).parent = null;
    } else if (op.op === "destroy") {
      // Destroy takes the whole detached subtree.
      const pending = [op.id];
      for (let id = pending.pop(); id !== undefined; id = pending.pop()) {
        pending.push(...(nodes.get(id)?.children ?? []));
        nodes.delete(id);
      }
    }
  }
  const runtime = {
    batches,
    errors,
    warnings,
    timers,
    clock,
    render(kind: keyof Api, props: Props, mode?: string) {
      api[kind](props, mode);
      drain();
      mirror();
    },
    event(event: Event) {
      receivers?.event(event);
      drain();
      mirror();
    },
    /** Runs every delayed timer once, as if its deadline passed. */
    fire() {
      const due = [...timers.entries()];
      timers.clear();
      for (const [, entry] of due) entry.callback();
      drain();
      mirror();
    },
    /** A native environment delivery with the next revision. */
    publish(change: Partial<EnvironmentSnapshot> = {}) {
      environment = {
        ...environment,
        ...change,
        revision: environment.revision + 1,
      };
      deliver?.(environment);
      drain();
      mirror();
    },
    node,
    live: (id: number) => nodes.has(id),
    /** The grid View: the node declaring role grid. */
    grid(): number {
      for (const [id, entry] of nodes)
        if (accessibility(entry).role === "grid") return id;
      throw new Error("Missing grid");
    },
    /** The 42 cell IDs in grid order. */
    cells(): number[] {
      return node(runtime.grid()).children;
    },
    /** The cell whose accessible label is `label`. */
    cell(label: string): number {
      const found = runtime
        .cells()
        .find((id) => accessibility(node(id)).label === label);
      if (found === undefined) throw new Error(`Missing cell ${label}`);
      return found;
    },
    /** A node's visible text, read from the raw node down its first children. */
    text(id: number): string {
      let entry = node(id);
      for (let child = entry.children[0]; child !== undefined; ) {
        entry = node(child);
        child = entry.children[0];
      }
      return String(entry.props.raw ?? "");
    },
    /** A cell's digits: the Text inside it. */
    digits(id: number): number {
      const [child] = node(id).children;
      if (child === undefined) throw new Error(`Missing digits of ${id}`);
      return child;
    },
    label: (id: number) => accessibility(node(id)).label,
    state: (id: number) => accessibility(node(id)).state,
    /** Every live node created as `kind` whose accessibility matches. */
    find(predicate: (entry: Mirrored) => boolean): number[] {
      return [...nodes.entries()]
        .filter(([, entry]) => predicate(entry))
        .map(([id]) => id);
    },
    focus(id: number) {
      runtime.event({ node: id, kind: "focus", priority: "discrete" });
    },
    blur(id: number) {
      runtime.event({ node: id, kind: "blur", priority: "discrete" });
    },
    press(id: number) {
      runtime.event({ node: id, kind: "press", priority: "discrete" });
    },
    key(id: number, key: string, modifiers: Partial<Modifiers> = {}) {
      runtime.event({
        node: id,
        kind: "key_down",
        key,
        modifiers: { ...NONE, ...modifiers },
        repeat: false,
        priority: "discrete",
      });
    },
    /** What native does for an arrow inside the grid: key, blur, focus, press. */
    arrow(from: number, key: string, to: number) {
      runtime.key(from, key);
      runtime.blur(from);
      runtime.focus(to);
      runtime.press(to);
    },
  };
  return runtime;
}

type Runtime = ReturnType<typeof realm>;

function accessibility(entry: Mirrored): {
  role?: string;
  label?: string;
  state?: Record<string, unknown>;
} {
  const value = entry.props.accessibility;
  return typeof value === "object" && value !== null ? value : {};
}

const days = (iso: string) => isoToDays(iso, "Test");

const opsOf = (batch: Batch | undefined, kind: Op["op"]) =>
  (batch?.ops ?? []).filter((op) => op.op === kind);

/** The long date en-US speaks for `iso`, computed with the host's own Date. */
function spoken(iso: string): string {
  const [year, month, day] = iso.split("-").map(Number);
  const date = new Date(Date.UTC(year ?? 0, (month ?? 1) - 1, day ?? 1));
  const weekday = enUSLocale.weekdays[date.getUTCDay()];
  const name = enUSLocale.months[(month ?? 1) - 1];
  return `${weekday}, ${name} ${day}, ${year}`;
}

/** The ISO date `offset` days after `iso`, by the host's own Date. */
function shift(iso: string, offset: number): string {
  const [year, month, day] = iso.split("-").map(Number);
  const date = new Date(
    Date.UTC(year ?? 0, (month ?? 1) - 1, (day ?? 1) + offset),
  );
  return date.toISOString().slice(0, 10);
}

function expectClean(runtime: Runtime) {
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
}

test("the month grid has 42 cells from the first weekday's start, for every first weekday", () => {
  // February 2024 starts on a Thursday and has 29 days.
  const starts = [
    "2024-01-28",
    "2024-01-29",
    "2024-01-30",
    "2024-01-31",
    "2024-02-01",
    "2024-01-26",
    "2024-01-27",
  ];
  for (const [index, start] of starts.entries()) {
    const first = index + 1;
    const runtime = realm({ ...enUSLocale, first_weekday: first });
    runtime.render("calendar", { value: "2024-02-15" });
    const cells = runtime.cells();
    expect(cells).toHaveLength(42);
    expect(cells.map(runtime.label)).toEqual(
      Array.from({ length: 42 }, (_, at) => spoken(shift(start, at))),
    );
    expect(cells.map(runtime.text)).toEqual(
      Array.from({ length: 42 }, (_, at) =>
        String(Number(shift(start, at).slice(8))),
      ),
    );
    // The leap day is there, and the leading days are January's.
    expect(runtime.label(runtime.cell(spoken("2024-02-29")))).toBeDefined();
    const lead = (start === "2024-02-01" ? 0 : 32 - Number(start.slice(8))) % 7;
    expect(
      cells
        .slice(0, lead)
        .every((id) => runtime.label(id)?.includes("January")),
    ).toBe(true);
    expect(runtime.label(cells[lead] ?? 0)).toBe(spoken("2024-02-01"));
    // The weekday row starts at the first weekday.
    const row = runtime.find(
      (entry) =>
        entry.kind === "view" &&
        accessibility(entry).label === undefined &&
        entry.children.length === 7,
    );
    const labels = runtime.node(row[0] ?? 0).children.map(runtime.text);
    expect(labels[0]).toBe(enUSLocale.weekdays_standalone_short[first - 1]);
    expect(labels).toHaveLength(7);
    expectClean(runtime);
  }
});

test("the grid declares role grid and an automatic seven-column focus group; the header names the month", () => {
  const runtime = realm();
  runtime.render("calendar", {
    value: "2026-11-17",
    accessibilityLabel: "Due",
  });
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.node(runtime.grid()).props).toMatchObject({
    focus_group: {
      orientation: "both",
      wrap: false,
      activation: "automatic",
      columns: 7,
    },
    accessibility: { role: "grid", label: "Due" },
  });
  const selected = runtime.cell(spoken("2026-11-17"));
  expect(runtime.node(selected).props).toMatchObject({
    focusable: true,
    press: true,
    accessibility: { role: "button", state: { selected: true } },
  });
  expect(runtime.node(selected).kind).toBe("view");
  // Its digits are one Text that takes presses too and publishes nothing.
  const digits = runtime.digits(selected);
  expect(runtime.node(selected).children).toEqual([digits]);
  expect(runtime.node(digits)).toMatchObject({
    kind: "text",
    props: { press: true, accessibility: { hidden: true } },
  });
  expect(runtime.node(digits).props).not.toHaveProperty("focusable");
  expect(runtime.text(selected)).toBe("17");
  // Unselected in-range cells declare no state at all.
  expect(runtime.state(runtime.cell(spoken("2026-11-18")))).toBeUndefined();
  // AppKit's header is the abbreviated standalone month; the spoken label is full.
  const header = runtime.find((entry) => entry.props.raw === "Nov 2026");
  expect(header).toHaveLength(1);
  const title = runtime.node(header[0] ?? 0).parent ?? 0;
  expect(accessibility(runtime.node(title))).toMatchObject({
    role: "header",
    label: "November 2026",
  });
  const buttons = runtime.find(
    (entry) =>
      accessibility(entry).role === "button" && entry.props.focusable !== true,
  );
  expect(buttons.map(runtime.label)).toEqual([
    "Previous month",
    "Today",
    "Next month",
  ]);
  expectClean(runtime);
});

test("an arrow onto an adjacent month's cell pages in one commit and the focused node survives", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-26",
  });
  const from = runtime.cell(spoken("2026-11-26"));
  const grey = runtime.cell(spoken("2026-12-03"));
  const kept = runtime.cell(spoken("2026-12-12"));
  runtime.focus(from);
  const before = runtime.batches.length;
  runtime.arrow(from, "down", grey);
  expect(runtime.batches).toHaveLength(before + 1);
  expect(calls).toEqual(["2026-12-03"]);
  const paging = runtime.batches.at(-1);
  // The focused cell and every day both months show keep their nodes.
  const destroyed = opsOf(paging, "destroy").map((op) =>
    op.op === "destroy" ? op.id : 0,
  );
  expect(destroyed).not.toContain(grey);
  expect(destroyed).not.toContain(kept);
  expect(destroyed).toContain(from);
  expect(runtime.live(grey)).toBe(true);
  expect(runtime.label(grey)).toBe(spoken("2026-12-03"));
  expect(runtime.state(grey)).toEqual({ selected: true });
  expect(runtime.cells()).toContain(grey);
  // December 2026 starts on a Tuesday: the grid opens on Sunday, November 29.
  expect(runtime.label(runtime.cells()[0] ?? 0)).toBe(spoken("2026-11-29"));
  expect(runtime.cells().indexOf(grey)).toBe(4);
  expect(runtime.find((entry) => entry.props.raw === "Dec 2026")).toHaveLength(
    1,
  );
  expectClean(runtime);
});

test("Up on the first row pages a week back in JS, and the focused node takes that day", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-03",
  });
  const focused = runtime.cell(spoken("2026-11-03"));
  runtime.focus(focused);
  const before = runtime.batches.length;
  // Native consumed Up past the grid's edge: only the key event arrives.
  runtime.key(focused, "up");
  expect(runtime.batches).toHaveLength(before + 1);
  expect(calls).toEqual(["2026-10-27"]);
  expect(runtime.live(focused)).toBe(true);
  expect(runtime.label(focused)).toBe(spoken("2026-10-27"));
  expect(runtime.state(focused)).toEqual({ selected: true });
  expect(runtime.text(focused)).toBe("27");
  // October 2026 starts on a Thursday: October 27 is cell 30 of the new grid.
  expect(runtime.cells().indexOf(focused)).toBe(30);
  expect(new Set(runtime.cells().map(runtime.label)).size).toBe(42);
  // The second Up is now inside the grid: native moves and presses, JS adds nothing.
  const pages = runtime.batches.length;
  runtime.key(focused, "up");
  expect(runtime.batches).toHaveLength(pages);
  const above = runtime.cell(spoken("2026-10-20"));
  runtime.blur(focused);
  runtime.focus(above);
  runtime.press(above);
  expect(calls).toEqual(["2026-10-27", "2026-10-20"]);
  expect(runtime.state(above)).toEqual({ selected: true });
  expect(runtime.state(focused)).toBeUndefined();
  // Native Down twice returns to November 3, whose node the swap keeps live.
  const back = runtime.cell(spoken("2026-11-03"));
  runtime.arrow(above, "down", focused);
  runtime.arrow(focused, "down", back);
  expect(calls.at(-1)).toBe("2026-11-03");
  expect(runtime.live(back)).toBe(true);
  expect(runtime.label(back)).toBe(spoken("2026-11-03"));
  expect(runtime.state(back)).toEqual({ selected: true });
  expectClean(runtime);
});

test("Down on the last row, Left on the first cell and Right on the last page by a week or a day", () => {
  // August 2026 starts on a Saturday, so its 30th and 31st sit on the sixth row.
  for (const [initial, key, expected] of [
    ["2026-08-30", "down", "2026-09-06"],
    ["2026-11-01", "left", "2026-10-31"],
  ] as const) {
    const runtime = realm();
    const calls: string[] = [];
    runtime.render("accepting", {
      record: (iso: string) => calls.push(iso),
      initial,
    });
    const focused = runtime.cell(spoken(initial));
    const index = runtime.cells().indexOf(focused);
    expect(key === "left" ? index === 0 : index >= 35).toBe(true);
    runtime.focus(focused);
    runtime.key(focused, key);
    expect(calls).toEqual([expected]);
    expect(runtime.label(focused)).toBe(spoken(expected));
    // Modified arrows are not grid keys natively, so JS leaves them alone too.
    runtime.key(focused, key === "down" ? "up" : key, { alt: true });
    runtime.key(focused, key === "down" ? "up" : key, { platform: true });
    expect(calls).toEqual([expected]);
    expectClean(runtime);
  }
  // No in-month day is ever cell 41. Right from it still pages; an app that rejects
  // that day shows the value's month with the focused node on the value (CAL-GREY).
  const rejecting = realm();
  const asked: string[] = [];
  rejecting.render("calendar", {
    value: "2026-10-10",
    onChange: (iso: string) => asked.push(iso),
  });
  const last = rejecting.cells()[41] ?? 0;
  expect(rejecting.label(last)).toBe(spoken("2026-11-07"));
  rejecting.focus(last);
  const settled = rejecting.batches.length;
  rejecting.key(last, "right");
  expect(asked).toEqual(["2026-11-08"]);
  expect(rejecting.batches).toHaveLength(settled + 1);
  expect(rejecting.live(last)).toBe(true);
  expect(rejecting.label(last)).toBe(spoken("2026-10-10"));
  expect(rejecting.state(last)).toEqual({ selected: true });
  expect(title(rejecting)).toBe("Oct 2026");
  expectClean(rejecting);
});

test("edge paging stops at the range: it clamps to the bound, or does nothing at it", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-03",
    minimumDate: "2026-11-01",
  });
  const focused = runtime.cell(spoken("2026-11-03"));
  runtime.focus(focused);
  runtime.key(focused, "up");
  expect(calls).toEqual(["2026-11-01"]);
  expect(runtime.label(focused)).toBe(spoken("2026-11-01"));
  const settled = runtime.batches.length;
  runtime.key(focused, "up");
  expect(calls).toEqual(["2026-11-01"]);
  expect(runtime.batches).toHaveLength(settled);
  expectClean(runtime);
});

test("dates outside the range are disabled, unfocusable and unpressable", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("calendar", {
    value: "2026-11-17",
    minimumDate: "2026-11-10",
    maximumDate: "2026-11-20",
    onChange: (iso: string) => calls.push(iso),
  });
  for (const iso of ["2026-11-09", "2026-11-21", "2026-11-01", "2026-12-01"]) {
    const id = runtime.cell(spoken(iso));
    // The wire omits false flags.
    expect(runtime.node(id).props).not.toHaveProperty("focusable");
    expect(runtime.node(id).props).not.toHaveProperty("press");
    expect(runtime.state(id)).toEqual({ disabled: true });
    // A queued press from before a range change has no handler.
    runtime.press(id);
  }
  for (const iso of ["2026-11-10", "2026-11-20"])
    expect(runtime.node(runtime.cell(spoken(iso))).props.focusable).toBe(true);
  expect(calls).toEqual([]);
  // A disabled calendar refuses everything, and dims.
  runtime.render("calendar", { value: "2026-11-17", disabled: true });
  expect(
    runtime.cells().every((id) => runtime.node(id).props.focusable !== true),
  ).toBe(true);
  expect(runtime.state(runtime.cell(spoken("2026-11-17")))).toEqual({
    selected: true,
    disabled: true,
  });
  expectClean(runtime);
});

test("automatic activation sets an uncontrolled value and calls onChange once per new day", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("calendar", {
    defaultValue: "2026-11-17",
    onChange: (iso: string) => calls.push(iso),
  });
  const from = runtime.cell(spoken("2026-11-17"));
  const to = runtime.cell(spoken("2026-11-18"));
  runtime.focus(from);
  const before = runtime.batches.length;
  runtime.arrow(from, "right", to);
  expect(runtime.batches).toHaveLength(before + 1);
  expect(calls).toEqual(["2026-11-18"]);
  expect(runtime.state(to)).toEqual({ selected: true });
  expect(runtime.state(from)).toBeUndefined();
  // A controlled calendar that rejects the pick keeps its selection and sends nothing.
  const rejecting = realm();
  const asked: string[] = [];
  rejecting.render("calendar", {
    value: "2026-11-17",
    onChange: (iso: string) => asked.push(iso),
  });
  const settled = rejecting.batches.length;
  rejecting.press(rejecting.cell(spoken("2026-11-19")));
  expect(asked).toEqual(["2026-11-19"]);
  expect(rejecting.batches).toHaveLength(settled);
  expectClean(runtime);
  expectClean(rejecting);
});

test("PageUp and PageDown are inert, Space keeps the value and Return does nothing", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("calendar", {
    value: "2026-11-17",
    onChange: (iso: string) => calls.push(iso),
  });
  const selected = runtime.cell(spoken("2026-11-17"));
  runtime.focus(selected);
  const before = runtime.batches.length;
  for (const key of ["page_up", "page_down", "home", "end"]) {
    runtime.key(selected, key);
    runtime.key(selected, key, { shift: true });
  }
  // Space presses the focused, selected cell on key-up: no new value.
  runtime.key(selected, "space");
  runtime.press(selected);
  // Return on a cell the app did not accept: native presses it; JS ignores that press.
  const other = runtime.cell(spoken("2026-11-19"));
  runtime.blur(selected);
  runtime.focus(other);
  runtime.key(other, "enter");
  runtime.press(other);
  expect(calls).toEqual([]);
  expect(runtime.batches).toHaveLength(before);
  // The Return guard lasts one press: a click afterwards picks.
  runtime.press(other);
  expect(calls).toEqual(["2026-11-19"]);
  expectClean(runtime);
});

/** The header button labelled `label`. */
function headerButton(runtime: Runtime, label: string): number {
  const [id] = runtime.find((entry) => accessibility(entry).label === label);
  if (id === undefined) throw new Error(`Missing ${label}`);
  return id;
}

/** The raw text of the month title. */
function title(runtime: Runtime): string {
  const [header] = runtime.find(
    (entry) => accessibility(entry).role === "header",
  );
  const child = runtime.node(header ?? 0).children[0];
  return String(runtime.node(child ?? 0).props.raw);
}

/**
 * Native's Tab entry into the grid (`group_entry`, focus.rs): the cell at the grid's
 * declared `focus_entry` position when it is focusable (v52), on Tab and Shift+Tab
 * alike; else the first focusable cell that declares `selected`, scanning forward
 * both ways; else the first focusable cell, or the last on Shift+Tab.
 */
function entry(runtime: Runtime, reverse = false): string | undefined {
  const cells = runtime.cells();
  const position = runtime.node(runtime.grid()).props.focus_entry;
  const declared = typeof position === "number" ? cells[position] : undefined;
  const stops = cells.filter((id) => runtime.node(id).props.focusable === true);
  const target =
    stops.find((id) => id === declared) ??
    stops.find((id) => runtime.state(id)?.selected === true) ??
    (reverse ? stops.at(-1) : stops[0]);
  return target === undefined ? undefined : runtime.label(target);
}

test("header buttons change only the shown month; the value and onChange stay (R6)", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-01-31",
  });
  const value = runtime.cell(spoken("2026-01-31"));
  const press = (label: string) => runtime.press(headerButton(runtime, label));
  const shown: string[] = [];
  for (const label of [
    "Next month",
    "Next month",
    "Previous month",
    "Previous month",
    "Previous month",
    "Today",
  ]) {
    press(label);
    shown.push(title(runtime));
  }
  expect(shown).toEqual([
    "Feb 2026",
    "Mar 2026",
    "Feb 2026",
    "Jan 2026",
    "Dec 2025",
    "Nov 2026",
  ]);
  expect(calls).toEqual([]);
  // The app's readout still holds the value. November does not show it, so no day
  // declares `selected` (v52): the grid names its first day as the Tab entry, which
  // has no fill or overlay.
  expect(
    runtime.find((entry) => entry.props.raw === "2026-01-31"),
  ).toHaveLength(1);
  expect(
    runtime.cells().filter((id) => runtime.state(id)?.selected === true),
  ).toEqual([]);
  const cells = runtime.cells();
  const declared =
    cells[Number(runtime.node(runtime.grid()).props.focus_entry)];
  expect(runtime.label(declared ?? 0)).toBe(spoken("2026-11-01"));
  expect(runtime.node(declared ?? 0).props.style).not.toHaveProperty(
    "background",
  );
  expect(runtime.node(declared ?? 0).props).not.toHaveProperty(
    "selected_style",
  );
  // Today in today's month does nothing.
  const before = runtime.batches.length;
  press("Today");
  expect(runtime.batches).toHaveLength(before);
  // Without focus in the grid no node moves: the value's cell left with January.
  expect(runtime.live(value)).toBe(false);
  expectClean(runtime);
});

test("a new value, a pick or a click on the shown selected day shows the value's month again", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-30",
  });
  runtime.press(headerButton(runtime, "Next month"));
  expect(title(runtime)).toBe("Dec 2026");
  // December's grid opens on November 29: the value shows there grey with its
  // grey fill, keeps `selected` and its accent overlay (v52), and the grid names
  // December 1 as the Tab entry (CAL-GREY).
  const shownValue = runtime.cell(spoken("2026-11-30"));
  expect(runtime.state(shownValue)).toEqual({ selected: true });
  expect(runtime.node(shownValue).props.style).toMatchObject({
    background: [220, 220, 220, 255],
  });
  expect(runtime.node(shownValue).props).toHaveProperty("selected_style");
  expect(runtime.state(runtime.cell(spoken("2026-12-01")))).toBeUndefined();
  expect(entry(runtime)).toBe(spoken("2026-12-01"));
  // Clicking it picks nothing new but shows November again.
  runtime.press(shownValue);
  expect(calls).toEqual([]);
  expect(title(runtime)).toBe("Nov 2026");
  // A pick in the shown month sets the value and keeps that month.
  runtime.press(headerButton(runtime, "Next month"));
  runtime.press(runtime.cell(spoken("2026-12-09")));
  expect(calls).toEqual(["2026-12-09"]);
  expect(title(runtime)).toBe("Dec 2026");
  expectClean(runtime);
  // An app value change resets the paged month to the value's.
  const controlled = realm();
  controlled.render("calendar", { value: "2026-11-10" });
  controlled.press(headerButton(controlled, "Previous month"));
  expect(title(controlled)).toBe("Oct 2026");
  controlled.render("calendar", { value: "2026-11-12" });
  expect(title(controlled)).toBe("Nov 2026");
  // The paged month is gone for good: the old value coming back keeps November.
  controlled.render("calendar", { value: "2026-11-10" });
  expect(title(controlled)).toBe("Nov 2026");
  expectClean(controlled);
});

test("while paged, the focused node takes the shown month's day with the value's day number", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-01-31",
  });
  const focused = runtime.cell(spoken("2026-01-31"));
  runtime.focus(focused);
  const press = (label: string) => runtime.press(headerButton(runtime, label));
  const destroyed: number[] = [];
  const at: string[] = [];
  for (const label of ["Next month", "Next month", "Previous month"]) {
    const before = runtime.batches.length;
    press(label);
    expect(runtime.batches).toHaveLength(before + 1);
    for (const op of opsOf(runtime.batches.at(-1), "destroy"))
      if (op.op === "destroy") destroyed.push(op.id);
    at.push(runtime.label(focused) ?? "");
    // Still an enabled, focusable cell of the grid, never the selection.
    expect(runtime.cells()).toContain(focused);
    expect(runtime.node(focused).props.focusable).toBe(true);
    expect(runtime.state(focused)).toBeUndefined();
  }
  // The day number is the value's, clamped to February's 28 days.
  expect(at).toEqual([
    spoken("2026-02-28"),
    spoken("2026-03-31"),
    spoken("2026-02-28"),
  ]);
  expect(destroyed).not.toContain(focused);
  // Back in the value's month the node is the value again.
  press("Previous month");
  expect(runtime.label(focused)).toBe(spoken("2026-01-31"));
  expect(runtime.state(focused)).toEqual({ selected: true });
  // The first arrow acts from the value, not from February 28 (C3-8): Right picks
  // February 1, and the node native moved to (March 1's) takes it.
  press("Next month");
  const right = runtime.cell(spoken("2026-03-01"));
  runtime.arrow(focused, "right", right);
  expect(calls).toEqual(["2026-02-01"]);
  expect(title(runtime)).toBe("Feb 2026");
  expect(runtime.label(right)).toBe(spoken("2026-02-01"));
  expect(runtime.state(right)).toEqual({ selected: true });
  // Edge paging keeps DP-8's swap: Up on February 1 pages a week back from it.
  runtime.key(right, "up");
  expect(calls).toEqual(["2026-02-01", "2026-01-25"]);
  expect(runtime.label(right)).toBe(spoken("2026-01-25"));
  expect(runtime.state(right)).toEqual({ selected: true });
  expectClean(runtime);
});

test("after header paging the first arrow moves from the value and shows its month (C3-8)", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-10",
  });
  const press = (label: string) => runtime.press(headerButton(runtime, label));
  const focused = runtime.cell(spoken("2026-11-10"));
  runtime.focus(focused);
  press("Next month");
  expect(runtime.label(focused)).toBe(spoken("2026-12-10"));
  // CUA-3's sequence: native moves focus to December 11 and presses it; the key
  // alone sends nothing, and the press sends one batch that picks November 11.
  const right = runtime.cell(spoken("2026-12-11"));
  const before = runtime.batches.length;
  runtime.key(focused, "right");
  expect(runtime.batches).toHaveLength(before);
  runtime.blur(focused);
  runtime.focus(right);
  runtime.press(right);
  expect(runtime.batches).toHaveLength(before + 1);
  expect(calls).toEqual(["2026-11-11"]);
  expect(title(runtime)).toBe("Nov 2026");
  // The node native focused is never destroyed: it is the new value.
  expect(runtime.live(right)).toBe(true);
  expect(runtime.cells()).toContain(right);
  expect(runtime.label(right)).toBe(spoken("2026-11-11"));
  expect(runtime.state(right)).toEqual({ selected: true });
  expect(runtime.node(right).props.focusable).toBe(true);
  // The next arrow is ordinary again: native's press picks the day it moved to.
  const after = runtime.cell(spoken("2026-11-12"));
  runtime.arrow(right, "right", after);
  expect(calls).toEqual(["2026-11-11", "2026-11-12"]);
  // Down, Left and, after Previous, Up act from the value too, a week or a day.
  let node = after;
  for (const [label, key, from, to, expected] of [
    ["Next month", "down", "2026-12-12", "2026-12-19", "2026-11-19"],
    ["Next month", "left", "2026-12-19", "2026-12-18", "2026-11-18"],
    ["Previous month", "up", "2026-10-18", "2026-10-11", "2026-11-11"],
  ] as const) {
    press(label);
    expect(runtime.label(node)).toBe(spoken(from));
    const target = runtime.cell(spoken(to));
    runtime.arrow(node, key, target);
    expect(calls.at(-1)).toBe(expected);
    expect(title(runtime)).toBe("Nov 2026");
    expect(runtime.label(target)).toBe(spoken(expected));
    node = target;
  }
  expectClean(runtime);
});

test("after header paging, a key native consumes moves from the value at once, and a later click picks the clicked day", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-25",
    maximumDate: "2026-12-20",
  });
  const press = (label: string) => runtime.press(headerButton(runtime, label));
  const focused = runtime.cell(spoken("2026-11-25"));
  runtime.focus(focused);
  press("Next month");
  // The stand-in is December 20, the maximum: native has no day to move Right to,
  // so it consumes the key and posts no press. JS moves from the value now.
  expect(runtime.label(focused)).toBe(spoken("2026-12-20"));
  runtime.key(focused, "right", { alt: true });
  expect(calls).toEqual([]);
  const before = runtime.batches.length;
  runtime.key(focused, "right");
  expect(runtime.batches).toHaveLength(before + 1);
  expect(calls).toEqual(["2026-11-26"]);
  expect(title(runtime)).toBe("Nov 2026");
  expect(runtime.label(focused)).toBe(spoken("2026-11-26"));
  // Nothing waits for a press: a click picks the day clicked.
  runtime.press(runtime.cell(spoken("2026-11-03")));
  expect(calls).toEqual(["2026-11-26", "2026-11-03"]);
  // Past the grid's edge native consumes the key too: Up on October's first row
  // pages a week back from the value, November 3, to October 27.
  press("Previous month");
  const first = runtime.cell(spoken("2026-10-03"));
  expect(runtime.cells().indexOf(first)).toBe(6);
  runtime.key(first, "up");
  expect(calls.at(-1)).toBe("2026-10-27");
  expect(title(runtime)).toBe("Oct 2026");
  expect(runtime.label(first)).toBe(spoken("2026-10-27"));
  expectClean(runtime);
});

test("after header paging, an app that rejects the day shows the value's month with the focused node on the value (CAL-GREY)", () => {
  const runtime = realm();
  const asked: string[] = [];
  runtime.render("calendar", {
    value: "2026-11-10",
    onChange: (iso: string) => asked.push(iso),
  });
  const press = (label: string) => runtime.press(headerButton(runtime, label));
  const focused = runtime.cell(spoken("2026-11-10"));
  runtime.focus(focused);
  press("Next month");
  press("Next month");
  expect(title(runtime)).toBe("Jan 2027");
  // January 11 is in no grid that shows November: the node native focused survives
  // by taking the value's day, in the one batch the press sends.
  const right = runtime.cell(spoken("2027-01-11"));
  const settled = runtime.batches.length;
  runtime.arrow(focused, "right", right);
  expect(asked).toEqual(["2026-11-11"]);
  expect(runtime.batches).toHaveLength(settled + 1);
  expect(title(runtime)).toBe("Nov 2026");
  expect(runtime.live(right)).toBe(true);
  expect(runtime.cells()).toContain(right);
  expect(runtime.label(right)).toBe(spoken("2026-11-10"));
  expect(runtime.state(right)).toEqual({ selected: true });
  expect(runtime.node(right).props.focusable).toBe(true);
  // The next arrow is ordinary: native's press asks for November 11 again.
  runtime.arrow(right, "right", runtime.cell(spoken("2026-11-11")));
  expect(asked).toEqual(["2026-11-11", "2026-11-11"]);
  // DP-FIX-6's example: January 31, Next shows the February 28 stand-in; Right
  // moves native focus to March 1, February's grey trailing day, and presses it.
  // The app refuses February 1: January returns with that node on January 31.
  const grey = realm();
  const asks: string[] = [];
  grey.render("calendar", {
    value: "2026-01-31",
    onChange: (iso: string) => asks.push(iso),
  });
  const held = grey.cell(spoken("2026-01-31"));
  grey.focus(held);
  grey.press(headerButton(grey, "Next month"));
  expect(grey.label(held)).toBe(spoken("2026-02-28"));
  const march = grey.cell(spoken("2026-03-01"));
  const quiet = grey.batches.length;
  grey.arrow(held, "right", march);
  expect(asks).toEqual(["2026-02-01"]);
  expect(grey.batches).toHaveLength(quiet + 1);
  expect(title(grey)).toBe("Jan 2026");
  expect(grey.label(march)).toBe(spoken("2026-01-31"));
  expect(grey.state(march)).toEqual({ selected: true });
  // An app that accepts the same day still sends one batch: its new value wins
  // in the same commit, as before.
  const accepting = realm();
  const calls: string[] = [];
  accepting.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-01-31",
  });
  const start = accepting.cell(spoken("2026-01-31"));
  accepting.focus(start);
  accepting.press(headerButton(accepting, "Next month"));
  const next = accepting.cell(spoken("2026-03-01"));
  const before = accepting.batches.length;
  accepting.arrow(start, "right", next);
  expect(calls).toEqual(["2026-02-01"]);
  expect(accepting.batches).toHaveLength(before + 1);
  expect(title(accepting)).toBe("Feb 2026");
  expect(accepting.label(next)).toBe(spoken("2026-02-01"));
  expect(accepting.state(next)).toEqual({ selected: true });
  expectClean(runtime);
  expectClean(grey);
  expectClean(accepting);
});

test("Tab and Shift+Tab into a paged grid land on the value in its month, else the shown month's first day in range, never a grey day (CAL-GREY)", () => {
  // CUA-5's sequence: the header is pressed while focus is elsewhere, so no node
  // moves, and Tab then enters the paged grid.
  const both = (runtime: Runtime) => [entry(runtime), entry(runtime, true)];
  // Only the value's cell declares `selected`, paged or not (v52).
  const selected = (runtime: Runtime) =>
    runtime
      .cells()
      .filter((id) => runtime.state(id)?.selected === true)
      .map(runtime.label);
  const runtime = realm();
  runtime.render("calendar", { defaultValue: "2026-11-10" });
  expect(both(runtime)).toEqual([spoken("2026-11-10"), spoken("2026-11-10")]);
  expect(runtime.node(runtime.grid()).props).not.toHaveProperty("focus_entry");
  runtime.press(headerButton(runtime, "Next month"));
  // December's first stop is grey November 29 and its last grey January 9; the grid
  // names December 1, the third cell, and no cell shows the value.
  expect(both(runtime)).toEqual([spoken("2026-12-01"), spoken("2026-12-01")]);
  expect(runtime.node(runtime.grid()).props.focus_entry).toBe(2);
  expect(selected(runtime)).toEqual([]);
  // Paged back to the value's month, the value again, and the grid's entry resets.
  runtime.press(headerButton(runtime, "Previous month"));
  expect(both(runtime)).toEqual([spoken("2026-11-10"), spoken("2026-11-10")]);
  expect(runtime.node(runtime.grid()).props).not.toHaveProperty("focus_entry");
  expect(selected(runtime)).toEqual([spoken("2026-11-10")]);
  // A value shown as a leading grey day (November 30 in December) or a trailing
  // one (January 2 in December) is not a target either.
  for (const [value, label] of [
    ["2026-11-30", "Next month"],
    ["2027-01-02", "Previous month"],
  ] as const) {
    const paged = realm();
    paged.render("calendar", { value });
    paged.press(headerButton(paged, label));
    expect(title(paged)).toBe("Dec 2026");
    expect(paged.cells().map(paged.label)).toContain(spoken(value));
    expect(both(paged)).toEqual([spoken("2026-12-01"), spoken("2026-12-01")]);
    expect(selected(paged)).toEqual([spoken(value)]);
    expectClean(paged);
  }
  // A minimum inside the shown month: its first day in range.
  const bounded = realm();
  bounded.render("calendar", {
    value: "2027-01-20",
    minimumDate: "2026-12-15",
  });
  bounded.press(headerButton(bounded, "Previous month"));
  expect(both(bounded)).toEqual([spoken("2026-12-15"), spoken("2026-12-15")]);
  expect(selected(bounded)).toEqual([]);
  // Paged while focused, then Tab out and back in: the same target, and the
  // first arrow from it still moves from the value (C3-8).
  const calls: string[] = [];
  const focused = realm();
  focused.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-10",
  });
  const held = focused.cell(spoken("2026-11-10"));
  focused.focus(held);
  focused.press(headerButton(focused, "Next month"));
  focused.blur(held);
  expect(both(focused)).toEqual([spoken("2026-12-01"), spoken("2026-12-01")]);
  const entered = focused.cell(spoken("2026-12-01"));
  focused.focus(entered);
  const right = focused.cell(spoken("2026-12-02"));
  focused.arrow(entered, "right", right);
  expect(calls).toEqual(["2026-11-11"]);
  expect(title(focused)).toBe("Nov 2026");
  expect(focused.label(right)).toBe(spoken("2026-11-11"));
  // The overlay, which focus never enters, keeps declaring only the value.
  const overlay = realm();
  overlay.render("picker", {
    value: "2026-11-30",
    calendarOverlay: true,
    accessibilityLabel: "Day",
  });
  const [field] = overlay.find((entry) => entry.kind === "stepper");
  overlay.key(field ?? 0, "enter");
  overlay.press(headerButton(overlay, "Next month"));
  expect(
    overlay
      .cells()
      .filter((id) => overlay.state(id)?.selected === true)
      .map(overlay.label),
  ).toEqual([spoken("2026-11-30")]);
  // Nor does it declare an entry: its value can be off the paged grid.
  expect(overlay.node(overlay.grid()).props).not.toHaveProperty("focus_entry");
  expectClean(runtime);
  expectClean(bounded);
  expectClean(focused);
  expectClean(overlay);
});

test("an app that refuses a day of another month shows the value's month with the focused node on the value (CAL-GREY)", () => {
  // Unpaged: Right from November 30 moves native focus to grey December 1 and
  // presses it; the app refuses, and the node native focused takes November 30.
  const runtime = realm();
  const asked: string[] = [];
  runtime.render("calendar", {
    value: "2026-11-30",
    onChange: (iso: string) => asked.push(iso),
  });
  const value = runtime.cell(spoken("2026-11-30"));
  runtime.focus(value);
  const grey = runtime.cell(spoken("2026-12-01"));
  const settled = runtime.batches.length;
  runtime.arrow(value, "right", grey);
  expect(asked).toEqual(["2026-12-01"]);
  expect(runtime.batches).toHaveLength(settled + 1);
  expect(title(runtime)).toBe("Nov 2026");
  expect(runtime.label(grey)).toBe(spoken("2026-11-30"));
  expect(runtime.state(grey)).toEqual({ selected: true });
  // A click on a grey day the app refuses does the same: native focuses the cell
  // it clicked, which then holds the value.
  const clicked = runtime.cell(spoken("2026-12-05"));
  runtime.blur(grey);
  runtime.focus(clicked);
  runtime.press(clicked);
  expect(asked).toEqual(["2026-12-01", "2026-12-05"]);
  expect(runtime.label(clicked)).toBe(spoken("2026-11-30"));
  expect(runtime.state(clicked)).toEqual({ selected: true });
  // A refused day of the value's month leaves focus where native put it and sends
  // nothing: that cell is never grey.
  const inMonth = runtime.cell(spoken("2026-11-12"));
  runtime.blur(clicked);
  runtime.focus(inMonth);
  const quiet = runtime.batches.length;
  runtime.press(inMonth);
  expect(asked.at(-1)).toBe("2026-11-12");
  expect(runtime.batches).toHaveLength(quiet);
  expect(runtime.label(inMonth)).toBe(spoken("2026-11-12"));
  // Accepted, the grey day pages in one batch and the clicked node is that day.
  const accepting = realm();
  const calls: string[] = [];
  accepting.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-30",
  });
  const day = accepting.cell(spoken("2026-12-05"));
  accepting.focus(day);
  const before = accepting.batches.length;
  accepting.press(day);
  expect(calls).toEqual(["2026-12-05"]);
  expect(accepting.batches).toHaveLength(before + 1);
  expect(title(accepting)).toBe("Dec 2026");
  expect(accepting.label(day)).toBe(spoken("2026-12-05"));
  expect(accepting.state(day)).toEqual({ selected: true });
  expectClean(runtime);
  expectClean(accepting);
});

test("a value the app sets while the grid holds focus takes the focused node, in the commit that shows it (CAL-GREY)", () => {
  const runtime = realm();
  runtime.render("calendar", { value: "2026-11-30" });
  const focused = runtime.cell(spoken("2026-11-30"));
  runtime.focus(focused);
  // December's grid shows November 30 grey; the ring follows the value instead.
  const before = runtime.batches.length;
  runtime.render("calendar", { value: "2026-12-15" });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(title(runtime)).toBe("Dec 2026");
  expect(runtime.live(focused)).toBe(true);
  expect(runtime.label(focused)).toBe(spoken("2026-12-15"));
  expect(runtime.state(focused)).toEqual({ selected: true });
  // And within the month.
  runtime.render("calendar", { value: "2026-12-03" });
  expect(runtime.label(focused)).toBe(spoken("2026-12-03"));
  // A native arrow's pick is already on the focused node: no node moves.
  const next = runtime.cell(spoken("2026-12-04"));
  runtime.arrow(focused, "right", next);
  runtime.render("calendar", { value: "2026-12-04" });
  const moved = runtime.batches.at(-1);
  expect(opsOf(moved, "insert")).toEqual([]);
  expect(runtime.label(next)).toBe(spoken("2026-12-04"));
  // With focus elsewhere the cells keep their keys.
  runtime.blur(next);
  const settled = runtime.batches.length;
  runtime.render("calendar", { value: "2026-12-20" });
  expect(runtime.batches).toHaveLength(settled + 1);
  expect(opsOf(runtime.batches.at(-1), "insert")).toEqual([]);
  expect(runtime.label(next)).toBe(spoken("2026-12-04"));
  expectClean(runtime);
});

test("after header paging, an arrow the range refuses shows the value's month with the focused node on the value (C4-6)", () => {
  // CUA-4's sequence: December 31 is the maximum; Previous, then Right. Native
  // moves focus from the November 30 stand-in to December 1, November's grey
  // trailing day, and presses it. The press sends one batch, asks nothing, and the
  // node native focused becomes the value in December.
  const runtime = realm();
  const asked: string[] = [];
  runtime.render("calendar", {
    value: "2026-12-31",
    maximumDate: "2026-12-31",
    onChange: (iso: string) => asked.push(iso),
  });
  const focused = runtime.cell(spoken("2026-12-31"));
  runtime.focus(focused);
  runtime.press(headerButton(runtime, "Previous month"));
  expect(runtime.label(focused)).toBe(spoken("2026-11-30"));
  const grey = runtime.cell(spoken("2026-12-01"));
  const ink = (id: number) => runtime.node(runtime.digits(id)).props.style;
  expect(ink(grey)).toMatchObject({ color: [189, 189, 189, 255] });
  const before = runtime.batches.length;
  runtime.key(focused, "right");
  expect(runtime.batches).toHaveLength(before);
  runtime.blur(focused);
  runtime.focus(grey);
  runtime.press(grey);
  expect(runtime.batches).toHaveLength(before + 1);
  expect(asked).toEqual([]);
  expect(title(runtime)).toBe("Dec 2026");
  expect(runtime.live(grey)).toBe(true);
  expect(runtime.cells()).toContain(grey);
  expect(runtime.label(grey)).toBe(spoken("2026-12-31"));
  expect(runtime.state(grey)).toEqual({ selected: true });
  expect(runtime.node(grey).props.focusable).toBe(true);
  expect(ink(grey)).toMatchObject({ color: [38, 38, 38, 255] });
  // The next arrow is ordinary: native's press picks the day it moved to.
  runtime.arrow(grey, "left", runtime.cell(spoken("2026-12-30")));
  expect(asked).toEqual(["2026-12-30"]);
  // The minimum refuses Left the same way after Next.
  const bounded = realm();
  const asks: string[] = [];
  bounded.render("calendar", {
    value: "2026-11-10",
    minimumDate: "2026-11-10",
    onChange: (iso: string) => asks.push(iso),
  });
  const held = bounded.cell(spoken("2026-11-10"));
  bounded.focus(held);
  bounded.press(headerButton(bounded, "Next month"));
  const left = bounded.cell(spoken("2026-12-09"));
  const quiet = bounded.batches.length;
  bounded.arrow(held, "left", left);
  expect(asks).toEqual([]);
  expect(bounded.batches).toHaveLength(quiet + 1);
  expect(title(bounded)).toBe("Nov 2026");
  expect(bounded.label(left)).toBe(spoken("2026-11-10"));
  expect(bounded.state(left)).toEqual({ selected: true });
  bounded.arrow(left, "right", bounded.cell(spoken("2026-11-11")));
  expect(asks).toEqual(["2026-11-11"]);
  // A key native consumes, Up past the grid's first row, is refused in JS at once
  // and does the same with the stand-in, December 3, which native kept focused.
  const edge = realm();
  const edgeAsks: string[] = [];
  edge.render("calendar", {
    value: "2026-11-03",
    minimumDate: "2026-11-03",
    onChange: (iso: string) => edgeAsks.push(iso),
  });
  const stand = edge.cell(spoken("2026-11-03"));
  edge.focus(stand);
  edge.press(headerButton(edge, "Next month"));
  expect(edge.label(stand)).toBe(spoken("2026-12-03"));
  expect(edge.cells().indexOf(stand)).toBe(4);
  const settled = edge.batches.length;
  edge.key(stand, "up");
  expect(edge.batches).toHaveLength(settled + 1);
  expect(edgeAsks).toEqual([]);
  expect(title(edge)).toBe("Nov 2026");
  expect(edge.label(stand)).toBe(spoken("2026-11-03"));
  expect(edge.state(stand)).toEqual({ selected: true });
  // Unpaged, a refused arrow still sends nothing.
  edge.key(stand, "up");
  expect(edge.batches).toHaveLength(settled + 1);
  // Nor does it move a node onto the value when focus is elsewhere, as after a
  // pick the app refused: Up past the first row from November 3 clamps to the
  // minimum, the value, and the cells keep their keys.
  const refusing = realm();
  refusing.render("calendar", {
    value: "2026-11-01",
    minimumDate: "2026-11-01",
  });
  const third = refusing.cell(spoken("2026-11-03"));
  refusing.focus(third);
  refusing.press(third);
  const still = refusing.batches.length;
  refusing.key(third, "up");
  expect(refusing.batches).toHaveLength(still);
  expect(refusing.label(third)).toBe(spoken("2026-11-03"));
  expectClean(runtime);
  expectClean(bounded);
  expectClean(edge);
  expectClean(refusing);
});

test("a click anywhere on a day's 18.5 × 18 tile picks it, the band between rows included (C3-9)", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-10",
  });
  // A click in the band hits the digits' tile, which presses like the cell, and
  // native focuses the cell, its nearest focusable ancestor.
  const cell = runtime.cell(spoken("2026-11-18"));
  const tile = runtime.digits(cell);
  runtime.focus(cell);
  runtime.press(tile);
  expect(calls).toEqual(["2026-11-18"]);
  expect(runtime.state(cell)).toEqual({ selected: true });
  // Out-of-range days take no press on either node.
  const limited = realm();
  limited.render("calendar", {
    value: "2026-11-10",
    minimumDate: "2026-11-05",
  });
  const early = limited.cell(spoken("2026-11-04"));
  expect(limited.node(limited.digits(early)).props).not.toHaveProperty("press");
  expect(limited.node(early).props).not.toHaveProperty("press");
  expectClean(runtime);
  expectClean(limited);
});

test("header paging stops at months with no day in range, and the focused day clamps into it", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-11-25",
    minimumDate: "2026-11-05",
    maximumDate: "2026-12-20",
  });
  const focused = runtime.cell(spoken("2026-11-25"));
  runtime.focus(focused);
  const press = (label: string) => runtime.press(headerButton(runtime, label));
  let before = runtime.batches.length;
  press("Previous month");
  expect(runtime.batches).toHaveLength(before);
  press("Next month");
  expect(title(runtime)).toBe("Dec 2026");
  // The 25th is past the maximum: the node holds December 20, enabled.
  expect(runtime.label(focused)).toBe(spoken("2026-12-20"));
  expect(runtime.node(focused).props.focusable).toBe(true);
  before = runtime.batches.length;
  press("Next month");
  // Today (2026-11-17) is in range: back to November, and the node to the value.
  expect(runtime.batches).toHaveLength(before);
  press("Today");
  expect(title(runtime)).toBe("Nov 2026");
  expect(runtime.label(focused)).toBe(spoken("2026-11-25"));
  // Today's month outside the range: Today does nothing.
  const late = realm();
  late.render("calendar", {
    value: "2027-02-10",
    minimumDate: "2027-01-01",
  });
  before = late.batches.length;
  late.press(headerButton(late, "Today"));
  expect(late.batches).toHaveLength(before);
  // At the ends of the whole range the arrows do nothing and never throw.
  for (const [value, label] of [
    ["9999-12-15", "Next month"],
    ["0001-01-15", "Previous month"],
  ] as const) {
    const edge = realm();
    edge.render("calendar", { value });
    const settled = edge.batches.length;
    edge.press(headerButton(edge, label));
    expect(edge.batches).toHaveLength(settled);
    expectClean(edge);
  }
  expect(calls).toEqual([]);
  expectClean(runtime);
});

test("header buttons never take focus: they declare none, and a press keeps the focused cell", () => {
  const runtime = realm();
  runtime.render("calendar", { defaultValue: "2026-11-10" });
  const buttons = ["Previous month", "Today", "Next month"].map((label) =>
    headerButton(runtime, label),
  );
  for (const id of buttons) {
    expect(runtime.node(id).kind).toBe("text");
    expect(runtime.node(id).props).toMatchObject({ press: true });
    expect(runtime.node(id).props.focusable).not.toBe(true);
  }
  // A press on an unfocusable target posts no blur or focus (docs/gpui.md
  // "Primary presses without a focus destination"), so only the press arrives;
  // the focused cell survives it, which keeps native emphasis in the grid.
  const focused = runtime.cell(spoken("2026-11-10"));
  runtime.focus(focused);
  for (const id of buttons) {
    runtime.press(id);
    expect(runtime.live(focused)).toBe(true);
    expect(runtime.cells()).toContain(focused);
    expect(runtime.node(focused).props.focusable).toBe(true);
  }
  // A disabled calendar's buttons have no press at all.
  runtime.render("calendar", { defaultValue: "2026-11-10", disabled: true });
  for (const id of buttons) expect(runtime.node(id).props.press).not.toBe(true);
  expectClean(runtime);
});

test("the box, header, weekday row, hairline and cells take NSDatePicker's measured look", () => {
  const runtime = realm();
  runtime.render("calendar", { value: "2026-11-10" });
  type Look = Record<string, unknown>;
  const style = (id: number) => runtime.node(id).props.style as Look;
  const grid = runtime.grid();
  const box = runtime.node(grid).parent ?? 0;
  const [header, weekdays, hairline, , bottom] = runtime.node(box).children;
  // Square 0.5 pt border ≈232 on white (N8), drawn as AppKit draws it inside its
  // 138.5 × 148 frame (C3-10): 0.5 pt in on the left, top and right, flush at the
  // bottom. The margins are the frame's rest, so the content stays at x 3 and y 1.
  expect(style(box)).toMatchObject({
    width: { points: 137.5 },
    height: { points: 147.5 },
    margin: [0.5, 0.5, 0, 0.5],
    border_width: 0.5,
    padding: [0, 2, 0, 2],
    border_color: [232, 232, 232, 255],
    background: [255, 255, 255, 255],
  });
  expect(style(box)).not.toHaveProperty("border_radius");
  // The heavier bottom edge: a 0.5 pt line ≈193 (the dim ink's 189) inside the
  // bottom border, the box's last child.
  expect(runtime.node(box).children).toHaveLength(5);
  expect(style(bottom ?? 0)).toMatchObject({
    position: "absolute",
    inset: ["auto", { points: 0 }, { points: 0 }, { points: 0 }],
    height: { points: 0.5 },
    background: [189, 189, 189, 255],
  });
  expect(runtime.node(bottom ?? 0).children).toEqual([]);
  // Header 21 pt over a 14.5 pt weekday row and a 1 pt hairline ≈230 at y 37 (N6,
  // CUA-3): the grid starts at 38.5 pt and its six rows end at 146.5, inside the
  // bottom border at 147.5.
  expect(style(header ?? 0)).toMatchObject({ height: { points: 21 } });
  expect(style(weekdays ?? 0)).toMatchObject({ height: { points: 14.5 } });
  expect(style(hairline ?? 0)).toMatchObject({
    height: { points: 1 },
    background: [230, 230, 230, 255],
  });
  expect(runtime.node(hairline ?? 0).children).toEqual([]);
  expect(style(grid)).toMatchObject({ height: { points: 108 } });
  // Grey triangles and a 9 pt dot (SF's ● at 9 pt is AppKit's 7 pt dot) (N8).
  const glyphs = ["Previous month", "Today", "Next month"].map((label) => {
    const id = headerButton(runtime, label);
    return [runtime.text(id), style(id).font_size, style(id).color];
  });
  expect(glyphs).toEqual([
    ["◀", 10, [127, 127, 127, 255]],
    ["●", 9, [127, 127, 127, 255]],
    ["▶", 10, [127, 127, 127, 255]],
  ]);
  // The title never wraps into the grid.
  const [title] = runtime.find(
    (entry) => accessibility(entry).role === "header",
  );
  expect(runtime.node(title ?? 0).props.number_of_lines).toBe(1);
  // The header spans x 3 to 136.75 and the hairline 3 to 135.5, as before.
  expect(style(header ?? 0)).toMatchObject({ margin: [0, -1.25, 0, 0] });
  expect(style(hairline ?? 0)).toMatchObject({ margin: [0.5, 0, 0.5, 0] });
  // Weekday names and day digits share right edges 18.5 pt apart (N7): a name's
  // box ends at 20.25 + 18.5 × column, as a digit's text does.
  for (const id of runtime.node(weekdays ?? 0).children) {
    expect(style(id)).toMatchObject({
      width: { points: 18.5 },
      margin: [0, 1.25, 0, -1.25],
      text_align: "end",
      color: [127, 127, 127, 255],
    });
    expect(runtime.node(id).props).toMatchObject({
      number_of_lines: 1,
      ellipsize_mode: "clip",
    });
  }
  // A cell is AppKit's 19 × 16 selected fill with radius 3, at x 3.5 + 18.5 ×
  // column and y 38.5 + 18 × row from the frame's edge. Its digits sit inside its
  // 1 pt border on an 18.5 × 18 tile from x 3.5 + 18.5 × column and y 36.5 + 18 ×
  // row to the fill's bottom: the tiles meet edge to edge, each row owning the
  // whole 2 pt band above it, and the last row's tile ends with its fill, 2 pt
  // short of the grid's end (C4-4). Their 14 pt line, 1 pt lower than the 16 pt
  // line the fill's top would hold, centres the digits where that line did, and
  // fills the tile's content box; it ends 2.25 pt inside the fill's right edge.
  for (const [index, id] of runtime.cells().entries()) {
    expect(style(id)).toMatchObject({
      width: { points: 19 },
      height: { points: 16 },
      border_radius: 3,
      inset: [
        { points: Math.floor(index / 7) * 18 },
        "auto",
        "auto",
        { points: 0.5 + (index % 7) * 18.5 },
      ],
      border_width: 1,
    });
    expect(style(id)).not.toHaveProperty("padding");
    expect(style(runtime.digits(id))).toMatchObject({
      position: "absolute",
      inset: [{ points: -3 }, "auto", "auto", { points: -1 }],
      width: { points: 18.5 },
      height: { points: 18 },
      padding: [4, 1.75, 0, 0],
      text_align: "end",
      font_size: 11,
      line_height: 14,
    });
  }
  // Day ink 38, adjacent-month ink 189 (AppKit's label and tertiary label).
  const ink = (iso: string) =>
    style(runtime.digits(runtime.cell(spoken(iso)))).color;
  expect(ink("2026-11-11")).toEqual([38, 38, 38, 255]);
  expect(ink("2026-12-01")).toEqual([189, 189, 189, 255]);
  /** The frame the box sits in, and where its content starts in that frame. */
  const frame = () => {
    const look = style(box);
    const [top, right, bottom, left] = look.margin as number[];
    const [, , , padding] = look.padding as number[];
    const [shift = 0] =
      (style(header ?? 0).margin as number[] | undefined) ?? [];
    const size = (key: string) => (look[key] as { points: number }).points;
    return {
      width: (left ?? 0) + size("width") + (right ?? 0),
      height: (top ?? 0) + size("height") + (bottom ?? 0),
      x: (left ?? 0) + 0.5 + (padding ?? 0),
      y: (top ?? 0) + 0.5 + shift,
    };
  };
  const light = frame();
  expect(light).toEqual({ width: 138.5, height: 148, x: 3, y: 1 });
  // Dark: background 41, border ≈56, arrows and weekday names 159, hairline ≈61,
  // day ink 223, adjacent-month ink and the bottom line 94. AppKit draws Dark's box
  // 1 pt inside the frame on every side, 273 × 292 px at 2× (CUA-4, C4-5): 0.5 pt
  // inside Light's on the left, top and right and 1 pt at the bottom, with the
  // content unmoved, so the frame and the content's start stay Light's.
  runtime.publish({ color_scheme: "dark" });
  expect(style(box)).toMatchObject({
    width: { points: 136.5 },
    height: { points: 146 },
    margin: [1, 1, 1, 1],
    padding: [0, 1.5, 0, 1.5],
    background: [41, 41, 41, 255],
    border_color: [56, 56, 56, 255],
  });
  expect(style(header ?? 0)).toMatchObject({
    height: { points: 21 },
    margin: [-0.5, -1.25, 0, 0],
  });
  expect(frame()).toEqual(light);
  expect(ink("2026-11-11")).toEqual([223, 223, 223, 255]);
  expect(ink("2026-12-01")).toEqual([94, 94, 94, 255]);
  expect(style(bottom ?? 0).background).toEqual([94, 94, 94, 255]);
  expect(style(hairline ?? 0).background).toEqual([61, 61, 61, 255]);
  expect(style(headerButton(runtime, "Today")).color).toEqual([
    159, 159, 159, 255,
  ]);
  // Back in Light the box is Light's again.
  runtime.publish({ color_scheme: "light" });
  expect(style(box)).toMatchObject({
    width: { points: 137.5 },
    height: { points: 147.5 },
    margin: [0.5, 0.5, 0, 0.5],
    padding: [0, 2, 0, 2],
  });
  expect(style(header ?? 0)).toMatchObject({ margin: [0, -1.25, 0, 0] });
  expectClean(runtime);
});

test("short weekday names too wide for the 18.5 pt column fall back to the very short ones", () => {
  const row = (runtime: Runtime) => {
    const [weekdays] = runtime
      .node(runtime.node(runtime.grid()).parent ?? 0)
      .children.slice(1);
    return runtime.node(weekdays ?? 0).children.map(runtime.text);
  };
  const chinese = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
  const narrow = ["日", "一", "二", "三", "四", "五", "六"];
  const wide = realm({
    ...enUSLocale,
    weekdays_standalone_short: chinese,
    weekdays_very_short: narrow,
  });
  wide.render("calendar", { value: "2026-11-10" });
  expect(row(wide)).toEqual(narrow);
  // One long Latin name is enough to switch the whole row.
  const long = realm({
    ...enUSLocale,
    weekdays_standalone_short: ["Kyakuro", "Mo", "Tu", "We", "Th", "Fr", "Sa"],
  });
  long.render("calendar", { value: "2026-11-10" });
  expect(row(long)).toEqual(enUSLocale.weekdays_very_short);
  // German "So." and single wide characters (Japanese "日") keep the short names.
  for (const names of [
    ["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."],
    ["日", "月", "火", "水", "木", "金", "土"],
  ]) {
    const kept = realm({ ...enUSLocale, weekdays_standalone_short: names });
    kept.render("calendar", { value: "2026-11-10" });
    expect(row(kept)).toEqual(names);
    expectClean(kept);
  }
  expectClean(wide);
  expectClean(long);
});

test("names and digits come from the locale", () => {
  const arabic = ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"];
  const runtime = realm({
    ...enUSLocale,
    first_weekday: 7,
    digits: arabic,
    long_date_pattern: "EEEE d MMMM y 'at' dd/MM ''",
    months_standalone: enUSLocale.months.map((name) => `${name}!`),
    months_standalone_abbreviated: enUSLocale.months.map(
      (name) => `${name.slice(0, 3)}.`,
    ),
    weekdays_standalone_short: ["Do", "Lu", "Ma", "Mi", "Jo", "Vi", "Sâ"],
  });
  runtime.render("calendar", { value: "2026-11-17" });
  const cell = runtime.cell("Tuesday ١٧ November ٢٠٢٦ at ١٧/١١ '");
  expect(runtime.text(cell)).toBe("١٧");
  expect(runtime.find((entry) => entry.props.raw === "Nov. ٢٠٢٦")).toHaveLength(
    1,
  );
  // The grid's default label and the header's spoken label keep the full name.
  expect(accessibility(runtime.node(runtime.grid())).label).toBe(
    "November! ٢٠٢٦",
  );
  // Saturday first: the weekday row starts with the locale's Saturday.
  const row = runtime.find(
    (entry) =>
      entry.kind === "view" &&
      accessibility(entry).label === undefined &&
      entry.children.length === 7,
  );
  expect(runtime.node(row[0] ?? 0).children.map(runtime.text)).toEqual([
    "Sâ",
    "Do",
    "Lu",
    "Ma",
    "Mi",
    "Jo",
    "Vi",
  ]);
  // first_weekday 7 is Saturday: the grid opens on Saturday, October 31.
  expect(runtime.text(runtime.cells()[0] ?? 0)).toBe("٣١");
  expectClean(runtime);
});

test("the selected day is grey with its own ink, and declares accent and white for native emphasis", () => {
  const runtime = realm();
  type Look = { background?: number[]; color?: number[] };
  // The fill is the cell's and the ink its digits'; each declares its own half of
  // the emphasis, which the cell owns natively (v49 overlays nested in a cell).
  const look = (iso: string) => {
    const cell = runtime.cell(spoken(iso));
    const fill = runtime.node(cell).props;
    const ink = runtime.node(runtime.digits(cell)).props;
    const style = {
      ...(fill.style as Look | undefined),
      ...(ink.style as Look | undefined),
    };
    const fillSelected = fill.selected_style as Look | undefined;
    const inkSelected = ink.selected_style as Look | undefined;
    expect(fillSelected === undefined).toBe(inkSelected === undefined);
    expect(fillSelected?.color).toBeUndefined();
    expect(inkSelected?.background).toBeUndefined();
    expect(fill.style).not.toHaveProperty("color");
    expect(ink.style).not.toHaveProperty("background");
    return {
      style,
      selected: fillSelected && { ...fillSelected, ...inkSelected },
    };
  };
  // Light, a selected day that is not today: grey fill, the ordinary ink.
  runtime.render("calendar", { value: "2026-11-10" });
  expect(look("2026-11-10").style).toMatchObject({
    background: [220, 220, 220, 255],
    color: [38, 38, 38, 255],
  });
  expect(look("2026-11-10").selected).toEqual({
    background: [41, 98, 217, 255],
    color: [255, 255, 255, 255],
  });
  // Unselected days declare neither the grey nor the overlay; today keeps accent ink.
  expect(look("2026-11-17").style?.background).toBeUndefined();
  expect(look("2026-11-17").style?.color).toEqual([41, 98, 217, 255]);
  expect(look("2026-11-17").selected).toBeUndefined();
  // Moving the value moves both declarations in one batch.
  const before = runtime.batches.length;
  runtime.render("calendar", { value: "2026-11-17" });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(look("2026-11-10").style?.background).toBeUndefined();
  expect(look("2026-11-10").selected).toBeUndefined();
  // Today selected: grey fill with accent ink (AppKit's unemphasized today).
  expect(look("2026-11-17").style).toMatchObject({
    background: [220, 220, 220, 255],
    color: [41, 98, 217, 255],
  });
  expect(look("2026-11-17").selected).toEqual({
    background: [41, 98, 217, 255],
    color: [255, 255, 255, 255],
  });
  // Dark: grey 70 with light ink, and the dark accent for emphasis.
  runtime.publish({ color_scheme: "dark" });
  runtime.render("calendar", { value: "2026-11-10" });
  expect(look("2026-11-10").style).toMatchObject({
    background: [70, 70, 70, 255],
    color: [223, 223, 223, 255],
  });
  expect(look("2026-11-10").selected).toEqual({
    background: [36, 88, 202, 255],
    color: [255, 255, 255, 255],
  });
  // Dark today: NSDatePicker's lighter today ink, not the selection accent (CUA-7).
  expect(look("2026-11-17").style?.color).toEqual([79, 158, 248, 255]);
  expectClean(runtime);
});

test("today refreshes at local midnight and on an environment delivery, with one timer while mounted", () => {
  const runtime = realm();
  runtime.render("calendar", { value: "2026-11-10" });
  const style = (iso: string) =>
    runtime.node(runtime.digits(runtime.cell(spoken(iso)))).props.style;
  // Today is the accent-inked day; AppKit draws it at the regular weight.
  const accent = [41, 98, 217, 255];
  const today = (iso: string) => {
    const look = style(iso) as { color?: number[]; font_weight?: string };
    expect(look.font_weight).toBeUndefined();
    return look.color?.join() === accent.join();
  };
  expect(today("2026-11-17")).toBe(true);
  expect(today("2026-11-18")).toBe(false);
  expect(runtime.timers.size).toBe(1);
  // The deadline is the next local midnight.
  const [armed] = [...runtime.timers.values()];
  expect(armed?.delay).toBe(local("2026-11-18", 0, 0) - local("2026-11-17"));
  runtime.clock.now = local("2026-11-18", 0, 0);
  runtime.fire();
  expect(today("2026-11-17")).toBe(false);
  expect(today("2026-11-18")).toBe(true);
  expect(runtime.timers.size).toBe(1);
  // A time-zone change republishes an equal locale: today follows the clock.
  runtime.clock.now = local("2026-11-19", 1);
  const before = runtime.batches.length;
  runtime.publish();
  expect(runtime.batches).toHaveLength(before + 1);
  expect(today("2026-11-19")).toBe(true);
  expect(runtime.timers.size).toBe(1);
  // A delivery on the same day re-arms and renders nothing.
  runtime.publish({
    window: { width: 640, height: 480, scale: 2, font_scale: 1 },
  });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.timers.size).toBe(1);
  runtime.render("calendar", {}, "unmount");
  expect(runtime.timers.size).toBe(0);
  runtime.publish();
  expectClean(runtime);
});

test("uncontrolled without defaultValue starts on today", () => {
  const runtime = realm();
  runtime.render("calendar", {});
  expect(runtime.state(runtime.cell(spoken("2026-11-17")))).toEqual({
    selected: true,
  });
  expectClean(runtime);
});

test("invalid dates, ranges, flags and modes throw TypeError before any batch", () => {
  const dates = "DateCalendar dates must be real YYYY-MM-DD days in 0001..9999";
  const other = "DateCalendar needs minimumDate <= maximumDate";
  for (const [props, message] of [
    [{ value: "2026-02-30" }, dates],
    [{ value: 20774 }, dates],
    [{ defaultValue: "soon" }, dates],
    [{ minimumDate: "2026-1-01" }, dates],
    [{ maximumDate: null }, dates],
    [{ minimumDate: "2026-02-02", maximumDate: "2026-02-01" }, other],
    [{ disabled: "yes" }, other],
    [{ value: "2026-01-01", defaultValue: "2026-01-02" }, other],
  ] as const) {
    const runtime = realm();
    runtime.render("calendar", props);
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors.flat())).toContain(`TypeError: ${message}`);
  }
});

/** The overlay field: its Stepper, its anchor View and its layer. */
function overlay(runtime: Runtime) {
  const [stepper] = runtime.find((entry) => entry.kind === "stepper");
  if (stepper === undefined) throw new Error("Missing field");
  const anchor = runtime.node(stepper).parent ?? 0;
  const layers = () =>
    runtime.find(
      (entry) => typeof entry.props.layer === "object" && entry.parent === 0,
    );
  return { stepper, anchor, layers };
}

test("the overlay opens on Return and on a press on the field, never on Alt or Cmd Down", () => {
  const runtime = realm();
  runtime.render("picker", {
    calendarOverlay: true,
    defaultValue: "2026-11-17",
    accessibilityLabel: "Due",
  });
  const { stepper, anchor, layers } = overlay(runtime);
  expect(runtime.node(stepper).props).toMatchObject({
    value: days("2026-11-17"),
    value_change: true,
    date: { arrows: true },
  });
  expect(runtime.node(stepper).props).not.toHaveProperty("default_value");
  expect(runtime.node(anchor).props).toMatchObject({
    press: true,
    accessibility: { role: "none" },
  });
  // No calendar while closed, so no "today" timer either.
  expect(runtime.timers.size).toBe(0);
  const settled = runtime.batches.length;
  runtime.focus(stepper);
  for (const modifiers of [{ alt: true }, { platform: true }])
    runtime.key(stepper, "down", modifiers);
  runtime.key(stepper, "enter", { shift: true });
  expect(runtime.batches).toHaveLength(settled);
  runtime.key(stepper, "enter");
  expect(runtime.batches).toHaveLength(settled + 1);
  const [layer] = layers();
  expect(runtime.node(layer ?? 0).props.layer).toEqual({
    popover: {
      anchor: { node: anchor },
      side: "bottom",
      align: "start",
      offset: 2,
      match_width: false,
      navigation: "none",
    },
  });
  expect(runtime.timers.size).toBe(1);
  // Focus never enters the overlay: its cells are not focusable.
  expect(
    runtime.cells().every((id) => runtime.node(id).props.focusable !== true),
  ).toBe(true);
  expect(runtime.state(runtime.cell(spoken("2026-11-17")))).toEqual({
    selected: true,
  });
  // Focus never enters the overlay's grid, so native never emphasizes it: the
  // selected day shows the grey form, with today's accent ink.
  const today = runtime.cell(spoken("2026-11-17"));
  const selected = runtime.node(today).props;
  const digits = runtime.node(runtime.digits(today)).props;
  expect(selected.style).toMatchObject({ background: [220, 220, 220, 255] });
  expect(digits.style).toMatchObject({ color: [41, 98, 217, 255] });
  expect(selected.selected_style).toEqual({ background: [41, 98, 217, 255] });
  expect(digits.selected_style).toEqual({ color: [255, 255, 255, 255] });
  // A second press keeps it open; Return toggles it, as AppKit's does (C3-6).
  runtime.press(anchor);
  expect(runtime.batches).toHaveLength(settled + 1);
  runtime.key(stepper, "enter");
  expect(layers()).toEqual([]);
  runtime.key(stepper, "enter");
  expect(layers()).toHaveLength(1);
  // A held Return repeats nothing.
  runtime.event({
    node: stepper,
    kind: "key_down",
    key: "enter",
    modifiers: NONE,
    repeat: true,
    priority: "discrete",
  });
  expect(layers()).toHaveLength(1);
  // A press opens it again after Escape closed it, as a new layer.
  runtime.key(stepper, "escape");
  expect(layers()).toEqual([]);
  expect(runtime.timers.size).toBe(0);
  runtime.press(anchor);
  expect(layers()).toHaveLength(1);
  expect(layers()[0]).not.toBe(layer);
  expectClean(runtime);
});

test("a day click sets the value in one batch and the overlay stays open (R5)", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("picker", {
    calendarOverlay: true,
    defaultValue: "2026-11-17",
    accessibilityLabel: "Due",
    onChange: (iso: string) => calls.push(iso),
  });
  const { stepper, anchor, layers } = overlay(runtime);
  runtime.focus(stepper);
  runtime.press(anchor);
  const [layer] = layers();
  const before = runtime.batches.length;
  runtime.press(runtime.cell(spoken("2026-11-24")));
  expect(runtime.batches).toHaveLength(before + 1);
  const batch = runtime.batches.at(-1);
  expect(opsOf(batch, "set_stepper_value")).toEqual([
    {
      op: "set_stepper_value",
      id: stepper,
      expected_revision: 0,
      value: days("2026-11-24"),
    },
  ]);
  expect(opsOf(batch, "remove")).toEqual([]);
  expect(calls).toEqual(["2026-11-24"]);
  expect(layers()).toEqual([layer]);
  expect(runtime.state(runtime.cell(spoken("2026-11-24")))).toEqual({
    selected: true,
  });
  // A click on the selected day sends nothing.
  const again = runtime.batches.length;
  runtime.press(runtime.cell(spoken("2026-11-24")));
  expect(runtime.batches).toHaveLength(again);
  // The header pages the overlay's month only: no request, still open.
  runtime.press(headerButton(runtime, "Next month"));
  expect(runtime.batches).toHaveLength(again + 1);
  expect(opsOf(runtime.batches.at(-1), "set_stepper_value")).toEqual([]);
  expect(title(runtime)).toBe("Dec 2026");
  expect(layers()).toEqual([layer]);
  // A field edit while paged shows the new value's month again.
  runtime.event({
    node: stepper,
    kind: "value_change",
    value: days("2026-11-25"),
    revision: 1,
    sync: false,
    priority: "discrete",
  });
  expect(title(runtime)).toBe("Nov 2026");
  runtime.event({
    node: stepper,
    kind: "value_change",
    value: days("2026-11-24"),
    revision: 2,
    sync: false,
    priority: "discrete",
  });
  expect(title(runtime)).toBe("Nov 2026");
  expect(calls).toEqual(["2026-11-24", "2026-11-25", "2026-11-24"]);
  // A click on a day's tile outside its fill picks it too (C3-9).
  runtime.press(runtime.digits(runtime.cell(spoken("2026-11-26"))));
  expect(calls.at(-1)).toBe("2026-11-26");
  expect(layers()).toEqual([layer]);
  // After a day click Return closes it, as AppKit's does (C3-6), and reopens it.
  runtime.key(stepper, "enter");
  expect(layers()).toEqual([]);
  runtime.key(stepper, "enter");
  expect(layers()).toHaveLength(1);
  // Escape still closes it.
  runtime.key(stepper, "escape");
  expect(layers()).toEqual([]);
  expectClean(runtime);
});

test("Escape, blur and native light dismiss close the overlay without changing the value", () => {
  for (const close of ["escape", "blur", "request_close"] as const) {
    const runtime = realm();
    const calls: string[] = [];
    runtime.render("accepting", {
      component: "picker",
      calendarOverlay: true,
      record: (iso: string) => calls.push(iso),
      initial: "2026-11-17",
      accessibilityLabel: "Due",
    });
    const { stepper, layers } = overlay(runtime);
    runtime.focus(stepper);
    runtime.key(stepper, "enter");
    const [layer] = layers();
    // While open, a native edit keeps its field meaning; the calendar follows it.
    runtime.event({
      node: stepper,
      kind: "value_change",
      value: days("2026-12-25"),
      revision: 1,
      sync: false,
      priority: "discrete",
    });
    expect(calls).toEqual(["2026-12-25"]);
    expect(runtime.state(runtime.cell(spoken("2026-12-25")))).toEqual({
      selected: true,
    });
    const before = runtime.batches.length;
    if (close === "escape") runtime.key(stepper, "escape");
    else if (close === "blur") runtime.blur(stepper);
    else
      runtime.event({
        node: layer ?? 0,
        kind: "request_close",
        priority: "discrete",
      });
    expect(runtime.batches).toHaveLength(before + 1);
    expect(opsOf(runtime.batches.at(-1), "set_stepper_value")).toEqual([]);
    expect(layers()).toEqual([]);
    expect(calls).toEqual(["2026-12-25"]);
    expectClean(runtime);
  }
});

test("a disabled overlay field never opens; calendarOverlay must be a boolean fixed at mount", () => {
  const runtime = realm();
  runtime.render("picker", {
    calendarOverlay: true,
    defaultValue: "2026-11-17",
    disabled: true,
    accessibilityLabel: "Due",
  });
  const { anchor, layers } = overlay(runtime);
  runtime.press(anchor);
  expect(layers()).toEqual([]);
  const message = "boolean disabled and calendarOverlay";
  for (const props of [{ calendarOverlay: "yes" }, { calendarOverlay: null }]) {
    const invalid = realm();
    invalid.render("picker", { ...props, accessibilityLabel: "Due" });
    expect(invalid.batches).toEqual([]);
    expect(String(invalid.errors.flat())).toContain(message);
  }
  const switched = realm();
  switched.render("picker", { defaultValue: "2026-11-17" });
  switched.render("picker", {
    defaultValue: "2026-11-17",
    calendarOverlay: true,
  });
  expect(String(switched.errors.flat())).toContain(message);
  expect(JSON.stringify(switched.batches)).not.toContain('"role":"none"');
});

test("golden date-picker-overlay", () => {
  const runtime = realm();
  runtime.render("accepting", {
    component: "picker",
    calendarOverlay: true,
    initial: "2026-11-17",
    minimumDate: "2026-01-01",
    maximumDate: "2026-12-31",
    accessibilityLabel: "Due",
    record() {},
  });
  const { stepper, anchor } = overlay(runtime);
  runtime.focus(stepper);
  runtime.press(anchor);
  // The app accepts the click: one batch updates its readout and requests the day;
  // the overlay stays open (R5) until the unmount removes it.
  runtime.press(runtime.cell(spoken("2026-11-24")));
  runtime.render("picker", {}, "unmount");
  const golden = {
    scenario: "date-picker-overlay",
    roots: [0],
    batches: runtime.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/date-picker-overlay.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
  expectClean(runtime);
});

test("golden date-calendar-edge-page", () => {
  const runtime = realm();
  runtime.render("accepting", {
    record() {},
    initial: "2026-11-03",
    accessibilityLabel: "Day",
  });
  const focused = runtime.cell(spoken("2026-11-03"));
  runtime.focus(focused);
  // Up past the top edge: JS pages a week back and the focused node moves to
  // October 27, which core replays as a remove and an insert.
  runtime.key(focused, "up");
  runtime.arrow(focused, "right", runtime.cell(spoken("2026-10-28")));
  const golden = {
    scenario: "date-calendar-edge-page",
    roots: [0],
    batches: runtime.batches,
  };
  expect(opsOf(runtime.batches[1], "insert").length).toBeGreaterThan(0);
  const path = new URL(
    "../../../fixtures/reconciler/date-calendar-edge-page.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
  expectClean(runtime);
});
