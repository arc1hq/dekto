import { runInNewContext } from "node:vm";
import { expect, test } from "vitest";
import { opsOf } from "./batch-ops.test-helper.js";
import { drawnIn } from "./batch-styles.test-helper.js";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import { contrast } from "./contrast.test-helper.js";
import {
  type CalendarRuntime,
  calendarRealm,
  days,
  expectClean,
  headerButton,
  NONE,
  spoken,
  title,
} from "./date-calendar.test-helper.js";
import { FIRST_DAY, LAST_DAY } from "./date-iso.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { DateMode, Event, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// The real reconciler and emitter run in a bare realm, as in stepper.test.ts, so
// these tests see exactly the batches native would receive.
const source = `import React, {useState} from 'react';
import {createRoot, DatePicker, Text, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
function Readout({record, initial, ...rest}) {
  const [value, setValue] = useState(initial);
  return h(View, null,
    h(Text, null, value),
    h(DatePicker, {...rest, value, accessibilityLabel: 'Due',
      onChange: next => {record(next); setValue(next)}}));
}
globalThis.api = {
  picker(props, mode) {
    root.render(mode === 'unmount' ? null : h(View, null, h(DatePicker, props)));
  },
  readout(props) { root.render(h(Readout, props)) },
};`;

const bundle = await compile(source);

type Props = Record<string, unknown>;
interface Api {
  picker(props: Props, mode?: string): void;
  readout(props: Props): void;
}

/** The realm's clock reads 2026-11-17 09:30 local for `new Date()`. */
const TODAY = "2026-11-17";

function realm() {
  const realm = createRealm(bundle, {
    environmentService: true,
    caught: "errors",
    settle: true,
    globals: {
      // A fixed "now", so the uncontrolled default is deterministic.
      Date: runInNewContext(
        "(class extends Date { constructor(...parts) { if (parts.length) super(...parts); else super(2026, 10, 17, 9, 30); } })",
      ),
    },
  });
  const api = realm.globals.api as Api;
  const creates = () =>
    realm.batches
      .flatMap((batch) => batch.ops)
      .filter(
        (op): op is Extract<Op, { op: "create" }> =>
          op.op === "create" && "stepper" in op.kind,
      );
  const runtime = {
    batches: realm.batches,
    errors: realm.errors,
    warnings: realm.warnings,
    render(kind: keyof Api, props: Props, mode?: string) {
      api[kind](props, mode);
      realm.drain();
    },
    event(event: Event) {
      realm.event(event);
    },
    /** The latest date field created. */
    id(): number {
      const op = creates().at(-1);
      if (!op) throw new Error("Missing date field");
      return op.id;
    },
    created(): Props {
      const op = creates().at(-1);
      if (!op?.kind.stepper) throw new Error("Missing date field");
      return { ...op.kind.stepper };
    },
    /** A native snapshot on the field's value channel. */
    value(iso: string, revision: number, sync = false) {
      runtime.event({
        node: runtime.id(),
        kind: "value_change",
        value: days(iso),
        revision,
        sync,
        priority: "discrete",
      });
    },
    requests(): Extract<Op, { op: "set_stepper_value" }>[] {
      return realm.batches
        .flatMap((batch) => batch.ops)
        .filter(
          (op): op is Extract<Op, { op: "set_stepper_value" }> =>
            op.op === "set_stepper_value",
        );
    },
  };
  return runtime;
}

const LABEL = { accessibilityLabel: "Due" };

