import { describe, expect, test } from "vitest";
import { created, currentStyles } from "./batch-styles.test-helper.js";
import { systemColor } from "./protocol.schema.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { normalizeOverlay, normalizeStyle, StyleSheet } from "./style.js";

// Colour pairs and system colours (HUE-1): four style keys take `{ light, dark }` and send
// both colours as one array of eight, which native chooses from, and the name of a colour
// macOS defines, which native reads. Every other colour is one plain string and refuses
// both, by its own name.

const pair = { light: "#fff4ce", dark: "rgba(74, 61, 18, 0.5)" };
const wire = [255, 244, 206, 255, 74, 61, 18, 128];

const KEYS = [
  ["backgroundColor", "background"],
  ["borderColor", "border_color"],
  ["color", "color"],
  ["textDecorationColor", "text_decoration_color"],
] as const;

describe("a style's colour", () => {
  test.each(KEYS)("%s sends a pair as light then dark", (key, field) => {
    expect(normalizeStyle({ [key]: pair }, "Text")).toEqual({ [field]: wire });
    const sheet = StyleSheet.create({ note: { [key]: pair } });
    expect(normalizeStyle(sheet.note, "Text")).toEqual({ [field]: wire });
    expect(
      normalizeOverlay({ [key]: "#000" }, sheet.note, "Text", "hoverStyle"),
    ).toEqual({ [field]: wire });
  });

  test("a later style replaces a pair whole, and a plain colour is four numbers", () => {
    expect(
      normalizeStyle(
        [{ backgroundColor: pair }, { backgroundColor: "#123" }],
        "View",
      ),
    ).toEqual({ background: [17, 34, 51, 255] });
  });

  test.each([
    [{ light: "#fff" }, "backgroundColor.dark: invalid value undefined"],
    [{ dark: "#fff" }, "backgroundColor.light: invalid value undefined"],
    [
      { light: "white", dark: "#000" },
      "backgroundColor.light: invalid value white",
    ],
    [
      { light: "#fff", dark: "label" },
      "backgroundColor.dark: invalid value label",
    ],
    [
      { light: "#fff", dark: pair },
      "backgroundColor.dark: invalid value [object Object]",
    ],
    [
      { light: "#fff", dark: "#000", highContrast: "#111" },
      "backgroundColor: invalid value light,dark,highContrast",
    ],
    [["#fff", "#000"], "backgroundColor.light: invalid value undefined"],
    [{}, "backgroundColor.light: invalid value undefined"],
    [null, "backgroundColor: invalid value null"],
    [7, "backgroundColor: invalid value 7"],
  ])("%j is refused", (value, error) => {
    for (const prop of ["style", "hoverStyle"] as const)
      expect(() =>
        normalizeStyle({ backgroundColor: value } as never, "View", prop),
      ).toThrow(new TypeError(`View ${prop}.${error}`));
  });

  // `wire-enums.test.ts` pins the schema's names to dekto-core's.
  test.each(systemColor.options)("%s is sent by name", (name) => {
    const written = name.replace(/_./g, (pair) => pair.slice(1).toUpperCase());
    for (const [key, field] of KEYS) {
      const style = { [key]: written };
      expect(normalizeStyle(style, "Text")).toEqual({ [field]: name });
      const sheet = StyleSheet.create({ note: style });
      expect(
        normalizeOverlay({ [key]: pair }, sheet.note, "Text", "hoverStyle"),
      ).toEqual({ [field]: name });
    }
    expect(() =>
      normalizeStyle(
        { backgroundColor: { light: "#fff", dark: written } },
        "View",
      ),
    ).toThrow(
      new TypeError(
        `View style.backgroundColor.dark: invalid value ${written}`,
      ),
    );
  });

  test.each([
    "lable",
    "Label",
    "label ",
    "secondary_label",
    "secondaryLabel,tertiaryLabel",
    "constructor",
    "red",
    "",
  ])("%j is no colour's name", (name) => {
    for (const [key] of KEYS)
      for (const prop of ["style", "pressedStyle"] as const)
        expect(() => normalizeStyle({ [key]: name }, "Text", prop)).toThrow(
          new TypeError(`Text ${prop}.${key}: invalid value ${name}`),
        );
  });

  test("shadowColor refuses a name, in a base and in an overlay", () => {
    for (const shadow of [
      { shadowColor: "label" },
      { shadowColor: "label", shadowOpacity: 1 },
    ]) {
      expect(() => normalizeStyle(shadow, "View")).toThrow(
        new TypeError("View style.shadowColor: invalid value label"),
      );
      expect(() => normalizeOverlay({}, shadow, "View", "hoverStyle")).toThrow(
        new TypeError("View hoverStyle.shadowColor: invalid value label"),
      );
    }
  });

  test("shadowColor refuses a pair, in a base and in an overlay", () => {
    const shadow = { shadowColor: pair, shadowOpacity: 1 } as never;
    expect(() => normalizeStyle(shadow, "View")).toThrow(
      new TypeError("View style.shadowColor: invalid value [object Object]"),
    );
    expect(() => normalizeOverlay({}, shadow, "View", "hoverStyle")).toThrow(
      new TypeError(
        "View hoverStyle.shadowColor: invalid value [object Object]",
      ),
    );
  });
});

