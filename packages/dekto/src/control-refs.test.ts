import { describe, expect, test } from "vitest";
import { opsOf } from "./batch-ops.test-helper.js";
import { createdViews } from "./batch-styles.test-helper.js";
import type { ViewHandle } from "./focus-props.js";
import { anchorNode, onlyLayer } from "./layer.test-helper.js";
import type { Event, Props } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// CTL-1's handles on the controls built from host elements. focus-handles.test.ts has what a
// handle does; this file has which element each control's handle acts on.

const script = await compile(`import React from "react";
import * as dekto from "./src/index.ts";
const root = dekto.createRoot(0);
const item = (value) => React.createElement(dekto.Picker.Item, { key: value, value, label: value });
globalThis.api = {
  show(name, props) {
    const children = name === "Picker" ? ["One", "Two"].map(item) : undefined;
    const element = React.createElement(dekto[name], props, children);
    root.render(React.createElement(React.StrictMode, null, element));
  },
  clear() { root.render(null); },
};`);

interface Api {
  show(name: string, props: object): void;
  clear(): void;
}

function start() {
  const realm = createRealm(script, { environmentService: true });
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    errors: realm.errors,
    warnings: realm.warnings,
    event: realm.event,
    show(name: string, props: object) {
      api.show(name, props);
      realm.drain();
    },
    clear() {
      api.clear();
      realm.drain();
    },
    signal(node: number, kind: "focus" | "blur" | "press") {
      realm.event({ node, kind, priority: "discrete" });
    },
    key(node: number, key: string) {
      const event: Event = {
        node,
        kind: "key_down",
        priority: "discrete",
        key,
        modifiers: {
          control: false,
          alt: false,
          shift: false,
          platform: false,
          function: false,
        },
        repeat: false,
      };
      realm.event(event);
    },
    /** Runs `call`, then returns the focus requests of the batches it brought about. */
    requests(call: () => void): { id: number; focused: boolean }[] {
      const before = realm.batches.length;
      call();
      realm.drain();
      return realm.batches
        .slice(before)
        .flatMap((batch) => opsOf(batch, "focus"))
        .map(({ id, focused }) => ({ id, focused }));
    },
  };
}
type Runtime = ReturnType<typeof start>;

/** What these tests read of an element, whatever its kind. */
type TargetProps = Pick<Props, "focusable" | "accessibility">;

/** The kind and the props of the element created with `id`. */
function element(runtime: Runtime, id: number) {
  for (const batch of runtime.batches)
    for (const op of opsOf(batch, "create")) {
      if (op.id !== id) continue;
      const [entry] = Object.entries(op.kind) as [string, TargetProps][];
      if (entry) return { kind: entry[0], props: entry[1] };
    }
  throw new Error(`no element ${id}`);
}

/** Shows a control with an object ref, and returns its handle. */
function held(runtime: Runtime, name: string, props: object): ViewHandle {
  const ref: { current: ViewHandle | null } = { current: null };
  runtime.show(name, { ...props, ref });
  if (!ref.current) throw new Error(`${name} gave its ref no handle`);
  return ref.current;
}

/** Calls `focus()` and returns the one element it asks native for. */
function aimedAt(runtime: Runtime, handle: ViewHandle): number {
  const requests = runtime.requests(() => handle.focus());
  expect(requests).toEqual([{ id: expect.any(Number), focused: true }]);
  return requests[0]?.id ?? 0;
}

interface Control {
  readonly name: string;
  readonly title?: string;
  readonly props: object;
  /** The kind and accessibility role of the element its handle acts on. */
  readonly kind: string;
  readonly role?: string;
  /** The props that disable the control, if it can be. */
  readonly disabled?: object;
  readonly hides?: true;
}