test("DatePicker mounts one date-mode Stepper with epoch-day bounds and value", () => {
  const runtime = realm();
  runtime.render("picker", {
    ...LABEL,
    value: "2026-11-17",
    minimumDate: "2026-01-01",
    maximumDate: "2026-12-31",
    onChange() {},
  });
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.created()).toEqual({
    date: { arrows: true },
    min: days("2026-01-01"),
    max: days("2026-12-31"),
    value: 20774,
    disabled: false,
    value_change: true,
    focusable: true,
    accessibility: { label: "Due" },
  });
  expect(days("2026-11-17")).toBe(20774);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("display field drops the arrows; no bounds means the whole range", () => {
  const runtime = realm();
  runtime.render("picker", {
    ...LABEL,
    display: "field",
    defaultValue: "0001-01-01",
  });
  expect(runtime.created()).toEqual({
    date: { arrows: false },
    min: FIRST_DAY,
    max: LAST_DAY,
    default_value: FIRST_DAY,
    disabled: false,
    value_change: false,
    focusable: true,
    accessibility: { label: "Due" },
  });
  const stepper = realm();
  stepper.render("picker", { ...LABEL, display: "stepper" });
  expect(stepper.created()).toMatchObject({ date: { arrows: true } });
});

test("disabled, accessibility, focus and text style props reach the native leaf", () => {
  const runtime = realm();
  runtime.render("picker", {
    "aria-label": "Start",
    accessibilityHint: "First day of the trip",
    defaultValue: "2026-05-01",
    disabled: true,
    style: { fontSize: 11, width: 90 },
    hidden: false,
  });
  expect(runtime.created()).toMatchObject({
    disabled: true,
    focusable: false,
    accessibility: { label: "Start", hint: "First day of the trip" },
    style: { font_size: 11, width: { points: 90 } },
  });
  // DP-5 publishes DateInput natively; JS declares no role.
  expect(JSON.stringify(runtime.created())).not.toContain("role");
  expect(runtime.errors).toEqual([]);
});

test("uncontrolled without defaultValue starts today, fixed at mount", () => {
  const runtime = realm();
  const calls: string[] = [];
  const props = { ...LABEL, onChange: (iso: string) => calls.push(iso) };
  runtime.render("picker", props);
  expect(runtime.created()).toMatchObject({ default_value: days(TODAY) });
  expect(runtime.created()).not.toHaveProperty("value");
  // Today is read once: a later render declares the same default and sends nothing.
  runtime.render("picker", props);
  expect(runtime.batches).toHaveLength(1);
  // Out of range, today clamps natively as any default does.
  const ranged = realm();
  ranged.render("picker", { ...LABEL, maximumDate: "2020-01-01" });
  expect(ranged.created()).toMatchObject({
    max: days("2020-01-01"),
    default_value: days(TODAY),
  });
});

test("uncontrolled DatePicker reports native changes as ISO and never requests", () => {
  const runtime = realm();
  const calls: string[] = [];
  const props = {
    ...LABEL,
    defaultValue: "2026-11-17",
    onChange: (iso: string) => calls.push(iso),
  };
  runtime.render("picker", props);
  expect(runtime.created()).toMatchObject({ default_value: 20774 });
  runtime.value("2026-12-01", 1);
  runtime.value("0099-01-31", 2);
  runtime.value("2026-11-18", 3, true);
  expect(calls).toEqual(["2026-12-01", "0099-01-31"]);
  expect(runtime.requests()).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

test("controlled DatePicker reasserts a rejected edit and calls onChange only for native changes", () => {
  const runtime = realm();
  const calls: string[] = [];
  // No state update: the app rejects every native edit.
  const props = {
    ...LABEL,
    value: "2026-11-17",
    onChange: (iso: string) => calls.push(iso),
  };
  runtime.render("picker", props);
  runtime.value("2026-11-18", 1);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "set_stepper_value",
      id: runtime.id(),
      expected_revision: 1,
      value: 20774,
    },
  ]);
  // The ack restores the app's value: an echo calls nothing and sends nothing.
  runtime.value("2026-11-17", 2, true);
  runtime.render("picker", props);
  expect(runtime.batches).toHaveLength(2);
  // The app's own change is a request; its reply is sync and calls nothing.
  runtime.render("picker", { ...props, value: "2027-01-05" });
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "set_stepper_value",
      id: runtime.id(),
      expected_revision: 2,
      value: days("2027-01-05"),
    },
  ]);
  runtime.value("2027-01-05", 3, true);
  expect(calls).toEqual(["2026-11-18"]);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("an accepted edit commits the readout in one batch with no request", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("readout", {
    record: (iso: string) => calls.push(iso),
    initial: "2026-02-28",
  });
  const text = runtime.batches[0]?.ops.find(
    (op) => op.op === "create" && op.kind.raw === "2026-02-28",
  );
  if (text?.op !== "create") throw new Error("Missing readout text");
  runtime.value("2026-03-01", 1);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "text", id: text.id, text: "2026-03-01" },
  ]);
  expect(runtime.batches).toHaveLength(2);
  expect(calls).toEqual(["2026-03-01"]);
  expect(runtime.errors).toEqual([]);
});

