import type { createElement, ReactNode, startTransition } from "react";
import { describe, expect, test, vi } from "vitest";
import { opsOf } from "./batch-ops.test-helper.js";
import { MINIMAL_APP, measure } from "./bundle.test-helper.js";
import type { ScrollViewHandle } from "./components.js";
import { createdProps } from "./created-props.test-helper.js";
import type { LayoutEvent } from "./events.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { ViewHandle } from "./focus-props.js";
import {
  type Batch,
  type Event,
  MAX_SCROLL_OFFSET,
  type Op,
} from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// CTL-1's ScrollView handle, stickToEnd, onAtEndChange and onLayout on the real reconciler.
// focus-handles.test.ts has how a request meets a commit; this file has what is different
// for a scroll request. What native gets is read from the batches, never from a queue.

const source = `import React, { StrictMode, startTransition, useState } from "react";
import * as dekto from "./src/index.ts";
const h = React.createElement;
let set, handler;
const renders = { app: 0 };
function App({ first }) {
  renders.app++;
  const [build, update] = useState(() => first);
  set = (next) => update(() => next);
  return h(dekto.View, { onPress: () => handler() }, build(h, dekto));
}
globalThis.api = {
  renders, startTransition,
  mount(first, strict) { dekto.createRoot(0).render(strict ? h(StrictMode, null, h(App, { first })) : h(App, { first })); },
  set: (next) => set(next),
  onPress(next) { handler = next; },
};`;

const development = await compile(source);

/** Builds the app's content with the realm's own React and package. */
type Build = (
  h: typeof createElement,
  dekto: typeof import("./index.js"),
) => ReactNode;

interface Api {
  readonly renders: { app: number };
  startTransition: typeof startTransition;
  mount(first: Build, strict: boolean): void;
  set(next: Build): void;
  onPress(next: () => void): void;
}

/** Mounts `first` under a pressable View in the root. */
function start(first: Build, { strict = false, code = development } = {}) {
  const realm = createRealm(code);
  const api = realm.globals.api as Api;
  // Read by the renderer when it makes its first root: React asks for a microtask for every
  // update it is given, so a call that asks for none has made no commit.
  const microtasks = vi.fn(
    realm.globals.queueMicrotask as (callback: () => void) => void,
  );
  realm.globals.queueMicrotask = microtasks;
  api.mount(first, strict);
  realm.drain();
  const app = opsOf(realm.batches[0], "create")[0]?.id ?? 0;
  /** Runs `call`, then returns the batches it brought about. */
  function sent(call: () => void): Batch["ops"][] {
    const before = realm.batches.length;
    call();
    realm.drain();
    return realm.batches.slice(before).map(({ ops }) => ops);
  }
  return {
    ...realm,
    api,
    microtasks,
    sent,
    show: (next: Build) => sent(() => api.set(next)),
    /** Runs `handler` inside one native press, and returns the batches that follow. */
    press: (handler: () => void) =>
      sent(() => {
        api.onPress(handler);
        realm.deliver({ node: app, kind: "press", priority: "discrete" });
      }),
    /** The id of the latest element created with `props` among its wire props. */
    find(props: object): number {
      const ids = realm.batches.flatMap((batch) =>
        [...createdProps(batch)]
          .filter(([, created]) =>
            Object.entries(props).every(([key, value]) =>
              Object.is(created[key], value),
            ),
          )
          .map(([id]) => id),
      );
      const id = ids.at(-1);
      if (id === undefined) throw new Error(`no ${JSON.stringify(props)}`);
      return id;
    },
  };
}

/** An object ref, and the handle it holds. */
function scrollRef() {
  const ref: { current: ScrollViewHandle | null } = { current: null };
  return {
    ref,
    get handle(): ScrollViewHandle {
      if (!ref.current) throw new Error("the ScrollView gave its ref nothing");
      return ref.current;
    },
  };
}

/** A mounted ScrollView with a ref, and what its requests send. */
function scroller(props: object = {}, options: { strict?: boolean } = {}) {
  const held = scrollRef();
  const { ref } = held;
  const runtime = start(
    (h, { ScrollView }) => h(ScrollView, { ref, ...props }),
    options,
  );
  const id = runtime.find({
    scroll: "horizontal" in props ? "horizontal" : "vertical",
  });
  return { ...runtime, ref, id, handle: held.handle };
}

/** What `call` throws, as text: its class belongs to the realm. */
function thrown(call: () => void): string {
  try {
    call();
  } catch (error) {
    return String(error);
  }
  return "nothing";
}

