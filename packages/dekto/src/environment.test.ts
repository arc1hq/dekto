import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import type { ColorSchemeName } from "./appearance.js";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import type { ScaledSize } from "./dimensions.js";
import type { Host, ServiceHost } from "./host.js";
import { enUSLocale } from "./locale.test-helper.js";
import {
  type Batch,
  type EnvironmentSnapshot,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";

const compiled = await build({
  stdin: {
    resolveDir: new URL(".", import.meta.url).pathname,
    contents: `
      import {createElement as h, memo, StrictMode} from 'react';
      import {
        Appearance, createRoot, Dimensions, List, Text, useColorScheme,
        useWindowDimensions, useTitlebar, View,
      } from './index.ts';
      import {environmentListenerCount} from './environment.ts';
      const root = createRoot(0);
      let lastTitlebar; let stableTitlebar = true;
      function Titlebar() { const value = useTitlebar(); if(lastTitlebar && lastTitlebar.height === value.height) stableTitlebar &&= lastTitlebar === value; lastTitlebar = value; return h(Text,null,value.height); }
      const counts = {scheme: 0, size: 0, toolbar: 0, rows: 0};
      function Scheme() {
        counts.scheme++;
        return h(Text, null, String(useColorScheme()));
      }
      function Size() {
        counts.size++;
        const size = useWindowDimensions();
        return h(Text, null, size.width + 'x' + size.height + '@' + size.scale);
      }
      function Toolbar() {
        counts.toolbar++;
        const {width} = useWindowDimensions();
        return h(Text, null, width < 700 ? 'compact' : 'wide');
      }
      let data = [];
      const keyExtractor = (item) => String(item);
      const renderItem = ({item}) => {
        counts.rows++;
        return h(Text, null, String(item));
      };
      const StableRows = memo(function StableRows() {
        return h(List, {data, renderItem, keyExtractor, itemExtent: 32});
      });
      function UnstableParent() {
        const {width} = useWindowDimensions();
        return h(View, {style: {width}}, h(List, {
          data,
          renderItem: (info) => renderItem(info),
          keyExtractor,
          itemExtent: 32,
        }));
      }
      const scenes = {
        scheme: () => h(Scheme),
        size: () => h(Size),
        titlebar: () => [h(Titlebar, {key:"t"}),h(Scheme,{key:"s"}),h(Size,{key:"d"})],
        both: () => [h(Scheme, {key: 'a'}), h(Size, {key: 'b'})],
        many: () => [1, 2, 3, 4].map((key) => h(key % 2 ? Scheme : Size, {key})),
        toolbar: () => h(Toolbar),
        stable: () => h(View, {style: {flex: 1}}, h(Toolbar), h(StableRows)),
        unstable: () => h(UnstableParent),
      };
      globalThis.api = {
        show(scene, strict = false, rows = 0) {
          data = Array.from({length: rows}, (_, index) => index);
          const element = scenes[scene]();
          root.render(strict ? h(StrictMode, null, element) : element);
        },
        unmount() { root.unmount(); },
        titlebar: () => lastTitlebar,
        stableTitlebar: () => stableTitlebar,
        counts,
        listeners: environmentListenerCount,
        Appearance,
        Dimensions,
      };
    `,
  },
  bundle: true,
  write: false,
  format: "iife",
  platform: "node",
  define: { "process.env.NODE_ENV": '"development"' },
});
const code = compiled.outputFiles[0]?.text;
if (!code) throw new Error("Missing environment test bundle");

type Scene =
  | "titlebar"
  | "scheme"
  | "size"
  | "both"
  | "many"
  | "toolbar"
  | "stable"
  | "unstable";

interface Subscription {
  remove(): void;
}

interface Api {
  titlebar(): EnvironmentSnapshot["titlebar"];
  stableTitlebar(): boolean;
  show(scene: Scene, strict?: boolean, rows?: number): void;
  unmount(): void;
  counts: { scheme: number; size: number; toolbar: number; rows: number };
  listeners(): number;
  Appearance: {
    getColorScheme(): ColorSchemeName;
    setColorScheme(scheme: unknown): void;
    addChangeListener(
      listener: (change: { colorScheme: ColorSchemeName }) => void,
    ): Subscription;
  };
  Dimensions: {
    get(name: string): ScaledSize;
    addEventListener(
      type: string,
      listener: (change: { window: ScaledSize }) => void,
    ): Subscription;
  };
}

type FakeHost = Host &
  Pick<ServiceHost, "getEnvironment" | "listenEnvironment" | "setColorScheme">;

interface Sample {
  titlebar?: EnvironmentSnapshot["titlebar"];
  color_scheme?: ColorSchemeName;
  width?: number;
  height?: number;
  scale?: number;
}

function runtime(initial: Sample = {}) {
  const batches: Batch[] = [];
  const requests: unknown[] = [];
  const errors: unknown[][] = [];
  const caught: unknown[] = [];
  const tasks = new Map<number, () => void>();
  let nextTask = 0;
  const schedule = (callback: () => void) => {
    tasks.set(++nextTask, callback);
    return nextTask;
  };
  function snapshot(revision: number, sample: Sample): EnvironmentSnapshot {
    return Object.freeze({
      root: 0,
      revision,
      color_scheme:
        sample.color_scheme === undefined ? "light" : sample.color_scheme,
      titlebar: sample.titlebar ?? {
        style: "standard" as const,
        height: 0,
        leading: 0,
      },
      locale: enUSLocale,
      window: Object.freeze({
        width: sample.width ?? 800,
        height: sample.height ?? 600,
        scale: sample.scale ?? 2,
        font_scale: 1 as const,
      }),
    });
  }
  const startup = snapshot(0, initial);
  let cache = startup;
  let listener: ((snapshot: EnvironmentSnapshot) => void) | undefined;
  let registrations = 0;
  let reads = 0;
  const host: FakeHost = {
    startup: {
      version: PROTOCOL_VERSION,
      roots: [0],
      environment: startup,
      fonts: [],
    },
    acknowledge() {},
    caught(value) {
      caught.push(value);
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen() {},
    getEnvironment() {
      reads++;
      return cache;
    },
    listenEnvironment(callback) {
      registrations++;
      listener = callback;
    },
    setColorScheme(scheme) {
      requests.push(scheme);
    },
  };
  const context = runInNewContext(`${code}; globalThis`, {
    __dekto: host,
    console: {
      ...console,
      warn: () => {},
      error: (...args: unknown[]) => errors.push(args),
    },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id: number) => tasks.delete(id),
    setImmediate: schedule,
    clearImmediate: (id: number) => tasks.delete(id),
    queueMicrotask: schedule,
  }) as { api: Api };
  function drain() {
    let iterations = 0;
    while (tasks.size) {
      if (++iterations > 100_000) throw new Error("Unsettled scheduler");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  let revision = 0;
  let values: Sample = { ...initial };
  return {
    ...context.api,
    batches,
    errors,
    caught,
    requests,
    drain,
    registrations: () => registrations,
    reads: () => reads,
    /** One native turn, as host.js delivers it: cache first, then the callback, then microtasks. */
    publish(change: Sample) {
      values = { ...values, ...change };
      cache = snapshot(++revision, values);
      listener?.(cache);
      drain();
    },
    /** Delivers an arbitrary snapshot without touching the host cache. */
    deliverRaw(revisionNumber: number, sample: Sample) {
      listener?.(snapshot(revisionNumber, sample));
      drain();
    },
  };
}

/** What `call` throws; fails the test when it returns. */
function thrownBy(call: () => unknown): unknown {
  try {
    call();
  } catch (thrown) {
    return thrown;
  }
  throw new Error("expected a throw");
}

/** Raw text a batch creates, sets or adds, in op order. */
function texts(batch: Batch | undefined): string[] {
  return (batch?.ops ?? []).flatMap((op) => {
    if (op.op === "text" || op.op === "append_text") return [op.text];
    if (op.op === "create" && typeof op.kind === "object" && "raw" in op.kind)
      return [op.kind.raw];
    return [];
  });
}

test("first render reads the startup dark scheme: one batch, no light flash", () => {
  const result = runtime({ color_scheme: "dark" });
  expect(result.registrations()).toBe(0);
  result.show("both");
  result.drain();
  expect(result.batches).toHaveLength(1);
  expect(texts(result.batches[0])).toEqual(["dark", "800x600@2"]);
  expect(result.Appearance.getColorScheme()).toBe("dark");
  // Hooks share one host registration, made on the first subscriber.
  expect(result.registrations()).toBe(1);
});

test("setColorScheme sends RN's three names to the host, null and undefined as unspecified", () => {
  const result = runtime();
  const returned = [
    result.Appearance.setColorScheme("dark"),
    result.Appearance.setColorScheme("light"),
    result.Appearance.setColorScheme("unspecified"),
    result.Appearance.setColorScheme(null),
    result.Appearance.setColorScheme(undefined),
  ];
  expect(returned).toEqual([
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
  ]);
  expect(result.requests).toEqual([
    "dark",
    "light",
    "unspecified",
    "unspecified",
    "unspecified",
  ]);
});

test("setColorScheme does not change the scheme until native publishes one", () => {
  const result = runtime();
  const schemes: ColorSchemeName[] = [];
  result.Appearance.addChangeListener(({ colorScheme }) =>
    schemes.push(colorScheme),
  );
  result.Appearance.setColorScheme("dark");
  expect(result.Appearance.getColorScheme()).toBe("light");
  expect(schemes).toEqual([]);
  result.publish({ color_scheme: "dark" });
  expect(result.Appearance.getColorScheme()).toBe("dark");
  expect(schemes).toEqual(["dark"]);
});

test("setColorScheme refuses any other value with a TypeError naming it, sending nothing", () => {
  const result = runtime();
  const refusals = (
    [
      ["Dark", '"Dark"'],
      ["system", '"system"'],
      ["", '""'],
      [0, "0"],
      [false, "false"],
      [Symbol("dark"), "Symbol(dark)"],
      [{}, "[object Object]"],
    ] as const
  ).map(([value, named]) => {
    const thrown = thrownBy(() => result.Appearance.setColorScheme(value));
    // The bundle runs in another realm, so check the name rather than instanceof.
    return [
      (thrown as Error).name,
      (thrown as { code?: unknown }).code,
      (thrown as Error).message === `Unknown color scheme ${named}`,
    ];
  });
  expect(refusals).toEqual(
    Array(7).fill(["TypeError", "invalid_argument", true]),
  );
  expect(result.requests).toEqual([]);
});

test("getters need no subscription and read the latest host cache", () => {
  const result = runtime({ color_scheme: null });
  expect(result.Appearance.getColorScheme()).toBeNull();
  const size = result.Dimensions.get("window");
  expect(size).toEqual({ width: 800, height: 600, scale: 2, fontScale: 1 });
  expect(Object.isFrozen(size)).toBe(true);
  result.publish({ color_scheme: "dark", width: 900 });
  expect(result.registrations()).toBe(0);
  expect(result.Appearance.getColorScheme()).toBe("dark");
  expect(result.Dimensions.get("window").width).toBe(900);
});

test("appearance-only changes keep the dimensions object and skip its subscribers", () => {
  const result = runtime();
  result.show("both");
  result.drain();
  const before = result.Dimensions.get("window");
  const sizes: ScaledSize[] = [];
  const schemes: ColorSchemeName[] = [];
  result.Dimensions.addEventListener("change", ({ window }) =>
    sizes.push(window),
  );
  result.Appearance.addChangeListener(({ colorScheme }) =>
    schemes.push(colorScheme),
  );
  const renders = { ...result.counts };
  result.publish({ color_scheme: "dark" });
  expect(result.Dimensions.get("window")).toBe(before);
  expect(sizes).toEqual([]);
  expect(schemes).toEqual(["dark"]);
  expect(result.counts.size).toBe(renders.size);
  expect(result.counts.scheme).toBe(renders.scheme + 1);
  expect(result.batches.map(texts).at(-1)).toEqual(["dark"]);

  // A scale-only change is a dimension change; the scheme stays put.
  result.publish({ scale: 1 });
  const after = result.Dimensions.get("window");
  expect(after).not.toBe(before);
  expect(after).toEqual({ width: 800, height: 600, scale: 1, fontScale: 1 });
  expect(sizes).toEqual([after]);
  expect(schemes).toEqual(["dark"]);
  expect(result.counts.scheme).toBe(renders.scheme + 1);
  expect(result.batches.map(texts).at(-1)).toEqual(["800x600@1"]);
});

test("stale and equal revisions are ignored", () => {
  const result = runtime();
  const schemes: ColorSchemeName[] = [];
  const sizes: ScaledSize[] = [];
  result.Appearance.addChangeListener(({ colorScheme }) =>
    schemes.push(colorScheme),
  );
  result.Dimensions.addEventListener("change", ({ window }) =>
    sizes.push(window),
  );
  result.publish({ color_scheme: "dark", width: 1000 });
  const current = result.Dimensions.get("window");
  // Revision 1 again (equal) and revision 0 (stale) with different values.
  result.deliverRaw(1, { color_scheme: "light", width: 10 });
  result.deliverRaw(0, { color_scheme: "light", width: 20 });
  expect(schemes).toEqual(["dark"]);
  expect(sizes).toEqual([current]);
  expect(result.Appearance.getColorScheme()).toBe("dark");
  expect(result.Dimensions.get("window")).toBe(current);
  // An equal-valued newer revision changes nothing either.
  result.publish({});
  expect(schemes).toEqual(["dark"]);
  expect(sizes).toHaveLength(1);
});

test("listeners hear only later changes; duplicates and removal are independent and idempotent", () => {
  const result = runtime();
  const heard: string[] = [];
  const listener = ({ colorScheme }: { colorScheme: ColorSchemeName }) =>
    heard.push(String(colorScheme));
  const first = result.Appearance.addChangeListener(listener);
  const second = result.Appearance.addChangeListener(listener);
  expect(heard).toEqual([]);
  result.publish({ color_scheme: "dark" });
  expect(heard).toEqual(["dark", "dark"]);
  first.remove();
  first.remove();
  result.publish({ color_scheme: "light" });
  expect(heard).toEqual(["dark", "dark", "light"]);
  second.remove();
  expect(result.listeners()).toBe(0);
  result.publish({ color_scheme: "dark" });
  expect(heard).toHaveLength(3);
  // Resubscribing after a change made with nobody listening does not replay it.
  result.Appearance.addChangeListener(listener);
  expect(heard).toHaveLength(3);
  result.publish({ color_scheme: "light" });
  expect(heard).toEqual(["dark", "dark", "light", "light"]);
  expect(result.registrations()).toBe(1);
});

test("StrictMode mount and unmount leave no listeners and one registration", () => {
  const result = runtime();
  result.show("many", true);
  result.drain();
  expect(result.listeners()).toBe(4);
  result.publish({ color_scheme: "dark", width: 640 });
  expect(texts(result.batches.at(-1)).sort()).toEqual([
    "640x600@2",
    "640x600@2",
    "dark",
    "dark",
  ]);
  result.unmount();
  result.drain();
  expect(result.listeners()).toBe(0);
  const count = result.batches.length;
  const renders = { ...result.counts };
  result.publish({ color_scheme: "light", width: 500 });
  expect(result.batches).toHaveLength(count);
  expect(result.counts).toEqual(renders);
  expect(result.registrations()).toBe(1);
  expect(result.errors).toEqual([]);
});

test("a throwing listener is reported through caught and does not stop the others", () => {
  const result = runtime();
  const heard: string[] = [];
  const failure = new Error("listener failure");
  result.Appearance.addChangeListener(() => heard.push("before"));
  result.Appearance.addChangeListener(() => {
    throw failure;
  });
  result.Appearance.addChangeListener(() => heard.push("after"));
  result.publish({ color_scheme: "dark" });
  expect(heard).toEqual(["before", "after"]);
  expect(result.caught).toEqual([failure]);
  expect(result.errors).toEqual([
    ["Dekto Appearance listener failed", failure],
  ]);
});

test("listeners added during notification wait; removed ones are skipped", () => {
  const result = runtime();
  const heard: string[] = [];
  let added = false;
  let victim: Subscription | undefined;
  result.Dimensions.addEventListener("change", ({ window }) => {
    heard.push(`first ${window.width}`);
    victim?.remove();
    if (added) return;
    added = true;
    result.Dimensions.addEventListener("change", ({ window }) =>
      heard.push(`late ${window.width}`),
    );
  });
  victim = result.Dimensions.addEventListener("change", () =>
    heard.push("victim"),
  );
  result.Dimensions.addEventListener("change", ({ window }) =>
    heard.push(`last ${window.width}`),
  );
  result.publish({ width: 900 });
  expect(heard).toEqual(["first 900", "last 900"]);
  result.publish({ width: 950 });
  expect(heard).toEqual([
    "first 900",
    "last 900",
    "first 950",
    "last 950",
    "late 950",
  ]);
  expect(result.listeners()).toBe(3);
});

test("unsupported names and invalid arguments throw typed errors", () => {
  const result = runtime();
  const error = (call: () => unknown) => {
    try {
      call();
    } catch (thrown) {
      return thrown;
    }
    throw new Error("expected a throw");
  };
  const screen = error(() => result.Dimensions.get("screen"));
  // The bundle runs in another realm, so check the brand rather than instanceof.
  expect(Object.prototype.toString.call(screen)).toBe("[object Error]");
  expect(screen).toMatchObject({
    code: "unavailable",
    message:
      'Dimensions.get("screen") is unsupported in Dekto v1; use "window"',
  });
  expect(Object.keys(screen as object)).toEqual(["code"]);
  expect(error(() => result.Dimensions.get("windows"))).toMatchObject({
    code: "invalid_argument",
  });
  expect(
    error(() => result.Dimensions.addEventListener("resize", () => {})),
  ).toMatchObject({ code: "invalid_argument" });
  expect(
    error(() =>
      result.Dimensions.addEventListener(
        "change",
        "listener" as unknown as () => void,
      ),
    ),
  ).toMatchObject({ code: "invalid_argument" });
  expect(
    error(() =>
      result.Appearance.addChangeListener(null as unknown as () => void),
    ),
  ).toMatchObject({ code: "invalid_argument" });
  expect(result.listeners()).toBe(0);
  expect(result.registrations()).toBe(0);
});

test("a subscriber whose rendered output is unchanged emits no batch", () => {
  const result = runtime();
  result.show("toolbar");
  result.drain();
  expect(texts(result.batches[0])).toEqual(["wide"]);
  const renders = result.counts.toolbar;
  result.publish({ width: 900 });
  result.publish({ width: 1200, height: 900, scale: 1 });
  expect(result.counts.toolbar).toBe(renders + 2);
  expect(result.batches).toHaveLength(1);
  result.publish({ width: 600 });
  expect(result.batches).toHaveLength(2);
  expect(texts(result.batches[1])).toEqual(["compact"]);
  // An appearance-only change does not even rerender the toolbar.
  result.publish({ color_scheme: "dark" });
  expect(result.counts.toolbar).toBe(renders + 3);
  expect(result.batches).toHaveLength(2);
});

test("20,000 rows behind a stable boundary: 1,000 samples add no renderItem calls", () => {
  const result = runtime();
  result.show("stable", false, 20_000);
  result.drain();
  expect(result.counts.rows).toBe(20_000);
  const batches = result.batches.length;
  let crossings = 0;
  let compact = false;
  let last = { width: 0, height: 0 };
  for (let sample = 1; sample <= 1_000; sample++) {
    // A drag that crosses the 700-point breakpoint every 100 samples, with
    // occasional appearance flips and a scale change.
    const width = 500 + (Math.floor(sample / 100) % 2) * 400 + (sample % 50);
    if (width < 700 !== compact) {
      compact = width < 700;
      crossings++;
    }
    last = { width, height: 400 + (sample % 300) };
    result.publish({
      ...last,
      color_scheme: sample % 97 === 0 ? "dark" : "light",
      ...(sample === 500 ? { scale: 1 } : {}),
    });
  }
  expect(result.counts.rows).toBe(20_000);
  expect(result.counts.toolbar).toBeLessThanOrEqual(1 + 1_000);
  expect(result.batches.length - batches).toBe(crossings);
  for (const batch of result.batches.slice(batches))
    expect(texts(batch)).toHaveLength(1);
  expect(result.Dimensions.get("window")).toEqual({
    ...last,
    scale: 1,
    fontScale: 1,
  });
  expect(texts(result.batches.at(-1))).toEqual([
    last.width < 700 ? "compact" : "wide",
  ]);
  expect(result.registrations()).toBe(1);
});

test("an unstable subscribing parent does rerender every List row", () => {
  const result = runtime();
  result.show("unstable", false, 2_000);
  result.drain();
  expect(result.counts.rows).toBe(2_000);
  result.publish({ width: 900 });
  result.publish({ width: 1000 });
  // Documented cost: List calls renderItem for each mounted row per render.
  expect(result.counts.rows).toBe(6_000);
  // An appearance-only change does not rerender a dimensions-only parent.
  result.publish({ color_scheme: "dark" });
  expect(result.counts.rows).toBe(6_000);
});

test("environment facades stay within their gzip budget and are dropped when unused", async () => {
  // Every value the barrel re-exports from the facade modules, so a new facade is
  // priced without editing this test.
  const barrel = readFileSync(new URL("./index.ts", import.meta.url), "utf8");
  const facades = [
    ...barrel.matchAll(
      /export \{([^}]*)\} from "\.\/(environment|appearance|dimensions|titlebar|locale)\.js";/g,
    ),
  ].flatMap(([, list = "", module = ""]) => {
    const names = list
      .split(",")
      .map((name) => name.trim())
      .filter((name) => name !== "" && !name.startsWith("type "));
    return names.length ? [{ module, names }] : [];
  });
  expect(facades.flatMap((facade) => facade.names)).toEqual(
    expect.arrayContaining([
      "Appearance",
      "useColorScheme",
      "Dimensions",
      "useWindowDimensions",
      "useTitlebar",
      "getLocale",
      "useLocale",
    ]),
  );
  // Priced against a fixed small entry that imports the defining modules, not the
  // barrel: no component module is reachable from either side, so adding one cannot
  // move the number (through the barrel, module order alone shifts it a few bytes).
  const fixed =
    "export { View } from './components.ts'; export { render } from './renderer.ts';";
  const baseline = await measure(fixed, { hostPlugins: false });
  const full = await measure(
    [
      fixed,
      ...facades.map(
        ({ module, names }) =>
          `export { ${names.join(", ")} } from './${module}.ts';`,
      ),
    ].join("\n"),
    { hostPlugins: false },
  );
  expect(baseline.code).not.toContain("listenEnvironment");
  expectWithinBudget(
    "environmentFacades",
    full.gzip - baseline.gzip,
    `gzip with=${full.gzip} without=${baseline.gzip}`,
  );
  // The public barrel drops them when an app uses none.
  const modules = facades.map(({ module }) => `${module}.ts`);
  await expectUnused(full, modules, "listenEnvironment");
  await expectUnused(full, modules, "getEnvironment");
});

test("useTitlebar keeps identity and isolates other environment slices", () => {
  const app = runtime();
  app.show("titlebar");
  app.drain();
  const first = app.titlebar();
  const counts = { ...app.counts };
  app.publish({ width: 900 });
  expect(app.titlebar()).toBe(first);
  expect(app.stableTitlebar()).toBe(true);
  const sizeCount = app.counts.size;
  app.publish({ titlebar: { style: "transparent", height: 38, leading: 78 } });
  expect(app.titlebar()).toEqual({
    style: "transparent",
    height: 38,
    leading: 78,
  });
  expect(app.counts.scheme).toBe(counts.scheme);
  expect(app.counts.size).toBe(sizeCount);
  const changed = app.titlebar();
  app.publish({ titlebar: { style: "transparent", height: 38, leading: 78 } });
  expect(app.titlebar()).toBe(changed);
});
