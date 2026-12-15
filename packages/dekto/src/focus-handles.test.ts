import { describe, expect, test, vi } from "vitest";
import { MINIMAL_APP, measure } from "./bundle.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { ViewHandle } from "./focus-props.js";
import type { Batch } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// CTL-1's handles and autoFocus on the real reconciler. What a call sends and in which order
// is read from the batches native receives, as `trace` shortens them, never from a queue.

const source = `import React, { StrictMode, Suspense, memo, startTransition, useEffect, useLayoutEffect, useState } from "react";
import { createRoot, Image, Modal, Pressable, Text, TextInput, View, Window } from "./src/index.ts";
import { windowHost } from "./src/renderer.ts";
const h = React.createElement;
const handles = {}, saved = {}, renders = { app: 0, child: 0 };
/** Keeps the handle of every mount and what the ref holds now. */
const track = (name) => (handle) => {
  handles[name] = handle;
  if (handle) saved[name] = handle;
};
const refs = {};
/** A field native can focus, labelled \`name\`, with a ref that keeps its identity. */
const field = (name, props) => h(TextInput, { key: name, accessibilityLabel: name, ref: (refs[name] ??= track(name)), ...props });
const pending = new Promise(() => {});
function Suspend() { throw pending; }
function Throw() { throw Error("render failure"); }
function InEffect({ name, effect }) {
  effect(() => { handles[name].focus(); }, []);
  return field(name);
}
function OnClose({ name, call }) {
  useLayoutEffect(() => () => call(), []);
  return field(name);
}
const scenes = {
  x: () => field("x"),
  layout: () => h(InEffect, { key: "layout", name: "x", effect: useLayoutEffect }),
  passive: () => h(InEffect, { key: "passive", name: "x", effect: useEffect }),
  callback: () => h(TextInput, { key: "callback", accessibilityLabel: "x", ref: (handle) => handle?.focus() }),
  auto: () => field("auto", { autoFocus: true }),
  twoAuto: () => h(View, { key: "two" }, field("first", { autoFocus: true }), field("second", { autoFocus: true })),
  modal: () => h(Modal, { key: "modal", accessibilityLabel: "dialog" }, field("before"), field("auto", { autoFocus: true })),
  window: () => h(Window, { key: "window", title: "w", width: 200, height: 100, onRequestClose() {} }, field("auto", { autoFocus: true })),
  focusesA: () => h(OnClose, { key: "focusesA", name: "x", call: () => saved.a.focus() }),
  focusesItself: () => h(OnClose, { key: "focusesItself", name: "x", call: () => saved.x.focus() }),
  suspend: () => h(Suspend, { key: "suspend" }),
  fail: () => h(Throw, { key: "fail" }),
};
const Child = memo(() => { renders.child++; return h(Text, null, "child"); });
const states = {};
function App({ root }) {
  renders.app++;
  const [state, set] = useState({ label: "0", show: [] });
  states[root] = (patch) => set((last) => ({ ...last, ...patch }));
  const name = root === 0 ? "" : String(root);
  return h(View, { accessibilityLabel: "app" + name, onPress: () => handler() },
    field("a" + name, { placeholder: "a" }), field("b" + name), h(Child), h(Text, null, state.label),
    h(Suspense, { fallback: h(Text, null, "loading") }, state.show.map((scene) => scenes[scene]())));
}
let handler = () => {};
globalThis.api = {
  handles, saved, renders,
  set: (patch, root = 0) => states[root](patch),
  onPress(next) { handler = next; },
  mount(strict, root = 0) { createRoot(root).render(strict ? h(StrictMode, null, h(App, { root })) : h(App, { root })); },
  show(type, props, root = 0) { createRoot(root).render(h({ View, Text, Image, TextInput, Pressable }[type] ?? type, props)); },
  unmount: (root = 0) => createRoot(root).unmount(),
  startTransition,
  committers: () => windowHost().emitter.committers,
  callView: () => View({ autoFocus: true, ref: () => {} }),
};`;

const development = await compile(source);