const kinds = (batches: readonly (readonly Op[])[]) =>
  batches.map((ops) => ops.map(({ op }) => op));

describe.each([
  ["plain", false],
  ["StrictMode", true],
])("a ScrollView's handle (%s)", (_mode, strict) => {
  test("scrollTo sends one request alone, and renders nothing of the app", () => {
    const { handle, id, sent, api, show } = scroller({}, { strict });
    const renders = api.renders.app;
    expect(sent(() => handle.scrollTo({ y: 120 }))).toEqual([
      [{ op: "scroll_list", id, offset: 120 }],
    ]);
    expect(sent(() => handle.scrollToEnd())).toEqual([
      [{ op: "scroll_list", id, end: true }],
    ]);
    expect(api.renders.app).toBe(renders);
    // Nothing is kept for a later commit.
    expect(kinds(show((h, { Text }) => h(Text, null, "gone")))).toEqual([
      ["remove", "destroy", "create", "create", "append", "append"],
    ]);
  });

  test("a state change, scrollToEnd() and focus() of one handler are one batch in that order", () => {
    const view = scrollRef();
    const field: { current: ViewHandle | null } = { current: null };
    const chat =
      (lines: readonly string[]): Build =>
      (h, { ScrollView, Text, TextInput }) => [
        h(
          ScrollView,
          { key: "view", ref: view.ref },
          lines.map((line) => h(Text, { key: line }, line)),
        ),
        h(TextInput, { key: "field", ref: field }),
      ];
    const { press, api, find, errors } = start(chat(["a"]), { strict });
    const batches = press(() => {
      view.handle.scrollToEnd();
      field.current?.focus();
      api.set(chat(["a", "b"]));
    });
    expect(kinds(batches)).toEqual([
      ["create", "create", "append", "append", "scroll_list", "focus"],
    ]);
    expect(batches[0]?.at(-2)).toEqual({
      op: "scroll_list",
      id: find({ scroll: "vertical" }),
      end: true,
    });
    expect(errors).toEqual([]);
  });

  test("the last request of one ScrollView wins, and each ScrollView has its own", () => {
    const first = scrollRef();
    const second = scrollRef();
    const { press, batches } = start(
      (h, { ScrollView }) => [
        h(ScrollView, { key: "first", ref: first.ref }),
        h(ScrollView, { key: "second", ref: second.ref, horizontal: true }),
      ],
      { strict },
    );
    const [, a, , b] = opsOf(batches[0], "create").map(({ id }) => id);
    const request = (call: () => void) => press(call)[0];
    expect(
      request(() => {
        first.handle.scrollToEnd({ animated: true });
        second.handle.scrollTo({ x: 5 });
        first.handle.scrollTo({ y: 1 });
      }),
    ).toEqual([
      { op: "scroll_list", id: a, offset: 1 },
      { op: "scroll_list", id: b, offset: 5 },
    ]);
    expect(
      request(() => {
        first.handle.scrollTo({ y: 1 });
        first.handle.scrollToEnd();
      }),
    ).toEqual([{ op: "scroll_list", id: a, end: true }]);
  });

  test("a request in a transition goes with the transition's commit", () => {
    const { handle, press, api, ref } = scroller({}, { strict });
    const wider: Build = (h, { ScrollView }) =>
      h(ScrollView, { ref, style: { width: 10 } });
    expect(
      kinds(
        press(() =>
          api.startTransition(() => {
            handle.scrollToEnd();
            api.set(wider);
          }),
        ),
      ),
    ).toEqual([["patch", "scroll_list"]]);
  });

  test("a handle kept after unmount does nothing, whatever it is given", () => {
    const { handle, ref, press, show, sent, api, microtasks, errors } =
      scroller({}, { strict });
    // Unmounted by the same handler: core would refuse a request for a destroyed View.
    expect(
      kinds(
        press(() => {
          handle.scrollToEnd();
          api.set(() => null);
        }),
      ),
    ).toEqual([["remove", "destroy"]]);
    expect(ref.current).toBeNull();
    microtasks.mockClear();
    handle.scrollTo({ y: Number.NaN });
    handle.scrollTo({ y: 5 });
    handle.scrollToEnd();
    expect(microtasks).not.toHaveBeenCalled();
    expect(sent(() => {})).toEqual([]);
    expect(kinds(show((h, { Text }) => h(Text)))).toEqual([
      ["create", "append"],
    ]);
    expect(errors).toEqual([]);
  });

  test("a ScrollView keeps one handle, which follows a change of axis", () => {
    const held: (ScrollViewHandle | null)[] = [];
    const build =
      (horizontal: boolean): Build =>
      (h, { ScrollView }) =>
        // A new callback each render, so React attaches the ref again.
        h(ScrollView, {
          horizontal,
          ref: (handle) => {
            held.push(handle);
          },
        });
    const { press, api, sent, find } = start(build(false), { strict });
    const id = find({ scroll: "vertical" });
    const handle = held.at(-1);
    if (!handle) throw new Error("no handle");
    expect(sent(() => handle.scrollTo({ x: 1, y: 2 }))).toEqual([
      [{ op: "scroll_list", id, offset: 2 }],
    ]);
    // The call reads the axis of the moment, though the batch changes it first.
    expect(
      press(() => {
        api.set(build(true));
        handle.scrollTo({ x: 1, y: 2 });
      })[0]?.at(-1),
    ).toEqual({ op: "scroll_list", id, offset: 2 });
    expect(new Set(held)).toEqual(new Set([handle, null]));
    expect(sent(() => handle.scrollTo({ x: 1, y: 2 }))).toEqual([
      [{ op: "scroll_list", id, offset: 1 }],
    ]);
  });
});

