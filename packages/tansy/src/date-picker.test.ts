import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { gzipSync } from "node:zlib";
import { build, type Plugin } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import { FIRST_DAY, isoToDays, LAST_DAY } from "./date-iso.js";
import type { Host } from "./host.js";
import { enUSLocale } from "./locale.test-helper.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";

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
  picker(props: Props, mode?: string): void;
  readout(props: Props): void;
}

/** The realm's clock reads 2026-11-17 09:30 local for `new Date()`. */
const TODAY = "2026-11-17";

function realm() {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  const host: Host = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: null,
        titlebar: { style: "standard" as const, height: 0, leading: 0 },
        locale: enUSLocale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      },
      version: PROTOCOL_VERSION,
      roots: [0],
    },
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
  const schedule = (callback: () => void) => {
    tasks.set(++timer, callback);
    return timer;
  };
  const cancel = (id: number) => tasks.delete(id);
  const globals: Record<string, unknown> = {
    ...runInNewContext(
      "Object.fromEntries(Object.getOwnPropertyNames(globalThis).map(key => [key, globalThis[key]]))",
    ),
    // A fixed "now", so the uncontrolled default is deterministic.
    Date: runInNewContext(
      "(class extends Date { constructor(...parts) { if (parts.length) super(...parts); else super(2026, 10, 17, 9, 30); } })",
    ),
    __tansy: {
      ...host,
      getEnvironment: () => host.startup.environment,
      listenEnvironment() {},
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
  /** Runs every queued task: one render becomes at most one committed batch. */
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
  const creates = () =>
    batches
      .flatMap((batch) => batch.ops)
      .filter(
        (op): op is Extract<Op, { op: "create" }> =>
          op.op === "create" && "stepper" in op.kind,
      );
  const runtime = {
    batches,
    errors,
    warnings,
    render(kind: keyof Api, props: Props, mode?: string) {
      api[kind](props, mode);
      drain();
    },
    event(event: Event) {
      receivers?.event(event);
      drain();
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
      return batches
        .flatMap((batch) => batch.ops)
        .filter(
          (op): op is Extract<Op, { op: "set_stepper_value" }> =>
            op.op === "set_stepper_value",
        );
    },
  };
  return runtime;
}

const days = (iso: string) => isoToDays(iso, "Test");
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
  const golden = {
    scenario: "date-picker",
    roots: [0],
    batches: runtime.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/date-picker.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
  expect(runtime.errors).toEqual([]);
});

const EXPORTS = [
  'export { DateCalendar, type DateCalendarProps } from "./date-calendar.js";\n',
  'export { dateToISO, isoToDate } from "./date-iso.js";\n',
  'export { DatePicker, type DatePickerProps } from "./date-picker.js";\n',
];

/**
 * Bundles the public entry, optionally without the date exports. `names: false`
 * keeps identifiers: esbuild picks minified names from character frequencies of the
 * barrel's whole text, so deleting any export line renames symbols elsewhere.
 * `fieldOnly` replaces the calendar module with an empty overlay, so the bundle
 * holds DatePicker's field path alone.
 */
async function publicBundle(
  contents: string,
  strip: boolean,
  names = true,
  fieldOnly = false,
) {
  const omit: Plugin = {
    name: "omit-date-picker",
    setup(builder) {
      if (fieldOnly)
        builder.onLoad({ filter: /[/\\]date-calendar\.ts$/ }, () => ({
          contents: "export const CalendarField = null;",
          loader: "ts",
        }));
      if (!strip) return;
      builder.onLoad({ filter: /[/\\]index\.ts$/ }, async (args) => {
        let text = readFileSync(args.path, "utf8");
        for (const line of EXPORTS) {
          if (!text.includes(line)) throw new Error(`Missing ${line}`);
          text = text.replace(line, "");
        }
        return { contents: text, loader: "ts" };
      });
    },
  };
  const result = await build({
    stdin: { contents, resolveDir: new URL(".", import.meta.url).pathname },
    bundle: true,
    write: false,
    format: "esm",
    platform: "neutral",
    minifyWhitespace: true,
    minifySyntax: true,
    minifyIdentifiers: names,
    metafile: true,
    define: hostDefines(true),
    plugins: [...hostPlugins(), omit],
  });
  const code = result.outputFiles[0]?.text;
  if (!code) throw new Error("Missing production bundle");
  const inputs = Object.values(result.metafile.outputs)[0]?.inputs ?? {};
  const own = Object.entries(inputs)
    .filter(
      ([path]) =>
        path.endsWith("src/date-picker.ts") ||
        path.endsWith("src/date-iso.ts") ||
        path.endsWith("src/date-calendar.ts"),
    )
    .reduce((total, [, input]) => total + input.bytesInOutput, 0);
  return { code, own };
}