interface Patch {
  label?: string;
  show?: readonly string[];
}
interface Api {
  /** What each field's ref holds now, by label. */
  readonly handles: Record<string, ViewHandle | null | undefined>;
  /** The last handle each ref held, kept after unmount. */
  readonly saved: Record<string, ViewHandle | undefined>;
  readonly renders: { app: number; child: number };
  set(patch: Patch, root?: number): void;
  onPress(next: () => void): void;
  mount(strict: boolean, root?: number): void;
  show(type: string, props: object, root?: number): void;
  unmount(root?: number): void;
  startTransition(callback: () => void): void;
  /** The dispatches that make React commit, one per live root. */
  committers(): Set<() => void>;
  callView(): unknown;
}

function start(code = development) {
  const realm = createRealm(code, {
    environmentService: true,
    roots: [0, 1],
  });
  const api = realm.globals.api as Api;
  // Read by the renderer when it makes its first root: React asks for a microtask for every
  // update it is given, so a call that asks for none has made no commit.
  const microtasks = vi.fn(
    realm.globals.queueMicrotask as (callback: () => void) => void,
  );
  realm.globals.queueMicrotask = microtasks;
  const names = new Map<number, string>();
  /** The latest element created with each label. */
  const ids = new Map<string, number>();
  let read = 0;
  /** One batch as its labelled creates and destroys, text changes and requests, in order. */
  function shorten(batch: Batch): string[] {
    return batch.ops.flatMap((op) => {
      if (op.op === "create") {
        const props: { accessibility?: { label?: string } } | string =
          Object.values(op.kind)[0];
        const label =
          typeof props === "string" ? undefined : props.accessibility?.label;
        if (label === undefined) return [];
        names.set(op.id, label);
        ids.set(label, op.id);
        return [`create ${label}`];
      }
      if (op.op === "focus")
        return [`${op.focused ? "focus" : "blur"} ${names.get(op.id)}`];
      if (op.op === "destroy")
        return names.has(op.id) ? [`destroy ${names.get(op.id)}`] : [];
      return op.op === "text" ||
        op.op === "append_text" ||
        op.op.endsWith("_window")
        ? [op.op]
        : [];
    });
  }
  /** Drains, then returns the batches sent since the last call. */
  function trace(): string[][] {
    realm.drain();
    const sent = realm.batches.slice(read).map(shorten);
    read = realm.batches.length;
    return sent;
  }
  const id = (name: string): number => {
    const found = ids.get(name);
    if (found === undefined) throw new Error(`no element ${name}`);
    return found;
  };
  const handle = (name: string): ViewHandle => {
    const held = api.handles[name];
    if (!held) throw new Error(`no handle ${name}`);
    return held;
  };
  return {
    ...realm,
    api,
    microtasks,
    id,
    handle,
    trace,
    focus: (name: string) => handle(name).focus(),
    blur: (name: string) => handle(name).blur(),
    /** Runs `handler` inside one native press, and returns the batches that follow. */
    press(handler: () => void): string[][] {
      api.onPress(handler);
      realm.deliver({ node: id("app"), kind: "press", priority: "discrete" });
      return trace();
    },
    signal(name: string, kind: "focus" | "blur") {
      realm.event({ node: id(name), kind, priority: "discrete" });
    },
  };
}

function mounted(strict = false) {
  const runtime = start();
  runtime.api.mount(strict);
  expect(runtime.trace()).toEqual([["create app", "create a", "create b"]]);
  return runtime;
}