describe("what scrollTo sends", () => {
  test.each([
    ["nothing for false", false, {}],
    ["true", true, { animated: true }],
    // Native decodes the field strictly, and refusing it would end the app.
    ["true for an untyped truthy value", 1, { animated: true }],
    ["nothing for null", null, {}],
  ])("animated: %s", (_name, value, expected) => {
    const { handle, id, sent } = scroller();
    const animated = value as boolean;
    expect(sent(() => handle.scrollTo({ y: 3, animated }))).toEqual([
      [{ op: "scroll_list", id, offset: 3, ...expected }],
    ]);
    expect(sent(() => handle.scrollToEnd({ animated }))).toEqual([
      [{ op: "scroll_list", id, end: true, ...expected }],
    ]);
  });

  test.each([
    ["a negative number", -8, 0],
    ["negative zero", -0, 0],
    ["a fraction", 0.5, 0.5],
    ["the most native takes", MAX_SCROLL_OFFSET, MAX_SCROLL_OFFSET],
    ["more than native takes", Number.MAX_VALUE, MAX_SCROLL_OFFSET],
  ])("%s", (_name, value, offset) => {
    const vertical = scroller();
    expect(vertical.sent(() => vertical.handle.scrollTo({ y: value }))).toEqual(
      [[{ op: "scroll_list", id: vertical.id, offset }]],
    );
    const horizontal = scroller({ horizontal: true });
    expect(
      horizontal.sent(() => horizontal.handle.scrollTo({ x: value })),
    ).toEqual([[{ op: "scroll_list", id: horizontal.id, offset }]]);
  });

  test.each([
    Number.NaN,
    Number.POSITIVE_INFINITY,
    Number.NEGATIVE_INFINITY,
    "5",
    null,
  ])("%s throws a TypeError for either axis and sends nothing", (value) => {
    const { handle, sent } = scroller();
    const number = value as number;
    expect(
      sent(() => {
        expect(thrown(() => handle.scrollTo({ y: number }))).toBe(
          "TypeError: scrollTo y must be a finite number",
        );
        expect(thrown(() => handle.scrollTo({ x: number, y: 1 }))).toBe(
          "TypeError: scrollTo x must be a finite number",
        );
      }),
    ).toEqual([]);
  });

  test("without a value for its own axis nothing moves, and an earlier request stays", () => {
    const { handle, id, sent, microtasks } = scroller();
    microtasks.mockClear();
    handle.scrollTo({ x: 5 });
    handle.scrollTo({ animated: true });
    expect(microtasks).not.toHaveBeenCalled();
    expect(
      sent(() => {
        handle.scrollToEnd();
        handle.scrollTo({ x: 5 });
      }),
    ).toEqual([[{ op: "scroll_list", id, end: true }]]);
  });

  test("untyped props cannot give a ScrollView two axes, which would end the app", () => {
    const { handle, id, sent, batches } = scroller({ scroll: "both" });
    expect(createdProps(batches[0]).get(id)?.scroll).toBe("vertical");
    expect(sent(() => handle.scrollTo({ x: 1, y: 2 }))).toEqual([
      [{ op: "scroll_list", id, offset: 2 }],
    ]);
  });
});

