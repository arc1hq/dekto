import { describe, expect, test } from "vitest";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { normalizeOverlay, normalizeStyle, StyleSheet } from "./style.js";

// Drop shadows (v64): React Native's four iOS keys fold into one `shadow` wire field,
// with `shadowOpacity` multiplied into the colour's alpha. Nothing is sent while that
// alpha rounds to zero, so a style without a visible shadow keeps its bytes; an overlay
// that declares any shadow key sends the shadow completed from the base, or a
// transparent one that removes the base's.

const transparent = {
  color: [0, 0, 0, 0],
  offset_x: 0,
  offset_y: 0,
  blur: 0,
};

describe("normalizeStyle", () => {
  test("an opacity alone takes React Native's iOS defaults", () => {
    expect(normalizeStyle({ shadowOpacity: 0.3 }, "View")).toEqual({
      shadow: { color: [0, 0, 0, 77], offset_x: 0, offset_y: -3, blur: 3 },
    });
  });

  test("every key reaches the one field on View, Text and Image", () => {
    for (const component of ["View", "Text", "Image"])
      expect(
        normalizeStyle(
          {
            shadowColor: "#ff000080",
            shadowOffset: { width: 2, height: 4 },
            shadowOpacity: 0.5,
            shadowRadius: 6,
          },
          component,
        ),
      ).toEqual({
        shadow: { color: [255, 0, 0, 64], offset_x: 2, offset_y: 4, blur: 6 },
      });
  });

  test("a shadow that draws nothing sends nothing", () => {
    for (const style of [
      { shadowColor: "#000", shadowRadius: 4 },
      { shadowOpacity: 0 },
      { shadowColor: "transparent", shadowOpacity: 1 },
      // 255 × 0.001 rounds to no alpha at all.
      { shadowOpacity: 0.001 },
    ])
      expect(normalizeStyle(style, "View")).toEqual({});
  });

  test("the bounds are accepted", () => {
    expect(
      normalizeStyle(
        {
          shadowOffset: { width: -1024, height: 1024 },
          shadowOpacity: 1,
          shadowRadius: 256,
        },
        "View",
      ),
    ).toEqual({
      shadow: {
        color: [0, 0, 0, 255],
        offset_x: -1024,
        offset_y: 1024,
        blur: 256,
      },
    });
    expect(
      normalizeStyle({ shadowOpacity: 1, shadowRadius: 0 }, "View").shadow
        ?.blur,
    ).toBe(0);
  });

  test("a refused style leaves no shadow keys for the next one", () => {
    expect(() =>
      normalizeStyle({ shadowOpacity: 0.5, width: -1 }, "View"),
    ).toThrow(new TypeError("View style.width: invalid value -1"));
    expect(normalizeStyle({ height: 1 }, "View")).toEqual({
      height: { points: 1 },
    });
  });

  test("a later undefined unsets a shadow key", () => {
    expect(
      normalizeStyle(
        [{ shadowOpacity: 0.3 }, { shadowOpacity: undefined } as never],
        "View",
      ),
    ).toEqual({});
  });

  test.each([
    ["shadowOpacity", 1.5],
    ["shadowOpacity", -0.1],
    ["shadowOpacity", Number.NaN],
    ["shadowOpacity", "0.5"],
    ["shadowRadius", -1],
    ["shadowRadius", 256.5],
    ["shadowRadius", "3"],
    ["shadowRadius", Number.POSITIVE_INFINITY],
    ["shadowColor", "black"],
    ["shadowColor", 3],
    ["shadowOffset", { width: 1 }],
    ["shadowOffset", { width: 1, height: "2" }],
    ["shadowOffset", { width: 1024.5, height: 0 }],
    ["shadowOffset", { width: 0, height: -1025 }],
    ["shadowOffset", { width: Number.NaN, height: 0 }],
    ["shadowOffset", null],
    ["shadowOffset", 3],
    ["shadowOffset", [1, 2]],
  ])("%s %j is refused as an invalid value", (key, value) => {
    expect(() => normalizeStyle({ [key]: value } as never, "View")).toThrow(
      new TypeError(`View style.${key}: invalid value ${String(value)}`),
    );
  });

  test.each(["TextInput", "ActivityIndicator", "Slider", "Stepper"])(
    "%s refuses every shadow key",
    (component) => {
      for (const key of [
        "shadowColor",
        "shadowOffset",
        "shadowOpacity",
        "shadowRadius",
      ])
        for (const prop of ["style", "hoverStyle"] as const)
          expect(() =>
            normalizeStyle({ [key]: 1 } as never, component, prop),
          ).toThrow(
            new TypeError(
              `${component} ${prop}.${key}: unsupported on ${component}`,
            ),
          );
    },
  );

  test.each(["elevation", "boxShadow", "textShadowRadius"])(
    "%s stays an unsupported style key",
    (key) => {
      expect(() => normalizeStyle({ [key]: 1 } as never, "View")).toThrow(
        new TypeError(`View style.${key}: unsupported style key`),
      );
    },
  );
});