describe.each([
  ["plain", false],
  ["StrictMode", true],
])("the order of requests and state (%s)", (_mode, strict) => {
  const setup = () => {
    const runtime = mounted(strict);
    return {
      ...runtime,
      /** Mounts `scenes` in one handler, with `first` called before the state change. */
      show: (scenes: readonly string[], first = () => {}) =>
        runtime.press(() => {
          first();
          runtime.api.set({ show: scenes });
        }),
    };
  };

  test("a state change and focus() of one handler are one batch, state first", () => {
    const { api, focus, press, errors } = setup();
    expect(
      press(() => {
        api.set({ label: "1" });
        focus("a");
      }),
    ).toEqual([["text", "focus a"]]);
    expect(
      press(() => {
        focus("a");
        api.set({ label: "2" });
      }),
    ).toEqual([["text", "focus a"]]);
    expect(errors).toEqual([]);
  });

  test("a request alone is one batch of itself, and renders nothing of the app", () => {
    const { api, focus, blur, press, trace, batches, id } = setup();
    const renders = { ...api.renders };
    expect(press(() => focus("a"))).toEqual([["focus a"]]);
    expect(batches.at(-1)?.ops).toEqual([
      { op: "focus", id: id("a"), focused: true },
    ]);
    // Outside any event, as from a timer.
    blur("a");
    expect(trace()).toEqual([["blur a"]]);
    expect(batches.at(-1)?.ops).toEqual([
      { op: "focus", id: id("a"), focused: false },
    ]);
    expect(api.renders).toEqual(renders);
    // Nothing is kept for a later commit.
    expect(press(() => api.set({ label: "1" }))).toEqual([["text"]]);
  });

  test("a commit without a request sends what it did, and nothing when nothing changed", () => {
    const { api, press, trace, batches } = setup();
    const committed = vi.spyOn(api.committers(), "add");
    expect(press(() => api.set({}))).toEqual([]);
    api.mount(strict);
    expect(trace()).toEqual([]);
    // What asks React for a commit did not render either, so React had none to make.
    expect(committed).not.toHaveBeenCalled();
    expect(batches).toHaveLength(1);
  });

  test.each([
    ["a layout effect", "layout"],
    ["a passive effect", "passive"],
    ["a callback ref", "callback"],
  ])(
    "focus() in %s follows the batch that creates the element",
    (_where, scene) => {
      const { show } = setup();
      expect(show([scene])).toEqual([["create x"], ["focus x"]]);
    },
  );

  test("autoFocus goes in the creating batch, after the creates, and is read once", () => {
    const { api, show, press } = setup();
    expect(show(["auto", "x"])).toEqual([
      ["create auto", "create x", "focus auto"],
    ]);
    expect(press(() => api.set({ label: "1" }))).toEqual([["text"]]);
  });

  test("the last autoFocus created is last, and follows a focus() called before it mounted", () => {
    const { show, focus } = setup();
    expect(show(["twoAuto"], () => focus("a"))).toEqual([
      [
        "create first",
        "create second",
        "focus a",
        "focus first",
        "focus second",
      ],
    ]);
  });

  test("autoFocus is in the batch that opens a Modal", () => {
    const { show } = setup();
    expect(show(["modal"])).toEqual([
      ["create dialog", "create before", "create auto", "focus auto"],
    ]);
  });

  test("focus() outside a transition goes before the transition's commit", () => {
    const { api, focus, press } = setup();
    expect(
      press(() => {
        api.startTransition(() => api.set({ label: "1" }));
        focus("a");
      }),
    ).toEqual([["focus a"], ["text"]]);
  });

  test("focus() inside a transition goes with the transition's commit", () => {
    const { api, focus, press } = setup();
    expect(
      press(() =>
        api.startTransition(() => {
          api.set({ label: "1" });
          focus("a");
        }),
      ),
    ).toEqual([["text", "focus a"]]);
  });

  test("a request in a suspended transition waits for the next commit, in call order", () => {
    const { api, focus, press } = setup();
    expect(
      press(() =>
        api.startTransition(() => {
          api.set({ show: ["suspend"] });
          focus("a");
        }),
      ),
    ).toEqual([]);
    expect(press(() => focus("b"))).toEqual([["focus a", "focus b"]]);
  });

  test("a handle works while a transition is suspended", () => {
    const { api, focus, press } = setup();
    expect(
      press(() => api.startTransition(() => api.set({ show: ["suspend"] }))),
    ).toEqual([]);
    expect(press(() => focus("a"))).toEqual([["focus a"]]);
  });

  test("the last of each element's equal requests stays, in call order", () => {
    const { focus, blur, press } = setup();
    expect(
      press(() => {
        focus("a");
        focus("b");
        blur("a");
      }),
    ).toEqual([["focus a", "focus b", "blur a"]]);
    expect(
      press(() => {
        focus("a");
        focus("b");
        blur("b");
      }),
    ).toEqual([["focus a", "focus b", "blur b"]]);
    expect(
      press(() => {
        focus("a");
        blur("a");
        focus("a");
      }),
    ).toEqual([["blur a", "focus a"]]);
  });

  test("the cleanup of a closing element focuses another in the closing batch", () => {
    const { api, show, press } = setup();
    show(["focusesA"]);
    expect(press(() => api.set({ show: [] }))).toEqual([
      ["destroy x", "focus a"],
    ]);
  });

  test("a request for an element the same commit removes is not sent", () => {
    const { api, show, focus, press, errors } = setup();
    show(["x"]);
    expect(
      press(() => {
        focus("x");
        api.set({ show: [] });
      }),
    ).toEqual([["destroy x"]]);
    // From the element's own cleanup, while React is removing it.
    show(["focusesItself"]);
    expect(press(() => api.set({ show: [] }))).toEqual([["destroy x"]]);
    expect(errors).toEqual([]);
  });

  test("a handle of a <Window> opens focused, works, and stops with the window", () => {
    const { api, show, focus, press } = setup();
    expect(show(["window"])).toEqual([
      ["open_window", "create auto", "focus auto"],
    ]);
    expect(press(() => focus("auto"))).toEqual([["focus auto"]]);
    expect(press(() => api.set({ show: [] }))).toEqual([
      ["destroy auto", "close_window"],
    ]);
    expect(press(() => api.saved.auto?.focus())).toEqual([]);
  });

  test("a handle kept after unmount does nothing, and says the element is not focused", () => {
    const { api, show, signal, handle, press, trace, microtasks } = setup();
    show(["x"]);
    signal("x", "focus");
    const kept = handle("x");
    expect(kept.isFocused()).toBe(true);
    press(() => api.set({ show: [] }));
    expect(api.handles.x).toBeNull();
    expect(kept.isFocused()).toBe(false);
    // Not even an empty commit.
    microtasks.mockClear();
    kept.focus();
    kept.blur();
    expect(microtasks).not.toHaveBeenCalled();
    expect(trace()).toEqual([]);
    // The whole root, with a call after it and a new mount.
    const { a } = api.saved;
    api.unmount();
    expect(trace()).toEqual([["destroy app"]]);
    a?.focus();
    expect(trace()).toEqual([]);
    api.mount(strict);
    expect(trace()).toEqual([["create app", "create a", "create b"]]);
    expect(press(() => handle("a").focus())).toEqual([["focus a"]]);
  });
});