test("a range and value change share one batch: patch first, request after", () => {
  const runtime = realm();
  const props = { ...LABEL, value: "2026-06-15", maximumDate: "2026-12-31" };
  runtime.render("picker", props);
  runtime.render("picker", {
    ...props,
    value: "2027-06-15",
    maximumDate: "2027-12-31",
  });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: runtime.id(),
      props: { max: { set: days("2027-12-31") } },
    },
    {
      op: "set_stepper_value",
      id: runtime.id(),
      expected_revision: 0,
      value: days("2027-06-15"),
    },
  ]);
});

test("a controlled date outside the range clamps natively and its echo sends nothing", () => {
  const runtime = realm();
  const range = { minimumDate: "2026-01-01", maximumDate: "2026-12-31" };
  runtime.render("picker", { ...LABEL, ...range, value: "2030-01-01" });
  expect(runtime.created()).toMatchObject({ value: days("2030-01-01") });
  // Native holds the clamped day; JS clamps the same way, so nothing is owed.
  runtime.render("picker", { ...LABEL, ...range, value: "2026-12-31" });
  runtime.render("picker", { ...LABEL, ...range, value: "2031-05-05" });
  expect(runtime.batches).toHaveLength(1);
  // Below the range clamps to another day: the request carries the app's date.
  runtime.render("picker", { ...LABEL, ...range, value: "1999-01-01" });
  expect(runtime.requests()).toEqual([
    {
      op: "set_stepper_value",
      id: runtime.id(),
      expected_revision: 0,
      value: days("1999-01-01"),
    },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("display is fixed at mount: a change throws instead of being dropped", () => {
  const runtime = realm();
  runtime.render("picker", { ...LABEL, defaultValue: "2026-01-01" });
  runtime.render("picker", {
    ...LABEL,
    defaultValue: "2026-01-01",
    display: "field",
  });
  expect(String(runtime.errors.flat())).toContain(
    'a fixed display "stepper" or "field"',
  );
  for (const op of runtime.batches.flatMap((batch) => batch.ops))
    expect(JSON.stringify(op)).not.toContain('"arrows":false');
});

/**
 * A DatePicker change for every field of the wire's date config; tsc asks for one when
 * `DateMode` gains a field. Core accepts a patch of the config, and the emitter sends
 * none because no component changes one on a mounted field.
 */
const DATE_CHANGES = {
  arrows: { from: { display: "stepper" }, to: { display: "field" } },
} satisfies { readonly [Field in keyof DateMode]-?: unknown };

test.for(Object.entries(DATE_CHANGES))(
  "a new date config (%s) throws on a mounted field and needs a new key, which mounts another",
  ([, { from, to }]) => {
    const runtime = realm();
    runtime.render("picker", { ...LABEL, ...from, key: "before" });
    const before = runtime.id();
    const held = runtime.created().date;
    // Without a new key the change throws, so the mounted field never sees it.
    const kept = realm();
    kept.render("picker", { ...LABEL, ...from });
    kept.render("picker", { ...LABEL, ...to });
    expect(String(kept.errors.flat())).toContain("DatePicker needs");
    expect(
      kept.batches
        .flatMap((batch) => batch.ops)
        .filter((op) => op.op === "create" || op.op === "patch")
        .filter((op) => JSON.stringify(op).includes('"date"')),
    ).toHaveLength(1);
    runtime.render("picker", { ...LABEL, ...to, key: "after" });
    expect(runtime.id()).not.toBe(before);
    expect(runtime.created().date).not.toEqual(held);
    const ops = runtime.batches.flatMap((batch) => batch.ops);
    expect(ops).toContainEqual({ op: "destroy", id: before });
    expect(ops.filter((op) => op.op === "patch")).toEqual([]);
    expect(runtime.errors).toEqual([]);
  },
);

test("invalid dates, ranges, modes, displays and flags throw TypeError before any batch", () => {
  const dates = "DatePicker dates must be real YYYY-MM-DD days in 0001..9999";
  const other = "DatePicker needs minimumDate <= maximumDate";
  for (const [props, message] of [
    [{ value: "2026-02-30" }, dates],
    [{ value: "2026-2-03" }, dates],
    [{ value: "0000-01-01" }, dates],
    [{ value: "10000-01-01" }, dates],
    [{ value: 20774 }, dates],
    [{ value: null }, dates],
    [{ defaultValue: "2026-13-01" }, dates],
    [{ defaultValue: new Date() }, dates],
    [{ defaultValue: null }, dates],
    [{ minimumDate: null }, dates],
    [{ value: "2026-01-01", defaultValue: "soon" }, dates],
    [{ minimumDate: "2026-01-32" }, dates],
    [{ maximumDate: "" }, dates],
    [{ minimumDate: "2026-02-02", maximumDate: "2026-02-01" }, other],
    [{ mode: "time" }, other],
    [{ mode: "datetime" }, other],
    [{ display: "calendar" }, other],
    [{ display: null }, other],
    [{ disabled: "yes" }, other],
    [{ disabled: null }, other],
  ] as const) {
    const runtime = realm();
    runtime.render("picker", { ...LABEL, ...props });
    expect(runtime.batches).toEqual([]);
    // The realm's own TypeError, named in its string form.
    expect(String(runtime.errors.flat())).toContain(`TypeError: ${message}`);
  }
  // Equal bounds and the range ends are valid.
  const runtime = realm();
  runtime.render("picker", {
    ...LABEL,
    minimumDate: "9999-12-31",
    maximumDate: "9999-12-31",
    value: "9999-12-31",
  });
  expect(runtime.created()).toMatchObject({
    min: LAST_DAY,
    max: LAST_DAY,
    value: LAST_DAY,
  });
  expect(runtime.errors).toEqual([]);
});

test("development warnings name DatePicker, not its Stepper host", () => {
  const unlabelled = realm();
  unlabelled.render("picker", { defaultValue: TODAY });
  unlabelled.render("picker", { defaultValue: TODAY, disabled: true });
  expect(unlabelled.warnings).toEqual([
    ["DatePicker: set accessibilityLabel so assistive technology can name it"],
  ]);

  // DatePicker sends only `value` when both are given, so the conflict warning is
  // reachable only through a raw host Stepper (stepper.test.ts covers it).
  const both = realm();
  both.render("picker", { ...LABEL, value: TODAY, defaultValue: "2026-01-01" });
  expect(both.warnings).toEqual([]);

  for (const controlled of [false, true]) {
    const runtime = realm();
    const first = controlled ? { value: TODAY } : { defaultValue: TODAY };
    const second = controlled ? { defaultValue: TODAY } : { value: TODAY };
    runtime.render("picker", { ...LABEL, ...first });
    runtime.render("picker", { ...LABEL, ...second });
    expect(runtime.warnings).toEqual([
      [
        "DatePicker: switching between value and defaultValue needs a remount (change its key)",
      ],
    ]);
  }
});

test("golden date-picker", () => {
  const runtime = realm();
  const props = {
    ...LABEL,
    value: "2026-11-17",
    minimumDate: "2026-01-01",
    maximumDate: "2026-12-31",
    onChange() {},
  };
  runtime.render("picker", props);
  runtime.render("picker", props);
  runtime.render("picker", { ...props, value: "2026-12-25" });
  // The ack the core would post for that request (not stored in the file).
  runtime.value("2026-12-25", 1, true);
  runtime.render("picker", {
    ...props,
    value: "2027-01-05",
    maximumDate: "2027-12-31",
  });
  runtime.render("picker", {}, "unmount");
  expect(runtime.batches).toHaveLength(4);
  expectGolden("date-picker", runtime.batches);
  expect(runtime.errors).toEqual([]);
});

const DATE_MODULES = ["date-picker.ts", "date-iso.ts", "date-calendar.ts"];

test("DatePicker's field and the calendar paths stay within their gzip budgets and add nothing when unused", async () => {
  // As Picker and ComboBox were measured: a minimal app, then the same entry with
  // the component forced in. Its helpers count, since the component reaches them.
  const parts = "createRoot, View, Text";
  const without = await measure(`export { ${parts} } from './index.ts'`, {
    level: 9,
  });
  const withNames = async (names: string, fieldOnly = false) => {
    const full = await measure(
      `export { ${parts}, ${names} } from './index.ts'`,
      fieldOnly
        ? {
            level: 9,
            stub: { "date-calendar.ts": "export const CalendarField = null;" },
          }
        : { level: 9 },
    );
    expect(full.bytesFrom(...DATE_MODULES)).toBeGreaterThan(0);
    return full;
  };
  // calendarOverlay imports the calendar statically (DESIGN R8), so the field
  // path alone is measured with the calendar module stubbed out.
  const field = (await withNames("DatePicker", true)).gzip - without.gzip;
  const overlay = (await withNames("DatePicker")).gzip - without.gzip;
  const calendar = (await withNames("DateCalendar")).gzip - without.gzip;
  const both = await withNames("DatePicker, DateCalendar");
  const detail = `gzip level 9 parts=${without.gzip}`;
  expect(field).toBeGreaterThan(0);
  expectWithinBudget("datePickerField", field, detail);
  expectWithinBudget("datePickerOverlay", overlay, detail);
  expectWithinBudget("dateCalendar", calendar, detail);
  // Shared code is counted once.
  expectWithinBudget("datePickerAndCalendar", both.gzip - without.gzip, detail);
  expect(without.bytesFrom(...DATE_MODULES)).toBe(0);
  await expectUnused(both, DATE_MODULES, "DatePicker needs minimumDate");
  await expectUnused(both, DATE_MODULES, "DateCalendar needs minimumDate");
});

// The calendar overlay (calendarOverlay) runs in the DateCalendar app of
// date-calendar.test-helper.ts, whose realm mirrors the native tree.

/** The overlay field: its Stepper, its anchor View and its layer. */
function overlay(runtime: CalendarRuntime) {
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
  const runtime = calendarRealm();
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
  expect(drawnIn(selected.style, "light")).toMatchObject({
    background: [220, 220, 220, 255],
  });
  expect(drawnIn(digits.style, "light")).toMatchObject({
    color: [41, 98, 217, 255],
  });
  expect(selected.selected_style).toEqual({ background: "selection" });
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

/** The drop shadow a mirrored node's style declares, if any. */
function shadowOf(props: Record<string, unknown>): unknown {
  const { style } = props;
  return typeof style === "object" && style !== null && "shadow" in style
    ? style.shadow
    : undefined;
}

test("the overlay's calendar box casts NSPopover's shadow; an inline calendar casts none", () => {
  const runtime = calendarRealm();
  runtime.render("picker", {
    calendarOverlay: true,
    defaultValue: "2026-11-17",
    accessibilityLabel: "Due",
  });
  const { stepper, layers } = overlay(runtime);
  runtime.focus(stepper);
  runtime.key(stepper, "enter");
  const shadowed = runtime.find((entry) => shadowOf(entry.props) !== undefined);
  // The box a reader sees, inside the layer: one shadow, never one per day.
  expect(shadowed).toEqual([runtime.box()]);
  expect(runtime.node(runtime.box()).parent).toBe(layers()[0]);
  expect(shadowOf(runtime.node(runtime.box()).props)).toEqual({
    color: [0, 0, 0, 56],
    offset_x: 0,
    offset_y: 3.5,
    blur: 7,
  });
  const inline = calendarRealm();
  inline.render("calendar", { value: "2026-11-17" });
  expect(inline.find((entry) => shadowOf(entry.props) !== undefined)).toEqual(
    [],
  );
  expectClean(runtime);
  expectClean(inline);
});

/** Each colour the calendar box and its subtree draw, as "key [pair]", once each. */
function colours(runtime: CalendarRuntime): string[] {
  const seen = new Set<string>();
  const pending = [runtime.box()];
  for (let id = pending.pop(); id !== undefined; id = pending.pop()) {
    const { props, children } = runtime.node(id);
    pending.push(...children);
    const { style } = props;
    if (typeof style !== "object" || style === null) continue;
    for (const [key, value] of Object.entries(style))
      if (["background", "border_color", "color"].includes(key))
        seen.add(`${key} ${JSON.stringify(value)}`);
  }
  return [...seen].sort();
}

/** Light 255, 232, 230 and 189, each with its Dark half: inline's, then the overlay's. */
const PANEL_DARK = [
  ["background", 255, 41, 55],
  ["border_color", 232, 56, 87],
  ["background", 230, 61, 82],
  ["color", 189, 94, 105],
] as const;

test("the overlay's box takes NSPopover's Dark panel and keeps its inks reading on it (POPUP-DARK)", () => {
  const runtime = calendarRealm();
  runtime.render("picker", {
    calendarOverlay: true,
    defaultValue: "2026-11-17",
    accessibilityLabel: "Due",
  });
  const { stepper } = overlay(runtime);
  runtime.focus(stepper);
  runtime.key(stepper, "enter");
  const inline = calendarRealm();
  inline.render("calendar", { value: "2026-11-17" });
  // Box fill, rim, hairline and dim days change their Dark half only; every other
  // colour, and every Light half, is the inline calendar's.
  const grey = (light: number, dark: number) =>
    JSON.stringify([light, light, light, 255, dark, dark, dark, 255]);
  const expected = colours(inline).map((entry) => {
    for (const [key, light, from, to] of PANEL_DARK)
      if (entry === `${key} ${grey(light, from)}`)
        return `${key} ${grey(light, to)}`;
    return entry;
  });
  expect(new Set(expected).size).toBe(colours(inline).length);
  expect(expected).not.toEqual(colours(inline));
  expect(colours(runtime)).toEqual(expected.sort());
  // On the 55 panel the day ink reads 4.5:1, and the dim days at least as well as
  // Light's dim days on white.
  const panel = [55, 55, 55, 255] as const;
  const shade = (value: number) => [value, value, value, 255] as const;
  expect(contrast(shade(223), panel)).toBeGreaterThanOrEqual(4.5);
  expect(contrast(shade(105), panel)).toBeGreaterThanOrEqual(
    contrast(shade(189), shade(255)),
  );
  expectClean(runtime);
  expectClean(inline);
});

test("a day click sets the value in one batch and the overlay stays open (R5)", () => {
  const runtime = calendarRealm();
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
    const runtime = calendarRealm();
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
  const runtime = calendarRealm();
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
    const invalid = calendarRealm();
    invalid.render("picker", { ...props, accessibilityLabel: "Due" });
    expect(invalid.batches).toEqual([]);
    expect(String(invalid.errors.flat())).toContain(message);
  }
  const switched = calendarRealm();
  switched.render("picker", { defaultValue: "2026-11-17" });
  switched.render("picker", {
    defaultValue: "2026-11-17",
    calendarOverlay: true,
  });
  expect(String(switched.errors.flat())).toContain(message);
  expect(JSON.stringify(switched.batches)).not.toContain('"role":"none"');
});

test("golden date-picker-overlay", () => {
  const runtime = calendarRealm();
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
  expectGolden("date-picker-overlay", runtime.batches);
  expectClean(runtime);
});
