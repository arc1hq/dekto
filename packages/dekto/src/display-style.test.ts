import { describe, expect, test } from "vitest";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import {
  displayNone,
  normalizeOverlay,
  normalizeStyle,
  type StyleInput,
  type StyleProp,
  StyleSheet,
  type ViewStyle,
} from "./style.js";

// `display` is React Native's spelling of the `hidden` prop: "none" hides the node as
// `hidden` does and "flex" (or no key) leaves it shown. It is no wire field, so the wire
// style never carries it, and an overlay cannot hide a node.

describe("normalizeStyle", () => {
  test.each(["none", "flex"])("display %s sends no style field", (value) => {
    for (const component of ["View", "Text", "TextInput", "Image"])
      expect(normalizeStyle({ display: value } as never, component)).toEqual(
        {},
      );
    expect(
      normalizeStyle({ display: value, width: 4 } as never, "View"),
    ).toEqual({ width: { points: 4 } });
  });

  test.each(["grid", "None", "contents", "", 0, null, false])(
    "display %j is refused with today's wording",
    (value) => {
      expect(() => normalizeStyle({ display: value } as never, "View")).toThrow(
        new TypeError(`View style.display: invalid value ${value}`),
      );
    },
  );

  test("a registered style with display keeps one cached wire style", () => {
    const sheet = StyleSheet.create({ gone: { display: "none", height: 3 } });
    const first = normalizeStyle(sheet.gone, "View");
    expect(first).toEqual({ height: { points: 3 } });
    expect(normalizeStyle(sheet.gone, "View")).toBe(first);
  });
});

describe("displayNone", () => {
  // The flattened style decides, as for every other key.
  const hides = (input: StyleInput<ViewStyle>) =>
    displayNone(normalizeStyle(input, "View"));

  test("reads the flattened style: the last declared value wins", () => {
    expect(hides(undefined)).toBe(false);
    expect(hides({ height: 1 })).toBe(false);
    expect(hides({ display: "none" })).toBe(true);
    expect(hides({ display: "flex" })).toBe(false);
    expect(hides([{ display: "none" }, { height: 1 }])).toBe(true);
    expect(hides([{ display: "none" }, { display: "flex" }])).toBe(false);
    expect(hides([{ display: "flex" }, [false, { display: "none" }]])).toBe(
      true,
    );
    // A later undefined unsets the key, as it does every other style key.
    // The public types reject an explicit undefined (exactOptionalPropertyTypes).
    const unset = { display: undefined } as never;
    expect(hides([{ display: "none" }, [unset]])).toBe(false);
  });

  test("a registered style hides through its cached result", () => {
    const sheet = StyleSheet.create({ gone: { display: "none" } });
    expect(hides(sheet.gone)).toBe(true);
    expect(hides(sheet.gone)).toBe(true);
    expect(displayNone(normalizeStyle(sheet.gone, "Text"))).toBe(true);
  });

  test("an equal wire style that does not declare display does not hide", () => {
    expect(displayNone({})).toBe(false);
  });
});

const overlays = [
  "hoverStyle",
  "pressedStyle",
  "focusStyle",
  "dropStyle",
  "selectedStyle",
  "inactiveStyle",
] as const satisfies readonly Exclude<StyleProp, "style">[];

describe("overlays", () => {
  test.each(overlays)("%s refuses display, whatever its value", (prop) => {
    for (const value of ["none", "flex"])
      expect(() =>
        normalizeOverlay({}, { display: value } as never, "View", prop),
      ).toThrow(new TypeError(`View ${prop}.display: unsupported in ${prop}`));
  });

  test("a registered style used as the base first is still refused as an overlay", () => {
    const sheet = StyleSheet.create({ gone: { display: "none" } });
    expect(normalizeStyle(sheet.gone, "View")).toEqual({});
    expect(() =>
      normalizeOverlay({}, sheet.gone, "View", "hoverStyle"),
    ).toThrow(
      new TypeError("View hoverStyle.display: unsupported in hoverStyle"),
    );
    // In an array too.
    expect(() =>
      normalizeOverlay({}, [{ height: 1 }, sheet.gone], "Text", "focusStyle"),
    ).toThrow(
      new TypeError("Text focusStyle.display: unsupported in focusStyle"),
    );
  });

  test("an overlay completed from a hidden base does not take the base's display", () => {
    const base = { display: "none" as const, padding: 2 };
    expect(
      normalizeOverlay(base, { paddingTop: 4 }, "View", "hoverStyle"),
    ).toEqual({ padding: [4, 2, 2, 2] });
    expect(normalizeOverlay(base, { flex: 1 }, "View", "pressedStyle")).toEqual(
      { grow: 1, shrink: 1, basis: { points: 0 } },
    );
  });

  test("an overlay that unsets display is no display", () => {
    expect(
      normalizeOverlay(
        {},
        { display: undefined } as never,
        "View",
        "hoverStyle",
      ),
    ).toEqual({});
  });
});