const script = await compile(`import React from 'react';
import * as dekto from './src/index.ts';
const h = React.createElement;
const root = dekto.createRoot(0);
const items = (Item) => [h(Item, {key: 'a', value: 'a', label: 'A'})];
const children = {
  RadioGroup: () => items(dekto.RadioGroup.Item),
  Picker: () => items(dekto.Picker.Item),
  Menu: () => h(dekto.Menu.Item, {label: 'Copy'}),
  SplitView: () => [h(dekto.SplitView.Pane, {key: 'a', id: 'a'}), h(dekto.SplitView.Pane, {key: 'b', id: 'b'})],
};
globalThis.api = {
  render(name, props) { root.render(h(dekto[name], props, children[name]?.())); },
};`);

function mounted(
  component: string,
  props: Record<string, unknown>,
  scheme: "light" | "dark" = "light",
) {
  const realm = createRealm(script, {
    environment: { color_scheme: scheme },
    environmentService: true,
  });
  const api = realm.globals.api as {
    render(name: string, props: Record<string, unknown>): void;
  };
  const render = (props: Record<string, unknown>) => {
    api.render(component, props);
    realm.drain();
  };
  render(props);
  return { realm, render };
}

// Each component's colour prop: the props it needs, the prop's name in the error, and
// the props that hold a colour there.
const menu = { point: { x: 1, y: 1 }, visible: true, accessibilityLabel: "M" };
const COLOR_PROPS: [
  component: string,
  name: string,
  base: Record<string, unknown>,
  prop: (color: unknown) => Record<string, unknown>,
][] = [
  ["Button", "color", { title: "Save" }, (color) => ({ color })],
  ["Checkbox", "color", { value: true }, (color) => ({ color })],
  [
    "Switch",
    "trackColor.true",
    { value: true },
    (color) => ({ trackColor: { true: color } }),
  ],
  [
    "Switch",
    "trackColor.false",
    { value: false },
    (color) => ({ trackColor: { false: color } }),
  ],
  ["Switch", "thumbColor", { value: true }, (thumbColor) => ({ thumbColor })],
  ["RadioGroup", "color", { value: "a" }, (color) => ({ color })],
  ["ProgressBar", "color", { value: 0.5 }, (color) => ({ color })],
  [
    "ProgressBar",
    "trackColor",
    { value: 0.5 },
    (trackColor) => ({ trackColor }),
  ],
  [
    "SegmentedControl",
    "tintColor",
    { values: ["A"], selectedIndex: 0 },
    (tintColor) => ({ tintColor }),
  ],
  [
    "SegmentedControl",
    "backgroundColor",
    { values: ["A"] },
    (backgroundColor) => ({ backgroundColor }),
  ],
  ["Menu", "highlightColor", menu, (highlightColor) => ({ highlightColor })],
  // Refused while the list is closed, which is when an app would first see it.
  ["Picker", "highlightColor", {}, (highlightColor) => ({ highlightColor })],
];

