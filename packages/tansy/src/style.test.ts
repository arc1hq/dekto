import { expect, test } from "vitest";
import {
  normalizeOverlay,
  normalizeStyle,
  parseColor,
  StyleSheet,
  type TextStyle,
} from "./style.js";

test("all style keys normalize to exact wire values", () => {
  expect(
    normalizeStyle(
      {
        flexDirection: "row",
        justifyContent: "space-between",
        alignItems: "flex-end",
        gap: 2,
        padding: 1,
        margin: -1,
        width: 4,
        height: "50%",
        minWidth: "auto",
        minHeight: 0,
        maxWidth: "150%",
        maxHeight: 99,
        flexGrow: 2,
        flexShrink: 3,
        flexBasis: "25%",
        backgroundColor: "#abc",
        borderWidth: 1,
        borderColor: "#1234",
        borderRadius: 3,
        opacity: 0.5,
        color: "transparent",
        fontSize: 12,
        fontWeight: "medium",
        lineHeight: 14,
        textAlign: "end",
      },
      "Text",
    ),
  ).toEqual({
    direction: "row",
    justify: "space_between",
    align: "end",
    gap: 2,
    padding: [1, 1, 1, 1],
    margin: [-1, -1, -1, -1],
    width: { points: 4 },
    height: { percent: 50 },
    min_width: "auto",
    min_height: { points: 0 },
    max_width: { percent: 150 },
    max_height: { points: 99 },
    grow: 2,
    shrink: 3,
    basis: { percent: 25 },
    background: [170, 187, 204, 255],
    border_width: 1,
    border_color: [17, 34, 51, 68],
    border_radius: 3,
    opacity: 0.5,
    color: [0, 0, 0, 0],
    font_size: 12,
    font_weight: "medium",
    line_height: 14,
    text_align: "end",
  });
});
test("edge specificity overrides axes and all, regardless of object order", () => {
  for (const family of ["padding", "margin"]) {
    expect(
      normalizeStyle(
        {
          [`${family}Top`]: 4,
          [`${family}Right`]: 5,
          [`${family}Bottom`]: 6,
          [`${family}Left`]: 7,
          [`${family}Horizontal`]: 2,
          [`${family}Vertical`]: 3,
          [family]: 1,
        },
        "View",
      ),
    ).toEqual({ [family]: [4, 5, 6, 7] });
    expect(
      normalizeStyle(
        { [family]: 1, [`${family}Horizontal`]: 2, [`${family}Vertical`]: 3 },
        "View",
      ),
    ).toEqual({ [family]: [3, 2, 3, 2] });
  }
});
test("arrays flatten with later keys winning; identity helper preserves reference", () => {
  const styles = { box: { gap: 2 } };
  expect(StyleSheet.create(styles)).toBe(styles);
  expect(
    normalizeStyle(
      [
        false,
        null,
        undefined,
        0,
        "",
        { gap: 1, padding: 2 },
        [{ gap: 3 }, false],
      ],
      "View",
    ),
  ).toEqual({ gap: 3, padding: [2, 2, 2, 2] });
});
test("flex is nonnegative grow, shrink one and zero basis; zero disables flex", () => {
  expect(normalizeStyle({ flex: 2 }, "View")).toEqual({
    grow: 2,
    shrink: 1,
    basis: { points: 0 },
  });
  expect(normalizeStyle({ flex: 0 }, "View")).toEqual({
    grow: 0,
    shrink: 0,
    basis: "auto",
  });
  expect(
    normalizeStyle(
      { flex: 2, flexGrow: 3, flexShrink: 4, flexBasis: "auto" },
      "View",
    ),
  ).toEqual({ grow: 3, shrink: 4, basis: "auto" });
});
test.each([
  ["#123", [17, 34, 51, 255]],
  ["#1234", [17, 34, 51, 68]],
  ["#AAbbCC", [170, 187, 204, 255]],
  ["#11223344", [17, 34, 51, 68]],
  ["rgb(255, 0, 127)", [255, 0, 127, 255]],
  ["rgba(255, 0, 0, 0.5)", [255, 0, 0, 128]],
  ["rgb(100% 0% 50%)", [255, 0, 128, 255]],
  ["rgb(255 0 0 / 50%)", [255, 0, 0, 128]],
  ["rgba(0 1 2 / 1)", [0, 1, 2, 255]],
  ["transparent", [0, 0, 0, 0]],
])("color %s", (value, expected) => {
  expect(parseColor(value, "Text", "color")).toEqual(expected);
});
const invalid: [string, unknown][] = [
  ["gap", -1],
  ["gap", NaN],
  ["gap", Infinity],
  ["gap", "2"],
  ["padding", -1],
  ["paddingTop", undefined],
  ["margin", Infinity],
  ["width", "-5%"],
  ["height", "NaN%"],
  ["minWidth", null],
  ["maxHeight", -1],
  ["opacity", 1.1],
  ["flex", -1],
  ["fontWeight", "600"],
  ["textAlign", "left"],
  ["flexDirection", "reverse"],
  ["alignItems", "baseline"],
  ["justifyContent", "between"],
  ["unknown", 2],
  ...[
    "red",
    "#12",
    "#ggg",
    "rgb(256,0,0)",
    "rgb(-1 0 0)",
    "rgba(0,0,0,2)",
    "rgb(0 0)",
    "rgb(0, 0 0)",
    "rgb(0 0 0 / nope)",
    "rgb(1 2 3 0.5)",
    "rgb(1 2 3 / 0.5 / 1)",
  ].map((value) => ["color", value] as [string, unknown]),
];
test.each(invalid)(
  "invalid %s=%s names the component, key and value",
  (key, value) => {
    expect(() => normalizeStyle({ [key]: value } as TextStyle, "Text")).toThrow(
      `Text style.${key}: invalid value ${String(value)}`,
    );
  },
);
test("View rejects text style keys even from untyped JS", () => {
  expect(() => normalizeStyle({ color: "#fff" }, "View")).toThrow(
    "View style.color",
  );
});