// Through the real reconciler and op emitter.
const source = `
import { Activity, Component, createElement as h, useState } from "react";
import { render, Text, View } from "./src/index.ts";
class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? h(Text, null, "fallback") : this.props.children }
}
let set;
let pressed = 0;
function App({ first }) {
  const [state, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(Activity, { mode: state.mode ?? "visible" },
    h(View, { style: { width: 20, ...state.style }, hidden: state.hidden,
      hoverStyle: state.hover, onPress: () => { pressed++ } })));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
  pressed: () => pressed,
};`;
const bundle = await compile(source);

interface State {
  style?: Record<string, unknown>;
  hidden?: boolean;
  hover?: Record<string, unknown>;
  mode?: "visible" | "hidden";
}

interface Api {
  mount(first: State): void;
  set(next: State): void;
  pressed(): number;
}

function play(first: State, ...next: State[]) {
  const realm = createRealm(bundle);
  const api = realm.globals.api as Api;
  api.mount(first);
  realm.drain();
  for (const state of next) {
    api.set(state);
    realm.drain();
  }
  return { realm, api };
}

function ops(batches: readonly Batch[]): Op[] {
  return batches.flatMap((batch) => batch.ops);
}

/** The ops of each batch after the first (the create). */
function later(batches: readonly Batch[]): Op[][] {
  return batches.slice(1).map((batch) => batch.ops);
}

/** The message of what the realm reported; its errors come from another realm. */
function message(reported: unknown): string {
  return typeof reported === "object" && reported !== null
    ? String(Reflect.get(reported, "message"))
    : String(reported);
}

const ID = 65536;
const hide = (set: boolean): Op => ({
  op: "patch",
  id: ID,
  props: { hidden: { set } },
});

describe("the reconciler", () => {
  test("display none creates the node hidden, with no display in its style", () => {
    const { realm } = play({ style: { display: "none" } });
    expect(realm.errors).toEqual([]);
    expect(ops(realm.batches)).toContainEqual({
      op: "create",
      id: ID,
      kind: {
        view: {
          style: { width: { points: 20 } },
          press: true,
          hidden: true,
        },
      },
    });
  });

  test("display flex creates the node shown", () => {
    const { realm } = play({ style: { display: "flex" } });
    expect(realm.errors).toEqual([]);
    const create = ops(realm.batches).find((op) => op.op === "create");
    expect(create).toEqual({
      op: "create",
      id: ID,
      kind: { view: { style: { width: { points: 20 } }, press: true } },
    });
  });

  test("toggling display sends exactly the hidden patch, and an equal render nothing", () => {
    const { realm } = play(
      { style: { display: "none" } },
      { style: { display: "none" } },
      { style: { display: "flex" } },
      { style: {} },
      { style: { display: "none" } },
      {},
    );
    expect(realm.errors).toEqual([]);
    expect(later(realm.batches)).toEqual([
      [hide(false)],
      [hide(true)],
      [hide(false)],
    ]);
  });

  test("the hidden prop and display combine as or", () => {
    const { realm } = play(
      { hidden: true, style: { display: "flex" } },
      // Still hidden by display: nothing to send.
      { hidden: false, style: { display: "none" } },
      { hidden: true, style: { display: "none" } },
      { hidden: true },
      { hidden: false },
    );
    expect(realm.errors).toEqual([]);
    expect(later(realm.batches)).toEqual([[hide(false)]]);
  });

  test("a revealed Activity leaves a display none node hidden", () => {
    const { realm } = play(
      { style: { display: "none" } },
      { style: { display: "none" }, mode: "hidden" },
      { style: { display: "none" }, mode: "visible" },
    );
    expect(realm.errors).toEqual([]);
    const hiddenPatches = ops(realm.batches.slice(1)).filter(
      (op) => op.op === "patch" && op.id === ID,
    );
    expect(hiddenPatches.at(-1)).toEqual(hide(true));
  });

  test("a press on a node hidden by display is dropped", () => {
    const { realm, api } = play({ style: { display: "flex" } });
    realm.deliver({ node: ID, kind: "press", priority: "discrete" });
    realm.drain();
    expect(api.pressed()).toBe(1);
    api.set({ style: { display: "none" } });
    realm.drain();
    realm.deliver({ node: ID, kind: "press", priority: "discrete" });
    realm.drain();
    expect(api.pressed()).toBe(1);
    expect(realm.errors).toEqual([]);
  });

  test("display in an overlay throws at render", () => {
    const { realm } = play({ hover: { display: "none" } });
    expect(realm.errors.map(([, error]) => message(error))).toEqual([
      "View hoverStyle.display: unsupported in hoverStyle",
    ]);
  });

  test("golden: a session that hides and shows a node by display", () => {
    const { realm } = play(
      { style: { display: "none" } },
      { style: { display: "flex" } },
      { style: { display: "none" }, mode: "hidden" },
      { style: { display: "none" }, mode: "visible" },
      { style: { display: "flex" }, hidden: true },
      {},
    );
    expect(realm.errors).toEqual([]);
    expectGolden("display-none", realm.batches);
  });
});