test.each(COLOR_PROPS)(
  "%s %s takes a plain colour and refuses a pair and a system colour by name",
  (component, name, base, prop) => {
    const plain = mounted(component, { ...base, ...prop("#123456") });
    expect(plain.realm.errors).toEqual([]);
    expect(plain.realm.batches).not.toEqual([]);
    for (const state of [{}, { disabled: true, enabled: false }])
      for (const color of [pair, "accent"]) {
        const refused = mounted(component, {
          ...base,
          ...state,
          ...prop(color),
        });
        expect(String(refused.realm.errors[0]?.[1])).toContain(
          `TypeError: ${component} ${name}: invalid value ${color}`,
        );
        expect(refused.realm.batches).toEqual([]);
      }
  },
);

test("a change of appearance sends nothing for a view whose colours are pairs", () => {
  const { realm, render } = mounted("View", {
    style: { backgroundColor: pair },
    hoverStyle: { borderColor: pair },
  });
  expect(created(realm.batches)[0]?.props.style).toEqual({ background: wire });
  expect(realm.listensToEnvironment()).toBe(false);
  const settled = realm.batches.length;
  realm.publish({ color_scheme: "dark" });
  // Nor does a render with an equal pair in a new object.
  render({
    style: { backgroundColor: { ...pair } },
    hoverStyle: { borderColor: { ...pair } },
  });
  expect(realm.batches).toHaveLength(settled);
  expect(realm.errors).toEqual([]);
});

test("a change of appearance sends nothing for a view whose colours are names, and only a new name is sent", () => {
  const { realm, render } = mounted("View", {
    style: { backgroundColor: "separator" },
    hoverStyle: { borderColor: "focusRing" },
  });
  const id = created(realm.batches)[0]?.id ?? 0;
  expect(created(realm.batches)[0]?.props).toMatchObject({
    style: { background: "separator" },
    hover_style: { border_color: "focus_ring" },
  });
  expect(realm.listensToEnvironment()).toBe(false);
  const settled = realm.batches.length;
  realm.publish({ color_scheme: "dark" });
  render({
    style: [{ backgroundColor: "separator" }],
    hoverStyle: { borderColor: "focusRing" },
  });
  expect(realm.batches).toHaveLength(settled);
  // A name as long as the last one, a plain colour, a pair, and a name again.
  for (const [index, [color, sent]] of [
    ["selection", "selection"],
    ["#123456", [18, 52, 86, 255]],
    ["accentPressed", "accent_pressed"],
    [pair, wire],
    ["label", "label"],
  ].entries()) {
    render({
      style: { backgroundColor: color },
      hoverStyle: { borderColor: "focusRing" },
    });
    expect(realm.batches).toHaveLength(settled + index + 1);
    expect(currentStyles(realm.batches).get(id)?.background).toEqual(sent);
  }
  expect(realm.errors).toEqual([]);
});

test("a pair that differs from the last colour in its dark half alone is sent", () => {
  const { realm, render } = mounted("View", {
    style: { backgroundColor: pair.light },
  });
  const id = created(realm.batches)[0]?.id ?? 0;
  const declare = (backgroundColor: unknown) => {
    const sent = realm.batches.length;
    render({ style: { backgroundColor } });
    expect(realm.batches).toHaveLength(sent + 1);
    return currentStyles(realm.batches).get(id)?.background;
  };
  // The same light colour each time: from plain to a pair, between pairs, and back.
  expect(declare(pair)).toEqual(wire);
  expect(declare({ ...pair, dark: "#000" })).toEqual([
    ...wire.slice(0, 4),
    ...[0, 0, 0, 255],
  ]);
  expect(declare(pair.light)).toEqual(wire.slice(0, 4));
  expect(realm.errors).toEqual([]);
});