const invalidView: import("./renderer.js").ViewProps = {
  // @ts-expect-error: View styles deliberately exclude text-only keys.
  style: { color: "#fff" },
};
void invalidView;
// @ts-expect-error: Exact wire optionals reject explicit undefined.
const invalidWire: import("./protocol.js").Props = { style: undefined };
void invalidWire;

const textVariable = { gap: 1, color: "#fff" };
const invalidVariable: import("./renderer.js").ViewProps = {
  // @ts-expect-error: View styles also exclude text keys on previously declared objects.
  style: textVariable,
};
void invalidVariable;

test("overflow is a View style and is rejected on Text", () => {
  expect(normalizeStyle({ overflow: "hidden" }, "View")).toEqual({
    overflow: "hidden",
  });
  expect(normalizeStyle({ overflow: "visible" }, "View")).toEqual({
    overflow: "visible",
  });
  expect(() => normalizeStyle({ overflow: "scroll" } as never, "View")).toThrow(
    "View style.overflow: invalid value scroll",
  );
  expect(() => normalizeStyle({ overflow: "hidden" } as never, "Text")).toThrow(
    "Text style.overflow: invalid value hidden",
  );
});

test("cursor is a View and Text style with three values", () => {
  for (const component of ["View", "Text"])
    for (const cursor of ["default", "pointer", "text"] as const)
      expect(normalizeStyle({ cursor }, component)).toEqual({ cursor });
  expect(() => normalizeStyle(JSON.parse('{"cursor":"hand"}'), "View")).toThrow(
    "View style.cursor: invalid value hand",
  );
});