const CONTROLS: readonly Control[] = [
  {
    name: "Button",
    props: { title: "Save" },
    kind: "view",
    role: "button",
    disabled: { disabled: true },
  },
  {
    name: "Checkbox",
    props: { value: true },
    kind: "view",
    role: "checkbox",
    disabled: { disabled: true },
  },
  {
    name: "Switch",
    props: { value: true },
    kind: "view",
    role: "switch",
    disabled: { disabled: true },
  },
  {
    name: "Picker",
    props: { selectedValue: "One" },
    kind: "view",
    role: "combobox",
    disabled: { enabled: false },
  },
  {
    name: "SegmentedControl",
    props: { values: ["One", "Two"], selectedIndex: 1 },
    kind: "view",
    role: "radio",
    disabled: { enabled: false },
  },
  {
    name: "SearchField",
    props: {},
    kind: "text_input",
    role: "searchbox",
    hides: true,
  },
  {
    name: "ComboBox",
    props: { items: ["One", "Two"] },
    kind: "text_input",
    hides: true,
  },
  {
    name: "Slider",
    props: {},
    kind: "slider",
    disabled: { disabled: true },
    hides: true,
  },
  {
    name: "Stepper",
    props: { accessibilityLabel: "Count" },
    kind: "stepper",
    disabled: { disabled: true },
    hides: true,
  },
  {
    name: "DatePicker",
    props: { accessibilityLabel: "Due" },
    kind: "stepper",
    disabled: { disabled: true },
    hides: true,
  },
  {
    name: "DatePicker",
    title: "DatePicker with its calendar",
    props: { accessibilityLabel: "Due", calendarOverlay: true },
    kind: "stepper",
    disabled: { disabled: true },
    hides: true,
  },
];

describe.each(
  CONTROLS.map((control) => ({
    ...control,
    title: control.title ?? control.name,
  })),
)("a ref on $title", ({ name, props, kind, role, disabled, hides }) => {
  test("holds a handle that acts on the element that takes focus", () => {
    const runtime = start();
    const handle = held(runtime, name, props);
    const id = aimedAt(runtime, handle);
    const target = element(runtime, id);
    expect(target.kind).toBe(kind);
    // A click focuses a field, a slider and a stepper, and none of the others (HUE-1).
    expect(target.props.focusable).toBe(kind === "view" ? "keyboard" : true);
    expect(target.props.accessibility?.role).toBe(role);
    expect(handle.isFocused()).toBe(false);
    runtime.signal(id, "focus");
    expect(handle.isFocused()).toBe(true);
    expect(runtime.requests(() => handle.blur())).toContainEqual({
      id,
      focused: false,
    });
    runtime.signal(id, "blur");
    expect(handle.isFocused()).toBe(false);
    expect(runtime.errors).toEqual([]);
    expect(runtime.warnings).toEqual([]);
  });

  if (disabled)
    test("holds one while it is disabled, on an element native refuses", () => {
      const runtime = start();
      const handle = held(runtime, name, { ...props, ...disabled });
      const target = element(runtime, aimedAt(runtime, handle));
      expect(target.kind).toBe(kind);
      expect(target.props.focusable ?? false).toBe(false);
      expect(runtime.errors).toEqual([]);
      expect(runtime.warnings).toEqual([
        [expect.stringContaining("focus() and autoFocus do nothing on an")],
      ]);
    });

  if (hides)
    test("holds one while it is hidden, and the same one once it is shown", () => {
      const runtime = start();
      const ref: { current: ViewHandle | null } = { current: null };
      runtime.show(name, { ...props, hidden: true, ref });
      const handle = ref.current;
      if (!handle) throw new Error("no handle while hidden");
      const id = aimedAt(runtime, handle);
      expect(element(runtime, id).kind).toBe(kind);
      runtime.show(name, { ...props, hidden: false, ref });
      expect(ref.current).toBe(handle);
      expect(aimedAt(runtime, handle)).toBe(id);
      expect(runtime.errors).toEqual([]);
      expect(runtime.warnings).toEqual([]);
    });
});