// The colours a control declares outside its style, which native resolves as it does a
// style's: where the host node carries each.
const RESOLVED: readonly [
  component: string,
  name: string,
  error: string,
  base: Record<string, unknown>,
  path: readonly string[],
][] = [
  [
    "Slider",
    "minimumTrackTintColor",
    "Slider minimumTrackTintColor",
    {},
    ["slider", "fill_color"],
  ],
  [
    "Slider",
    "maximumTrackTintColor",
    "Slider maximumTrackTintColor",
    {},
    ["slider", "track_color"],
  ],
  [
    "Slider",
    "thumbTintColor",
    "Slider thumbTintColor",
    {},
    ["slider", "thumb_color"],
  ],
  [
    "SplitView",
    "dividerColor",
    "SplitView dividerColor",
    {},
    ["view", "split", "divider_color"],
  ],
  [
    "ActivityIndicator",
    "color",
    "ActivityIndicator style.color",
    {},
    ["activity_indicator", "style", "color"],
  ],
  [
    "Picker",
    "itemStyle",
    "Text style.color",
    { selectedValue: "a" },
    ["view", "chevron", "color"],
  ],
];

test.each(RESOLVED)(
  "%s %s takes a pair and a system colour, and a change of appearance sends nothing",
  (component, name, error, base, path) => {
    const prop = (color: unknown) => ({
      ...base,
      [name]: name === "itemStyle" ? { color } : color,
    });
    /** The colour in the last create or patch of `batch` that carries one at `path`. */
    const sent = (batch: unknown) => {
      let found: unknown;
      const { ops } = batch as { ops: Record<string, unknown>[] };
      for (const op of ops) {
        const keys = op.op === "create" ? ["kind", ...path] : patchPath(path);
        const value = keys.reduce<unknown>(
          (at, key) => (at as Record<string, unknown> | undefined)?.[key],
          op,
        );
        if (value !== undefined) found = value;
      }
      return found;
    };
    const { realm, render } = mounted(component, prop(pair.light));
    expect(realm.errors).toEqual([]);
    expect(sent(realm.batches[0])).toEqual(wire.slice(0, 4));
    // Each step alone changes the colour: only a pair's dark half, all of it, and back.
    for (const [index, [color, written]] of [
      [pair, wire],
      [{ ...pair, dark: "#000" }, [...wire.slice(0, 4), 0, 0, 0, 255]],
      ["secondaryLabel", "secondary_label"],
      ["accent", "accent"],
      [pair, wire],
      [pair.light, wire.slice(0, 4)],
    ].entries()) {
      render(prop(color));
      expect(realm.batches).toHaveLength(index + 2);
      expect(sent(realm.batches[index + 1])).toEqual(written);
      // An equal colour in a new object.
      render(
        prop(typeof color === "string" ? color : { ...(color as object) }),
      );
      expect(realm.batches).toHaveLength(index + 2);
    }
    render(prop(pair));
    const settled = realm.batches.length;
    expect(realm.listensToEnvironment()).toBe(false);
    realm.publish({ color_scheme: "dark" });
    expect(realm.batches).toHaveLength(settled);
    expect(realm.errors).toEqual([]);

    for (const [color, wrong] of [
      ["lable", `${error}: invalid value lable`],
      [{ light: "#fff", dark: "label" }, `${error}.dark: invalid value label`],
      [{ light: "#fff" }, `${error}.dark: invalid value undefined`],
    ]) {
      const refused = mounted(component, prop(color));
      expect(String(refused.realm.errors[0]?.[1])).toContain(
        `TypeError: ${wrong}`,
      );
      expect(refused.realm.batches).toEqual([]);
    }
  },
);

/** Where a patch carries what a create carries at `path` under its kind. */
function patchPath(path: readonly string[]): readonly string[] {
  const [, field = "", ...rest] = path;
  return ["props", field, "set", ...rest];
}
