import { runInNewContext } from "node:vm";
import { expect } from "vitest";
import { textAfter } from "./batch-ops.test-helper.js";
import { isoToDays } from "./date-iso.js";
import { enUSLocale } from "./locale.test-helper.js";
import type {
  EnvironmentSnapshot,
  Event,
  Locale,
  Modifiers,
  Op,
} from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

/**
 * The DateCalendar and DatePicker app that date-calendar.test.ts and
 * date-picker.test.ts drive, its realm and readers of the native tree it builds.
 * Dev-only: nothing in the package entry reaches this file.
 */

// The real reconciler and emitter run in a bare realm with a settable clock, delayed
// timers held apart, and environment deliveries.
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

const bundle = await compile(source);

type Props = Record<string, unknown>;
interface Api {
  calendar(props: Props, mode?: string): void;
  picker(props: Props, mode?: string): void;
  accepting(props: Props): void;
}

/** One node of the native tree, as the batches built it. */
export interface Mirrored {
  kind: string;
  props: Props;
  children: number[];
  parent: number | null;
}

/** No modifier held. */
export const NONE: Modifiers = {
  control: false,
  alt: false,
  shift: false,
  platform: false,
  function: false,
};

/** The host's local time on `iso`, 09:30 unless given. */
export const local = (iso: string, hour = 9, minute = 30) => {
  const [year, month, day] = iso.split("-").map(Number);
  return new Date(
    year ?? 0,
    (month ?? 1) - 1,
    day ?? 1,
    hour,
    minute,
  ).getTime();
};

/**
 * The calendar app in a realm with `locale`, a clock at `now` (09:30 on 2026-11-17 by
 * default), delayed timers held apart and environment deliveries, mirroring every
 * batch into the native tree it builds.
 */
export function calendarRealm(
  locale: Locale = enUSLocale,
  now = local("2026-11-17"),
) {
  const clock = { now };
  const realm = createRealm(bundle, {
    environment: { locale },
    environmentService: true,
    caught: "errors",
    delayedTimers: true,
    settle: true,
    globals: {
      Date: runInNewContext(
        "(clock => class extends Date { constructor(...parts) { if (parts.length) super(...parts); else super(clock.now); } static now() { return clock.now; } })",
      )(clock),
    },
  });
  const api = realm.globals.api as Api;
  const batches = realm.batches;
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
    } else if (op.op === "text" || op.op === "append_text") {
      const { props } = node(op.id);
      props.raw = textAfter(op, String(props.raw));
    } else if (op.op === "append" || op.op === "insert") {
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
    errors: realm.errors,
    warnings: realm.warnings,
    timers: realm.timers,
    clock,
    render(kind: keyof Api, props: Props, mode?: string) {
      api[kind](props, mode);
      realm.drain();
      mirror();
    },
    event(event: Event) {
      realm.event(event);
      mirror();
    },
    /** Runs every delayed timer once, as if its deadline passed. */
    fire() {
      realm.fire();
      mirror();
    },
    /** A native environment delivery with the next revision. */
    publish(change: Partial<EnvironmentSnapshot> = {}) {
      realm.publish(change);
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
    /** The calendar's box: the parent of the View that has its focus ring round the grid. */
    box(): number {
      return node(node(runtime.grid()).parent ?? 0).parent ?? 0;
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
    keyUp(id: number, key: string) {
      runtime.event({
        node: id,
        kind: "key_up",
        key,
        modifiers: NONE,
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

/** A calendar app session and the native tree its batches built. */
export type CalendarRuntime = ReturnType<typeof calendarRealm>;

/** A mirrored node's accessibility declaration, empty when it has none. */
export function accessibility(entry: Mirrored): {
  role?: string;
  label?: string;
  state?: Record<string, unknown>;
} {
  const value = entry.props.accessibility;
  return typeof value === "object" && value !== null ? value : {};
}

/** The day number of `iso`, as the wire carries it. */
export const days = (iso: string) => isoToDays(iso, "Test");

/** The long date en-US speaks for `iso`, computed with the host's own Date. */
export function spoken(iso: string): string {
  const [year, month, day] = iso.split("-").map(Number);
  const date = new Date(Date.UTC(year ?? 0, (month ?? 1) - 1, day ?? 1));
  const weekday = enUSLocale.weekdays[date.getUTCDay()];
  const name = enUSLocale.months[(month ?? 1) - 1];
  return `${weekday}, ${name} ${day}, ${year}`;
}

/** The ISO date `offset` days after `iso`, by the host's own Date. */
export function shift(iso: string, offset: number): string {
  const [year, month, day] = iso.split("-").map(Number);
  const date = new Date(
    Date.UTC(year ?? 0, (month ?? 1) - 1, (day ?? 1) + offset),
  );
  return date.toISOString().slice(0, 10);
}

/** Expects the session reported no error and no warning. */
export function expectClean(runtime: CalendarRuntime) {
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
}

/** The header button labelled `label`. */
export function headerButton(runtime: CalendarRuntime, label: string): number {
  const [id] = runtime.find((entry) => accessibility(entry).label === label);
  if (id === undefined) throw new Error(`Missing ${label}`);
  return id;
}

/** The raw text of the month title. */
export function title(runtime: CalendarRuntime): string {
  const [header] = runtime.find(
    (entry) => accessibility(entry).role === "header",
  );
  const child = runtime.node(header ?? 0).children[0];
  return String(runtime.node(child ?? 0).props.raw);
}