// Button hands its ref to a host element; SegmentedControl fills it with a handle of its own.
describe.each([
  ["Button", { title: "Save" }],
  ["SegmentedControl", { values: ["One", "Two"] }],
])("the forms of ref on %s", (name, props) => {
  test("an object ref is cleared when the control goes", () => {
    const runtime = start();
    const ref: { current: ViewHandle | null } = { current: null };
    runtime.show(name, { ...props, ref });
    const handle = ref.current;
    expect(handle).not.toBeNull();
    runtime.clear();
    expect(ref.current).toBeNull();
    expect(runtime.requests(() => handle?.focus())).toEqual([]);
    expect(handle?.isFocused()).toBe(false);
  });

  test("a callback ref is called with the handle, then with null", () => {
    const runtime = start();
    const calls: (ViewHandle | null)[] = [];
    const ref = (handle: ViewHandle | null) => {
      calls.push(handle);
    };
    runtime.show(name, { ...props, ref });
    const handle = calls.at(-1);
    expect(handle).toEqual({
      focus: expect.any(Function),
      blur: expect.any(Function),
      isFocused: expect.any(Function),
    });
    const attached = calls.length;
    // The same callback again: React attaches nothing.
    runtime.show(name, { ...props, ref });
    expect(calls).toHaveLength(attached);
    runtime.clear();
    expect(calls.slice(attached)).toEqual([null]);
  });

  test("a new callback each render is called again with the same handle", () => {
    const runtime = start();
    const handles = new Set<ViewHandle>();
    let calls = 0;
    const render = () =>
      runtime.show(name, {
        ...props,
        ref: (handle: ViewHandle | null) => {
          if (!handle) return;
          handles.add(handle);
          calls++;
        },
      });
    render();
    const attached = calls;
    render();
    expect(calls).toBeGreaterThan(attached);
    expect(handles.size).toBe(1);
  });

  test("a callback ref's cleanup runs once, in place of the call with null", () => {
    const runtime = start();
    const calls: string[] = [];
    const ref = (handle: ViewHandle | null) => {
      calls.push(handle ? "attach" : "null");
      return () => {
        calls.push("cleanup");
      };
    };
    runtime.show(name, { ...props, ref });
    expect(calls.at(-1)).toBe("attach");
    const attached = calls.length;
    runtime.clear();
    expect(calls.slice(attached)).toEqual(["cleanup"]);
    expect(calls).not.toContain("null");
  });
});

test.each(["SearchField", "ComboBox"])(
  "autoFocus on %s asks for its text field in the creating batch, once",
  (name) => {
    const runtime = start();
    const props = name === "ComboBox" ? { items: ["One"] } : {};
    runtime.show(name, { ...props, autoFocus: true });
    expect(runtime.batches).toHaveLength(1);
    const requests = opsOf(runtime.batches[0], "focus");
    expect(requests).toEqual([
      { op: "focus", id: expect.any(Number), focused: true },
    ]);
    expect(element(runtime, requests[0]?.id ?? 0).kind).toBe("text_input");
    runtime.show(name, { ...props, autoFocus: true, placeholder: "Find" });
    expect(opsOf(runtime.batches.at(-1), "focus")).toEqual([]);
  },
);

describe("a control that links its own element keeps doing so with an app's ref", () => {
  test("a Picker's trigger opens its menu, anchored to the trigger", () => {
    const runtime = start();
    const handle = held(runtime, "Picker", { selectedValue: "One" });
    const trigger = aimedAt(runtime, handle);
    runtime.signal(trigger, "press");
    const layer = onlyLayer(runtime.batches.at(-1));
    expect(anchorNode(layer.props)).toBe(trigger);
    expect(aimedAt(runtime, handle)).toBe(trigger);
    expect(runtime.errors).toEqual([]);
  });

  test("a ComboBox's field follows its own focus and opens its popup", () => {
    const runtime = start();
    const handle = held(runtime, "ComboBox", { items: ["One", "Two"] });
    const field = aimedAt(runtime, handle);
    runtime.signal(field, "focus");
    expect(handle.isFocused()).toBe(true);
    runtime.key(field, "down");
    expect(onlyLayer(runtime.batches.at(-1)).props.layer).toBeDefined();
    runtime.signal(field, "blur");
    expect(handle.isFocused()).toBe(false);
    expect(runtime.errors).toEqual([]);
  });

  test("a SearchField clears on Escape, and its clear button is not the target", () => {
    const runtime = start();
    const changes: string[] = [];
    const handle = held(runtime, "SearchField", {
      defaultValue: "query",
      onChangeText: (text: string) => changes.push(text),
    });
    const field = aimedAt(runtime, handle);
    expect(element(runtime, field).kind).toBe("text_input");
    runtime.key(field, "escape");
    expect(changes).toEqual([""]);
    expect(aimedAt(runtime, handle)).toBe(field);
    expect(runtime.errors).toEqual([]);
  });

  test("a DatePicker's calendar opens on Return, anchored to the View around the field", () => {
    const runtime = start();
    const handle = held(runtime, "DatePicker", {
      calendarOverlay: true,
      defaultValue: "2026-11-17",
    });
    const field = aimedAt(runtime, handle);
    const [anchor] = createdViews(runtime.batches);
    runtime.key(field, "enter");
    expect(anchorNode(onlyLayer(runtime.batches.at(-1)).props)).toBe(
      anchor?.id,
    );
    expect(runtime.errors).toEqual([]);
  });
});