test("the handle has its two methods and nothing else", () => {
  const { handle } = scroller();
  expect(Reflect.ownKeys(handle).sort()).toEqual(["scrollTo", "scrollToEnd"]);
  for (const value of Object.values(handle))
    expect(typeof value).toBe("function");
});

test("a ref callback's cleanup runs in place of the call with null", () => {
  const calls: unknown[] = [];
  const ref = (handle: ScrollViewHandle | null) => {
    calls.push(handle);
    return () => {
      calls.push("cleanup");
    };
  };
  const { show } = start((h, { ScrollView }) => h(ScrollView, { ref }));
  show(() => null);
  expect(calls).toEqual([expect.any(Object), "cleanup"]);
});

const FRAME = { x: 1, y: -8.5, width: 320, height: 48 };
const layout = (node: number): Event => ({
  node,
  kind: "layout_change",
  ...FRAME,
  priority: "continuous",
});
const atEnd = (node: number, at_end: boolean): Event => ({
  node,
  kind: "at_end_change",
  at_end,
  priority: "continuous",
});

describe("onLayout", () => {
  const HOSTS: readonly (readonly [string, Build])[] = [
    ["View", (h, { View }) => h(View, { onLayout })],
    ["Text", (h, { Text }) => h(Text, { onLayout })],
    [
      "Image",
      (h, { Image }) => h(Image, { onLayout, source: { bundle: "a.png" } }),
    ],
    ["TextInput", (h, { TextInput }) => h(TextInput, { onLayout })],
    [
      "multiline TextInput",
      (h, { TextInput }) => h(TextInput, { onLayout, multiline: true }),
    ],
    ["Pressable", (h, { Pressable }) => h(Pressable, { onLayout })],
    ["ScrollView", (h, { ScrollView }) => h(ScrollView, { onLayout })],
  ];
  const seen: LayoutEvent[] = [];
  function onLayout(event: LayoutEvent): void {
    seen.push(event);
  }

  test.each(HOSTS)("of %s gets React Native's event shape", (name, build) => {
    seen.length = 0;
    const { batches, find, event } = start(build);
    const declaring = [...createdProps(batches[0])].filter(
      ([, props]) => props.layout_change !== undefined,
    );
    // One element, and for a ScrollView it is the viewport.
    expect(declaring).toHaveLength(1);
    const id = find({ layout_change: true });
    if (name === "ScrollView") expect(find({ scroll: "vertical" })).toBe(id);
    event(layout(id));
    expect(seen).toEqual([{ nativeEvent: { layout: FRAME } }]);
  });

  test("a changed callback sends nothing and the latest one runs; only its presence is sent", () => {
    const calls: string[] = [];
    const build =
      (name: string | null): Build =>
      (h, { View }) =>
        h(View, {
          accessibilityLabel: "box",
          ...(name === null
            ? {}
            : {
                onLayout: () => {
                  calls.push(name);
                },
              }),
        });
    const { show, find, event } = start(build("first"));
    const id = find({ layout_change: true });
    expect(show(build("second"))).toEqual([]);
    event(layout(id));
    expect(calls).toEqual(["second"]);
    const patched = (value: boolean) => [
      [{ op: "patch", id, props: { layout_change: { set: value } } }],
    ];
    expect(show(build(null))).toEqual(patched(false));
    // Posted before native had that patch.
    event(layout(id));
    expect(calls).toEqual(["second"]);
    expect(show(build("third"))).toEqual(patched(true));
  });

  test("a Text inside a Text is warned about in development, each time it asks", () => {
    const warning = [
      "Text: onLayout is never called on a Text inside a Text; put it on the outer one",
    ];
    const nested =
      (outer: object, inner: object): Build =>
      (h, { Text }) =>
        h(Text, outer, h(Text, inner, "span"));
    const { show, warnings } = start(nested({}, { onLayout }));
    expect(warnings).toEqual([warning]);
    show(nested({}, { onLayout: () => {} }));
    expect(warnings).toHaveLength(1);
    show(nested({ onLayout }, {}));
    expect(warnings).toHaveLength(1);
    show(nested({}, { onLayout }));
    expect(warnings).toEqual([warning, warning]);
  });

  test("a production bundle neither warns nor carries the text", async () => {
    const code = await compile(source, { production: true, minify: true });
    const { warnings, find } = start(
      (h, { Text }) => h(Text, null, h(Text, { onLayout }, "span")),
      { code },
    );
    expect(find({ layout_change: true })).toBeGreaterThan(0);
    expect(warnings).toEqual([]);
    expect(development).toContain("is never called on a Text");
    expect(code).not.toContain("is never called on a Text");
    expect((await measure(MINIMAL_APP)).code).not.toContain(
      "is never called on a Text",
    );
  });
});