describe("overlays", () => {
  test("an overlay shadow key completes the shadow from the base", () => {
    expect(
      normalizeOverlay(
        { shadowOpacity: 0.3, shadowOffset: { width: 1, height: 2 } },
        { shadowRadius: 10 },
        "View",
        "hoverStyle",
      ),
    ).toEqual({
      shadow: { color: [0, 0, 0, 77], offset_x: 1, offset_y: 2, blur: 10 },
    });
    // Over a base without one, the overlay's own keys take the defaults.
    expect(
      normalizeOverlay(
        { height: 30 },
        { shadowOpacity: 0.5 },
        "Image",
        "pressedStyle",
      ),
    ).toEqual({
      shadow: { color: [0, 0, 0, 128], offset_x: 0, offset_y: -3, blur: 3 },
    });
  });

  test("an overlay that hides the shadow sends a transparent one", () => {
    expect(
      normalizeOverlay(
        { shadowOpacity: 0.3 },
        { shadowOpacity: 0 },
        "View",
        "focusStyle",
      ),
    ).toEqual({ shadow: transparent });
    // An overlay radius over a base that draws nothing still overrides it.
    expect(
      normalizeOverlay({}, { shadowRadius: 4 }, "Text", "hoverStyle"),
    ).toEqual({ shadow: transparent });
  });

  test("an overlay that sets no shadow key sends none", () => {
    expect(
      normalizeOverlay(
        { shadowOpacity: 0.3 },
        { opacity: 0.5 },
        "View",
        "hoverStyle",
      ),
    ).toEqual({ opacity: 0.5 });
  });

  test("a registered style completes as an overlay and stands alone as a base", () => {
    const sheet = StyleSheet.create({ raised: { shadowRadius: 10 } });
    expect(normalizeStyle(sheet.raised, "View")).toEqual({});
    expect(
      normalizeOverlay(
        { shadowOpacity: 0.3 },
        sheet.raised,
        "View",
        "hoverStyle",
      ),
    ).toEqual({
      shadow: { color: [0, 0, 0, 77], offset_x: 0, offset_y: -3, blur: 10 },
    });
  });
});

// Through the real reconciler and op emitter: the create declarations of a View with a
// shadow and a hover overlay that only raises the blur, a Text box with a shadow, and an
// Image with a pressed overlay that hides its shadow; then the patches a change sends.
const source = `
import { createElement as h, useState } from "react";
import { Image, render, Text, View } from "./src/index.ts";
let set;
function App({ first }) {
  const [style, change] = useState(first);
  set = (next) => change(() => next);
  return h(View, { style: style.view, hoverStyle: { shadowRadius: 12 } },
    h(Text, { style: style.text }, "Card"),
    h(Image, { source: { bundle: "card.png" }, style: style.image, pressedStyle: { shadowOpacity: 0 }, onPress: () => {} }));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;
const bundle = await compile(source);

interface Declared {
  view?: unknown;
  text?: unknown;
  image?: unknown;
}

interface Api {
  mount(first: Declared): void;
  set(next: Declared): void;
}

function ops(batches: readonly Batch[]): Op[] {
  return batches.flatMap((batch) => batch.ops);
}

const first: Declared = {
  view: {
    backgroundColor: "#fff",
    shadowColor: "#000",
    shadowOffset: { width: 0, height: 2 },
    shadowOpacity: 0.25,
    shadowRadius: 4,
  },
  text: { shadowOpacity: 0.1 },
  image: { width: 40, height: 40, shadowOpacity: 0.5, shadowRadius: 2 },
};

test("shadow keys reach the creates and the patches", () => {
  const realm = createRealm(bundle);
  const api = realm.globals.api as Api;
  api.mount(first);
  realm.drain();
  // The View's shadow fades out and the Text's grows; the hover overlay completes
  // from the new base, which draws nothing, so it sends a transparent shadow.
  api.set({
    ...first,
    view: { ...(first.view as object), shadowOpacity: 0 },
    text: { shadowOpacity: 0.1, shadowRadius: 8 },
  });
  realm.drain();
  expect(realm.errors).toEqual([]);
  const created = ops(realm.batches).flatMap((op): unknown[] => {
    if (op.op !== "create") return [];
    if ("view" in op.kind)
      return [{ view: op.kind.view.style, hover: op.kind.view.hover_style }];
    if ("text" in op.kind) return [{ text: op.kind.text.style }];
    if ("image" in op.kind)
      return [
        { image: op.kind.image.style, pressed: op.kind.image.pressed_style },
      ];
    return [];
  });
  expect(created).toEqual([
    {
      view: {
        background: [255, 255, 255, 255],
        shadow: { color: [0, 0, 0, 64], offset_x: 0, offset_y: 2, blur: 4 },
      },
      hover: {
        shadow: { color: [0, 0, 0, 64], offset_x: 0, offset_y: 2, blur: 12 },
      },
    },
    {
      text: {
        shadow: { color: [0, 0, 0, 26], offset_x: 0, offset_y: -3, blur: 3 },
      },
    },
    {
      image: {
        width: { points: 40 },
        height: { points: 40 },
        shadow: { color: [0, 0, 0, 128], offset_x: 0, offset_y: -3, blur: 2 },
      },
      pressed: { shadow: transparent },
    },
  ]);
  const patches = ops(realm.batches).filter((op) => op.op === "patch");
  expect(patches).toEqual([
    {
      op: "patch",
      id: 65537,
      props: {
        style: {
          set: {
            shadow: {
              color: [0, 0, 0, 26],
              offset_x: 0,
              offset_y: -3,
              blur: 8,
            },
          },
        },
      },
    },
    {
      op: "patch",
      id: 65536,
      props: {
        style: { set: { background: [255, 255, 255, 255] } },
        hover_style: { set: { shadow: transparent } },
      },
    },
  ]);
  expectGolden("shadows", realm.batches);
});