describe("a SegmentedControl's one handle for its segments", () => {
  const values = [
    "One",
    { label: "Two", enabled: false },
    "Three",
    "Four",
  ] as const;

  /** A control whose ref stays the same object while `update` renders it again. */
  function segmented(props: object) {
    const runtime = start();
    const ref: { current: ViewHandle | null } = { current: null };
    const update = (next: object) =>
      runtime.show("SegmentedControl", { values, ...next, ref });
    update(props);
    const handle = ref.current;
    if (!handle) throw new Error("no handle");
    const segments = createdViews(runtime.batches).filter(
      ({ props: created }) => created.accessibility?.role === "radio",
    );
    const id = (label: string) => {
      const segment = segments.find(
        ({ props: created }) => created.accessibility?.label === label,
      );
      if (!segment) throw new Error(`no segment ${label}`);
      return segment.id;
    };
    return { ...runtime, ref, update, handle, id };
  }

  test.each([
    ["the selected segment", { selectedIndex: 2 }, "Three"],
    ["the first enabled one without a selection", {}, "One"],
    [
      "the first enabled one when the selected one is disabled",
      { selectedIndex: 1 },
      "One",
    ],
    [
      "the first enabled one, not the first",
      { values: [{ label: "One", enabled: false }, "Two"] },
      "Two",
    ],
  ])("focus() goes to %s", (_which, props, label) => {
    const control = segmented(props);
    expect(aimedAt(control, control.handle)).toBe(control.id(label));
    expect(control.warnings).toEqual([]);
  });

  test("the handle stays one object and follows the selection", () => {
    const control = segmented({ selectedIndex: 0 });
    expect(aimedAt(control, control.handle)).toBe(control.id("One"));
    control.update({ selectedIndex: 3 });
    expect(control.ref.current).toBe(control.handle);
    expect(aimedAt(control, control.handle)).toBe(control.id("Four"));
    // Fewer segments, and the selection with them.
    control.update({ values: ["One"] });
    expect(control.ref.current).toBe(control.handle);
    expect(aimedAt(control, control.handle)).toBe(control.id("One"));
    expect(control.requests(() => control.handle.blur())).toEqual([
      { id: control.id("One"), focused: false },
    ]);
  });

  test("isFocused() is about any segment, and focus() leaves focus where it is", () => {
    const control = segmented({ selectedIndex: 0 });
    control.signal(control.id("One"), "focus");
    expect(control.handle.isFocused()).toBe(true);
    // As an arrow key moves it, with the selection unchanged.
    control.signal(control.id("One"), "blur");
    control.signal(control.id("Three"), "focus");
    expect(control.handle.isFocused()).toBe(true);
    expect(aimedAt(control, control.handle)).toBe(control.id("Three"));
    control.signal(control.id("Three"), "blur");
    expect(control.handle.isFocused()).toBe(false);
  });

  test("blur() takes back a focus() of the same handler, and focus() a blur()", () => {
    const control = segmented({ selectedIndex: 2 });
    const { handle, id } = control;
    const both = control.requests(() => {
      handle.focus();
      handle.blur();
    });
    // Native has not said that "Three" has focus yet, so every segment is asked.
    expect(both[0]).toEqual({ id: id("Three"), focused: true });
    expect(both.slice(1)).toEqual(
      ["One", "Two", "Three", "Four"].map((label) => ({
        id: id(label),
        focused: false,
      })),
    );
    expect(
      control
        .requests(() => {
          handle.blur();
          handle.focus();
        })
        .at(-1),
    ).toEqual({ id: id("Three"), focused: true });
  });
});