describe("a List that stays at its end", () => {
  const LISTS = ["List", "SectionList"] as const;
  const build =
    (kind: (typeof LISTS)[number], props: object): Build =>
    (h, { List, SectionList, View }) => {
      const common = {
        estimatedItemExtent: 20,
        keyExtractor: String,
        renderItem: () => h(View, {}),
        ...props,
      };
      return kind === "List"
        ? h(List<string>, { data: ["a", "b"], ...common })
        : h(SectionList<string>, {
            sections: [{ key: "only", data: ["a", "b"] }],
            ...common,
          });
    };

  test.each(LISTS)("%s declares both props, and each change of one", (kind) => {
    const { batches, show } = start(
      build(kind, { stickToEnd: true, onAtEndChange: () => {} }),
    );
    const declared = [...createdProps(batches[0])].flatMap(([node, props]) =>
      props.list ? [{ node, props }] : [],
    );
    expect(declared).toHaveLength(1);
    const { node, props } = declared[0] ?? { node: 0, props: {} };
    expect(props).toMatchObject({
      list: { stick_to_end: true },
      at_end_change: true,
    });
    // The list's own declaration says it, and not a ScrollView's prop on its host.
    expect(props).not.toHaveProperty("stick_to_end");
    const [[without] = []] = show(
      build(kind, { stickToEnd: false, onAtEndChange: () => {} }),
    );
    expect(without).toMatchObject({ op: "patch", id: node });
    expect(JSON.stringify(without)).not.toContain("stick_to_end");
    expect(show(build(kind, {}))).toEqual([
      [{ op: "patch", id: node, props: { at_end_change: { set: false } } }],
    ]);
    const [[again] = []] = show(build(kind, { stickToEnd: true }));
    expect(again).toMatchObject({
      op: "patch",
      id: node,
      props: { list: { set: { stick_to_end: true } } },
    });
  });

  test("onAtEndChange gets each answer, and a changed callback sends nothing", () => {
    const calls: unknown[] = [];
    const named = (name: string) =>
      build("List", {
        onAtEndChange: (value: boolean) => calls.push([name, value]),
      });
    const { show, find, event } = start(named("first"));
    const id = find({ at_end_change: true });
    event(atEnd(id, false));
    expect(show(named("second"))).toEqual([]);
    event(atEnd(id, true));
    expect(calls).toEqual([
      ["first", false],
      ["second", true],
    ]);
  });
});

describe("a ScrollView that stays at its end", () => {
  const build =
    (props: object): Build =>
    (h, { ScrollView }) =>
      h(ScrollView, { accessibilityLabel: "log", ...props });

  test("declares stickToEnd and onAtEndChange on its viewport, each alone too", () => {
    const { batches, show, find } = start(
      build({ stickToEnd: true, onAtEndChange: () => {} }),
    );
    const id = find({ scroll: "vertical" });
    const declared = [...createdProps(batches[0])].flatMap(([node, props]) =>
      "stick_to_end" in props || "at_end_change" in props
        ? [[node, props.stick_to_end, props.at_end_change]]
        : [],
    );
    expect(declared).toEqual([[id, true, true]]);
    expect(show(build({ stickToEnd: false, onAtEndChange: () => {} }))).toEqual(
      [[{ op: "patch", id, props: { stick_to_end: { set: false } } }]],
    );
    expect(show(build({ stickToEnd: true }))).toEqual([
      [
        {
          op: "patch",
          id,
          props: { stick_to_end: { set: true }, at_end_change: { set: false } },
        },
      ],
    ]);
  });

  test("onAtEndChange gets each answer, and a changed callback sends nothing", () => {
    const calls: unknown[] = [];
    const named = (name: string) =>
      build({ onAtEndChange: (value: boolean) => calls.push([name, value]) });
    const { show, find, event } = start(named("first"));
    const id = find({ at_end_change: true });
    event(atEnd(id, false));
    expect(show(named("second"))).toEqual([]);
    event(atEnd(id, true));
    expect(calls).toEqual([
      ["first", false],
      ["second", true],
    ]);
  });

  test("an event of an interest the element gave up runs nothing, and the other goes on", () => {
    const calls: string[] = [];
    const onLayout = () => calls.push("layout");
    const onAtEndChange = () => calls.push("atEnd");
    const { show, find, event, errors } = start(
      build({ onLayout, onAtEndChange }),
    );
    const id = find({ at_end_change: true });
    const both = () => {
      calls.length = 0;
      event(layout(id));
      event(atEnd(id, false));
      return [...calls];
    };
    expect(both()).toEqual(["layout", "atEnd"]);
    show(build({ onLayout }));
    expect(both()).toEqual(["layout"]);
    show(build({ onAtEndChange }));
    expect(both()).toEqual(["atEnd"]);
    show(build({}));
    expect(both()).toEqual([]);
    show(() => null);
    expect(both()).toEqual([]);
    expect(errors).toEqual([]);
  });
});