describe("two roots", () => {
  function twoRoots() {
    const runtime = mounted();
    runtime.api.mount(false, 1);
    expect(runtime.trace()).toEqual([
      ["create app1", "create a1", "create b1"],
    ]);
    return runtime;
  }

  test("a request is sent once, whichever root its element is in", () => {
    const { focus, press } = twoRoots();
    expect(press(() => focus("a"))).toEqual([["focus a"]]);
    expect(press(() => focus("a1"))).toEqual([["focus a1"]]);
  });

  test.each([
    ["the first", 0, "a1"],
    ["the second", 1, "a"],
  ])(
    "unmounting %s leaves the other's handles working",
    (_name, root, name) => {
      const { api, focus, trace } = twoRoots();
      api.unmount(root);
      expect(trace()).toHaveLength(1);
      expect(api.committers().size).toBe(1);
      focus(name);
      expect(trace()).toEqual([[`focus ${name}`]]);
    },
  );

  test.each([
    ["the first", 0, "a1"],
    ["the second", 1, "a"],
  ])("%s failing leaves the other's handles working", (_name, root, name) => {
    const { api, focus, trace, uncaught } = twoRoots();
    api.set({ show: ["fail"] }, root);
    expect(trace()).toEqual([[`destroy app${root === 0 ? "" : root}`]]);
    expect(uncaught.map(({ message }) => message)).toEqual(["render failure"]);
    expect(api.committers().size).toBe(1);
    focus(name);
    expect(trace()).toEqual([[`focus ${name}`]]);
  });
});

