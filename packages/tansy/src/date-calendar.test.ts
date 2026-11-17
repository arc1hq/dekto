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
    /** The cell's visible text, read from its raw child. */
    text(id: number): string {
      const child = node(id).children[0];
      return String(child === undefined ? "" : node(child).props.raw);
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
  expect(runtime.node(selected).kind).toBe("text");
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
  // No in-month day is ever cell 41; focus rests there only when an app rejects the
  // grey day native pressed. Right still pages.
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
  // The app rejected the day: nothing changes and the focused node stays.
  expect(rejecting.batches).toHaveLength(settled);
  expect(rejecting.live(last)).toBe(true);
  expect(rejecting.label(last)).toBe(spoken("2026-11-07"));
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

test("header buttons page by a month with the day clamped and jump to today", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("accepting", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-01-31",
  });
  const button = (label: string) => {
    const [id] = runtime.find((entry) => accessibility(entry).label === label);
    if (id === undefined) throw new Error(`Missing ${label}`);
    return id;
  };
  runtime.press(button("Next month"));
  runtime.press(button("Next month"));
  runtime.press(button("Previous month"));
  runtime.press(button("Previous month"));
  runtime.press(button("Previous month"));
  runtime.press(button("Today"));
  expect(calls).toEqual([
    "2026-02-28",
    "2026-03-28",
    "2026-02-28",
    "2026-01-28",
    "2025-12-28",
    "2026-11-17",
  ]);
  expect(runtime.find((entry) => entry.props.raw === "Nov 2026")).toHaveLength(
    1,
  );
  // While a cell has focus, the focused node takes the new day.
  const focused = runtime.cell(spoken("2026-11-17"));
  runtime.focus(focused);
  runtime.press(button("Next month"));
  expect(runtime.label(focused)).toBe(spoken("2026-12-17"));
  expect(runtime.state(focused)).toEqual({ selected: true });
  expectClean(runtime);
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
  const look = (iso: string) => {
    const props = runtime.node(runtime.cell(spoken(iso))).props;
    return {
      style: props.style as Look | undefined,
      selected: props.selected_style as Look | undefined,
    };
  };
  // Light, a selected day that is not today: grey fill, the ordinary ink.
  runtime.render("calendar", { value: "2026-11-10" });
  expect(look("2026-11-10").style).toMatchObject({
    background: [220, 220, 220, 255],
    color: [34, 34, 34, 255],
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
    color: [230, 230, 230, 255],
  });
  expect(look("2026-11-10").selected).toEqual({
    background: [36, 88, 202, 255],
    color: [255, 255, 255, 255],
  });
  expectClean(runtime);
});

test("today refreshes at local midnight and on an environment delivery, with one timer while mounted", () => {
  const runtime = realm();
  runtime.render("calendar", { value: "2026-11-10" });
  const style = (iso: string) =>
    runtime.node(runtime.cell(spoken(iso))).props.style;
  const bold = (iso: string) =>
    (style(iso) as { font_weight?: string } | undefined)?.font_weight;
  expect(bold("2026-11-17")).toBe("bold");
  expect(bold("2026-11-18")).toBeUndefined();
  expect(runtime.timers.size).toBe(1);
  // The deadline is the next local midnight.
  const [armed] = [...runtime.timers.values()];
  expect(armed?.delay).toBe(local("2026-11-18", 0, 0) - local("2026-11-17"));
  runtime.clock.now = local("2026-11-18", 0, 0);
  runtime.fire();
  expect(bold("2026-11-17")).toBeUndefined();
  expect(bold("2026-11-18")).toBe("bold");
  expect(runtime.timers.size).toBe(1);
  // A time-zone change republishes an equal locale: today follows the clock.
  runtime.clock.now = local("2026-11-19", 1);
  const before = runtime.batches.length;
  runtime.publish();
  expect(runtime.batches).toHaveLength(before + 1);
  expect(bold("2026-11-19")).toBe("bold");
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
  const selected = runtime.node(runtime.cell(spoken("2026-11-17"))).props;
  expect(selected.style).toMatchObject({
    background: [220, 220, 220, 255],
    color: [41, 98, 217, 255],
  });
  expect(selected.selected_style).toEqual({
    background: [41, 98, 217, 255],
    color: [255, 255, 255, 255],
  });
  // Return while open, and a second press, keep it open.
  runtime.key(stepper, "enter");
  runtime.press(anchor);
  expect(runtime.batches).toHaveLength(settled + 1);
  // A press opens it again after Escape closed it, as a new layer.
  runtime.key(stepper, "escape");
  expect(layers()).toEqual([]);
  expect(runtime.timers.size).toBe(0);
  runtime.press(anchor);
  expect(layers()).toHaveLength(1);
  expect(layers()[0]).not.toBe(layer);
  expectClean(runtime);
});

test("a day click is one batch: the value request and the layer removal", () => {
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
  expect(opsOf(batch, "remove")).toEqual([
    { op: "remove", parent: 0, child: layer },
  ]);
  expect(calls).toEqual(["2026-11-24"]);
  expect(layers()).toEqual([]);
  // A click on the selected day closes with no request and no onChange.
  runtime.press(anchor);
  const again = runtime.batches.length;
  runtime.press(runtime.cell(spoken("2026-11-24")));
  expect(runtime.batches).toHaveLength(again + 1);
  expect(opsOf(runtime.batches.at(-1), "set_stepper_value")).toEqual([]);
  expect(calls).toEqual(["2026-11-24"]);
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
  // The app accepts the click: one batch updates its readout, requests the day
  // and removes the layer.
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