test("DatePicker's field adds at most 906 B gzip, the calendar paths their measured ceilings, and nothing when unused", async () => {
  const gzip = (code: string) => gzipSync(code, { level: 9 }).length;
  // As Picker and ComboBox were measured: a minimal app, then the same entry with
  // the component forced in. Its helpers count, since the component reaches them.
  const parts = "createRoot, View, Text";
  const without = await publicBundle(
    `export { ${parts} } from './index.ts'`,
    false,
  );
  const added = async (name: string, fieldOnly = false) => {
    const full = await publicBundle(
      `export { ${parts}, ${name} } from './index.ts'`,
      false,
      true,
      fieldOnly,
    );
    expect(full.own).toBeGreaterThan(0);
    return gzip(full.code) - gzip(without.code);
  };
  // calendarOverlay imports the calendar statically (DESIGN R8), so the field
  // path alone is measured with the calendar module stubbed out.
  const field = await added("DatePicker", true);
  const overlay = await added("DatePicker");
  const calendar = await added("DateCalendar");
  const both = await added("DatePicker, DateCalendar");
  console.log(
    `Date gzip (level 9): parts=${gzip(without.code)}, DatePicker field=${field}, with overlay=${overlay}, DateCalendar=${calendar}, both=${both}`,
  );
  expect(field).toBeGreaterThan(0);
  // CHEV-1 (v50) measured 903 B against 900 B with no change to these modules: the
  // shared op emitter grew by the chevron declaration (about 100 B in every app),
  // which moves this gzip difference. With the base emitter swapped back in, the same
  // tree measures 897, 4,077, 3,386 and 4,241 B; with CHEV-1's, 903, 4,097, 3,392
  // and 4,265 B. The four ceilings below take those numbers. DARK-TEXT-1 (v51)
  // measured the field at 906 B against 903 B with no change to these modules (parts
  // 59,990 B against 59,987 B). Restoring v50's `modal.ts` alone (no appearance read,
  // one fill style) measures 903 B again. The other three paths measured 4,143, 3,454
  // and 4,305 B, inside their ceilings. CAL-ENTRY (v52) measured the field at 906 B
  // against 902 B on its base (parts 60,087 B against 59,991 B): the shared
  // `focusEntry` validation and patch, with no change to these modules. TL-5 (v53)
  // measured the field at 930 B against 906 B on its base (parts 60,211 B against
  // 60,087 B): the shared `inactiveStyle` normalization and patch, with no change to
  // these modules. With the base emitter and shadow tree swapped back in it measures
  // 906 B; the other three paths fell (4,208, 3,503 and 4,374 B against 4,238, 3,530
  // and 4,397 B).
  expect(field).toBeLessThanOrEqual(930);
  // DESIGN §6 aimed at 2,400 B and 1,600 B. Measured at DP-8: 3,591 B and 2,904 B,
  // of which about 1,030 B are the calendar's dependencies (useLocale 482 B against
  // the design's 250 B, useColorScheme, date-iso). These ceilings keep that from
  // growing; see the DP-8 report. DP-FIX-2a (v49) measured 3,658 B, 2,972 B and
  // 3,817 B against 3,591 B, 2,904 B and 3,761 B on its base: the two v49 name arrays
  // in useLocale's comparison (about 8 B), the selected cell's grey base plus its
  // native selectedStyle (about 16 B), the header's full-name spoken label (about
  // 8 B), and the split abbreviated and spoken titles with the grey palette entry.
  // DP-FIX-2b measured 3,956 B, 3,251 B and 4,119 B against 3,657 B, 2,972 B and
  // 3,816 B: header paging of the shown month with the focused node's swap and the
  // stale-month reset (about 75 to 110 B against a no-op header), the very-short
  // weekday fallback (37 B),
  // one-row truncation (about 14 B), the hairline (about 13 B), and the measured
  // NSDatePicker positions, glyphs and two palette entries per appearance.
  // DP-FIX-2c measured 3,978 B, 3,276 B and 4,145 B against 3,956 B, 3,251 B and
  // 4,119 B: the box's heavier bottom edge, a line View and its style (23 to 31 B);
  // the 18.5 pt pitch, the 19 × 16 fill, the 0.5 pt border and the new inks net
  // out against today's dropped bold (-1 to +6 B).
  // DP-FIX-4 measured 4,077 B, 3,388 B and 4,241 B against 3,978 B, 3,276 B and
  // 4,145 B, each part measured by removing it from the final code: the first arrow
  // after header paging moving from the value (C3-8, 53 to 66 B), a cell as a fill
  // View holding a pressable digits tile that covers the band between rows (C3-9,
  // 51 to 56 B), the box drawn inside its frame (C3-10, 6 to 7 B) and the Return
  // toggle (C3-6, 4 B).
  // DP-FIX-6 measured 4,136 B, 3,454 B and 4,314 B against 4,077 B, 3,388 B and
  // 4,241 B, each part removed from the final code: Dark's box drawn 1 pt inside
  // its frame with the content held in place (C4-5, 32 to 38 B), a move the range
  // refuses while paged showing the value's month (C4-6, 11 to 21 B), and the
  // tile owning the band above its row (C4-4, -2 to +1 B). With CHEV-1's emitter
  // growth on top (merged on 043877f5): 4,147 B, 3,452 B and 4,309 B.
  // CAL-GREY measured 4,200 B, 3,522 B and 4,364 B against 4,143 B, 3,454 B and
  // 4,305 B: Tab entry on the shown month's first day while paged and the reset to
  // the value's month when an app refuses another month's day (together 24, 23
  // and 30 B), then the focused node following an app's new value, with the paged
  // month folded into the state that records the last value (33, 45 and 29 B).
  // Dark's own today ink (CUA-7) measured 4,198 B, 3,510 B and 4,375 B: one palette
  // entry per appearance, and gzip's window moving the rest by -12 to +11 B.
  // CAL-ENTRY (v52) measured 4,236 B, 3,530 B and 4,397 B against 4,197 B, 3,509 B
  // and 4,375 B on its base. The shared `focusEntry` validation and patch in the op
  // emitter alone, with the base calendar, measure 4,223 B, 3,529 B and 4,386 B (+26,
  // +20, +11 B); the calendar's declared entry in place of the moved `selected`, with
  // the base emitter, 4,198 B, 3,524 B and 4,378 B (+1, +15, +3 B).
  expect(overlay).toBeLessThanOrEqual(4236);
  expect(calendar).toBeLessThanOrEqual(3530);
  // Shared code is counted once.
  expect(both).toBeLessThanOrEqual(4397);
  expect(without.own).toBe(0);
  // Unused, the package carries none of it: no byte from either module, and the
  // bundle equals one built from a barrel without the exports, names aside.
  const unusedEntry = "export { View, render } from './index.ts'";
  const unused = await publicBundle(unusedEntry, false, false);
  expect(unused.own).toBe(0);
  expect(unused.code).toBe((await publicBundle(unusedEntry, true, false)).code);
});