test("a frame and an answer posted just before a hide still arrive, for native will not repeat them", () => {
  const calls: string[] = [];
  const build =
    (hidden: boolean): Build =>
    (h, { ScrollView, View }) =>
      h(
        View,
        { hidden },
        h(ScrollView, {
          onLayout: () => calls.push("layout"),
          onAtEndChange: () => calls.push("atEnd"),
        }),
      );
  const { show, find, event } = start(build(false));
  const id = find({ at_end_change: true });
  show(build(true));
  event(layout(id));
  event(atEnd(id, false));
  expect(calls).toEqual(["layout", "atEnd"]);
});

describe("an untyped prop native would refuse", () => {
  const CASES: readonly (readonly [string, object, object, string])[] = [
    ["ActivityIndicator", {}, { onLayout() {} }, "onLayout"],
    ["Slider", { slider: {} }, { onLayout() {} }, "onLayout"],
    ["Stepper", { stepper: {} }, { onLayout() {} }, "onLayout"],
    ["Text", {}, { stickToEnd: true }, "stickToEnd or focusRing"],
    ["TextInput", {}, { onAtEndChange() {} }, "stickToEnd or focusRing"],
    ["Slider", { slider: {} }, { focusRing: true }, "stickToEnd or focusRing"],
  ];

  test.each(CASES)(
    "%s %j refuses it at render and on update",
    (type, props, extra, name) => {
      const message = `${type} does not support ${name}`;
      const mounting = start((h) => h(type, { ...props, ...extra }));
      expect(mounting.uncaught.map((error) => error.message)).toEqual([
        message,
      ]);
      expect(mounting.batches).toEqual([]);
      const updating = start((h) => h(type, props));
      updating.show((h) => h(type, { ...props, ...extra }));
      expect(updating.uncaught.map((error) => error.message)).toEqual([
        message,
      ]);
      expect(
        updating.batches.flatMap((batch) => opsOf(batch, "patch")),
      ).toEqual([]);
    },
  );

  test("false and null are absence", () => {
    const { uncaught } = start((h) =>
      h("Slider", {
        slider: {},
        onLayout: null,
        stickToEnd: false,
        focusRing: false,
      }),
    );
    expect(uncaught).toEqual([]);
  });
});

test("a transcript with its handle, its end and its layout (golden)", () => {
  const view = scrollRef();
  const field: { current: ViewHandle | null } = { current: null };
  const nothing = () => {};
  const chat =
    (lines: readonly string[], props: object): Build =>
    (h, { ScrollView, Text, TextInput, View }) => [
      h(
        ScrollView,
        { key: "view", ref: view.ref, ...props },
        lines.map((line) => h(Text, { key: line, onLayout: nothing }, line)),
      ),
      h(
        View,
        { key: "composer", onLayout: nothing },
        h(TextInput, { ref: field, onLayout: nothing }),
      ),
    ];
  const following = { stickToEnd: true, onAtEndChange: nothing };
  const { press, show, api, batches } = start(chat(["a"], following));
  press(() => {
    api.set(chat(["a", "b"], following));
    view.handle.scrollToEnd();
    field.current?.focus();
  });
  press(() => view.handle.scrollTo({ y: 0, animated: true }));
  show(chat(["a", "b"], { onLayout: nothing }));
  // The request is judged against the tree after the batch, which scrolls the other axis.
  press(() => {
    api.set(chat(["b"], { horizontal: true }));
    view.handle.scrollToEnd({ animated: true });
  });
  press(() => {
    view.handle.scrollTo({ x: 12 });
    api.set(() => null);
  });
  expectGolden("scroll-and-layout", batches);
});