describe("the handle", () => {
  test.each([
    ["View", {}],
    ["Text", {}],
    ["Image", { source: { bundle: "a.png" } }],
    ["TextInput", {}],
    ["Pressable", {}],
    ["ActivityIndicator", {}],
    ["Slider", { slider: {} }],
    ["Stepper", { stepper: {} }],
  ])(
    "a ref on %s holds one, with its three methods and nothing else",
    (type, props) => {
      const { api, trace, batches } = start();
      const held: (ViewHandle | null)[] = [];
      api.show(type, {
        ...props,
        focusable: true,
        ref: (handle: ViewHandle | null) => {
          held.push(handle);
        },
      });
      trace();
      expect(held).toHaveLength(1);
      const [handle] = held;
      if (!handle) throw new Error("no handle");
      expect(Reflect.ownKeys(handle).sort()).toEqual([
        "blur",
        "focus",
        "isFocused",
      ]);
      for (const value of Object.values(handle))
        expect(typeof value).toBe("function");
      expect(handle.isFocused()).toBe(false);
      handle.focus();
      trace();
      const op = batches[0]?.ops.find((candidate) => candidate.op === "create");
      if (op?.op !== "create") throw new Error("no create");
      expect(batches.at(-1)?.ops).toEqual([
        { op: "focus", id: op.id, focused: true },
      ]);
    },
  );

  test("it is one object for the element's life, and a new key gives a new one", () => {
    const { api, trace } = start();
    const held: ViewHandle[] = [];
    // A new callback each render, so React attaches the ref again.
    const show = (key: string) => {
      api.show("View", {
        key,
        ref: (handle: ViewHandle | null) => {
          if (handle) held.push(handle);
        },
      });
      trace();
    };
    show("one");
    show("one");
    show("two");
    expect(held).toHaveLength(3);
    expect(held[1]).toBe(held[0]);
    expect(held[2]).not.toBe(held[0]);
  });

  test("a View calls no hook for its ref or autoFocus", () => {
    // Outside a render any hook throws.
    expect(() => start().api.callView()).not.toThrow();
  });

  test("isFocused() follows native's events only", () => {
    const { handle, signal, focus, trace } = mounted();
    const both = () => [handle("a").isFocused(), handle("b").isFocused()];
    focus("a");
    expect(both()).toEqual([false, false]);
    trace();
    expect(both()).toEqual([false, false]);
    signal("a", "focus");
    expect(both()).toEqual([true, false]);
    handle("a").blur();
    trace();
    expect(both()).toEqual([true, false]);
    signal("a", "blur");
    signal("b", "focus");
    expect(both()).toEqual([false, true]);
  });
});

describe("the development warning about an element that cannot take focus", () => {
  const MESSAGE =
    "focus() and autoFocus do nothing on an element that is disabled or not focusable";

  test("focus() and autoFocus name the element once, and blur() does not", () => {
    const { api, trace, warnings } = start();
    const refs: { current: ViewHandle | null } = { current: null };
    api.show("View", { ref: refs });
    trace();
    refs.current?.blur();
    trace();
    expect(warnings).toEqual([]);
    refs.current?.focus();
    trace();
    refs.current?.focus();
    trace();
    expect(warnings).toEqual([[`View: ${MESSAGE}`]]);
    api.show("Text", { autoFocus: true });
    trace();
    expect(warnings.slice(1)).toEqual([[`Text: ${MESSAGE}`]]);
  });

  test("a field, and a View made focusable in the same handler, warn nothing", () => {
    const { api, trace, warnings, batches } = start();
    const refs: { current: ViewHandle | null } = { current: null };
    api.show("View", { ref: refs });
    trace();
    api.show("View", { ref: refs, focusable: true });
    refs.current?.focus();
    trace();
    expect(batches.at(-1)?.ops.map(({ op }) => op)).toEqual(["patch", "focus"]);
    api.show("TextInput", { autoFocus: true });
    trace();
    expect(warnings).toEqual([]);
  });

  test("a production bundle neither warns nor carries the text", async () => {
    const production = await compile(source, {
      production: true,
      minify: true,
    });
    const { api, trace, warnings, batches } = start(production);
    const refs: { current: ViewHandle | null } = { current: null };
    api.show("View", { autoFocus: true, ref: refs });
    trace();
    expect(batches[0]?.ops.map(({ op }) => op)).toEqual([
      "create",
      "append",
      "focus",
    ]);
    refs.current?.focus();
    trace();
    expect(batches.at(-1)?.ops.map(({ op }) => op)).toEqual(["focus"]);
    expect(batches).toHaveLength(2);
    expect(warnings).toEqual([]);
    expect(development).toContain(MESSAGE);
    expect(production).not.toContain("do nothing on an element");
    expect((await measure(MINIMAL_APP)).code).not.toContain(
      "do nothing on an element",
    );
  });
});

test("handles and autoFocus (golden)", () => {
  const { api, press, focus, blur, batches } = mounted();
  press(() => focus("a"));
  press(() => {
    api.set({ label: "1" });
    focus("a");
    focus("b");
    blur("a");
  });
  press(() => {
    api.set({ show: ["modal"] });
  });
  press(() => {
    focus("auto");
    api.set({ show: [] });
    focus("b");
  });
  expectGolden("focus-requests", batches);
});