test("overlays send only their own wire fields, completing edges and flex from the base", () => {
  const base = { padding: 4, margin: 2, flexGrow: 2, backgroundColor: "#fff" };
  // Fields an overlay leaves alone are not sent; native keeps the base's.
  expect(
    normalizeOverlay(base, { backgroundColor: "#000" }, "View", "hoverStyle"),
  ).toEqual({ background: [0, 0, 0, 255] });
  // One edge keeps the base's other edges instead of zeroing them.
  expect(
    normalizeOverlay(base, { paddingTop: 10 }, "View", "hoverStyle"),
  ).toEqual({ padding: [10, 4, 4, 4] });
  expect(
    normalizeOverlay(base, { marginHorizontal: 0 }, "View", "pressedStyle"),
  ).toEqual({ margin: [2, 0, 2, 0] });
  // `flex` sets three fields; a longhand in the base wins, as in [base, overlay].
  expect(normalizeOverlay(base, { flex: 1 }, "View", "hoverStyle")).toEqual({
    grow: 2,
    shrink: 1,
    basis: { points: 0 },
  });
  expect(normalizeOverlay(base, undefined, "View", "hoverStyle")).toEqual({});
  // A registered overlay's cached normalization is never mutated by completion.
  const styles = StyleSheet.create({ lift: { paddingTop: 10 } });
  normalizeOverlay(base, styles.lift, "View", "hoverStyle");
  expect(normalizeStyle(styles.lift, "View")).toEqual({
    padding: [10, 0, 0, 0],
  });
  // Errors name the overlay prop, and its component's key rules apply.
  expect(() =>
    normalizeOverlay(base, { gap: -1 }, "View", "pressedStyle"),
  ).toThrow("View pressedStyle.gap: invalid value -1");
  expect(() =>
    normalizeOverlay({}, JSON.parse('{"color":"#fff"}'), "View", "hoverStyle"),
  ).toThrow("View hoverStyle.color: invalid value #fff");
});

test("absent styles and overlays share an immutable empty declaration", () => {
  const empty = normalizeStyle(undefined, "View");
  expect(Object.isFrozen(empty)).toBe(true);
  expect(normalizeStyle(false, "Text")).toBe(empty);
  expect(normalizeOverlay(undefined, undefined, "View", "focusStyle")).toBe(
    empty,
  );
  expect(normalizeOverlay({ gap: 2 }, undefined, "View", "hoverStyle")).toBe(
    empty,
  );
});

test("transition declarations normalize and overlays keep only their own timing", () => {
  const base = StyleSheet.create({
    base: { transitionDuration: 150, transitionEasing: "ease_in" },
  }).base;
  expect(normalizeStyle(base, "View")).toEqual({
    transition_duration: 150,
    transition_easing: "ease_in",
  });
  expect(normalizeStyle({}, "View")).toEqual({});
  for (const prop of ["focusStyle", "hoverStyle", "pressedStyle"] as const) {
    expect(
      normalizeOverlay(base, { transitionDuration: 0 }, "View", prop),
    ).toEqual({ transition_duration: 0 });
  }
  for (const easing of [
    "linear",
    "ease_in",
    "ease_out",
    "ease_in_out",
  ] as const) {
    expect(
      normalizeStyle(
        { transitionDuration: 10000, transitionEasing: easing },
        "Text",
      ),
    ).toEqual({ transition_duration: 10000, transition_easing: easing });
  }
});
for (const value of [-1, 1.5, 10001, NaN, Infinity, "150", null]) {
  test(`rejects invalid transition duration ${value}`, () => {
    expect(() =>
      normalizeStyle({ ["transitionDuration" as string]: value }, "View"),
    ).toThrow(/transitionDuration/);
  });
}
test("rejects unknown and wrong-type transition easing", () => {
  for (const value of ["ease", 1, null]) {
    expect(() =>
      normalizeStyle({ ["transitionEasing" as string]: value }, "View"),
    ).toThrow(/transitionEasing/);
  }
});
