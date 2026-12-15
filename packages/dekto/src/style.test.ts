import { expect, test } from "vitest";
import {
  normalizeOverlay,
  normalizeStyle,
  parseColor,
  StyleSheet,
  type TextStyle,
  type UnsupportedStyle,
  type ViewStyle,
} from "./style.js";

// v51: an absent colour is what native resolves to the system label colour, so an
// explicit black must reach the wire as a value, never be elided as a default.
test("explicit black is sent and an absent colour sends no key", () => {
  for (const black of ["#000000", "#000", "#000000ff"])
    expect(normalizeStyle({ color: black }, "Text").color).toEqual([
      0, 0, 0, 255,
    ]);
  expect("color" in normalizeStyle({ fontSize: 12 }, "Text")).toBe(false);
});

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
test("StyleSheet.hairlineWidth is one point, the width of a macOS separator", () => {
  expect(StyleSheet.hairlineWidth).toBe(1);
  expect(
    normalizeStyle({ borderWidth: StyleSheet.hairlineWidth }, "View"),
  ).toEqual({ border_width: 1 });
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
test("an undefined value is the key absent, in a style and in an overlay", () => {
  // The public types reject an explicit undefined (exactOptionalPropertyTypes); apps
  // without that option, and untyped ones, pass it.
  const unset = {
    width: undefined,
    paddingTop: undefined,
    top: undefined,
    flex: undefined,
    backgroundColor: undefined,
  } as unknown as ViewStyle;
  expect(normalizeStyle([unset, { gap: 1 }], "View")).toEqual({ gap: 1 });
  expect(normalizeStyle([{ width: 5, padding: 2 }, unset], "View")).toEqual({
    padding: [2, 2, 2, 2],
  });
  expect(
    normalizeOverlay(
      { padding: 2 },
      [unset, { opacity: 0.5 }],
      "View",
      "hoverStyle",
    ),
  ).toEqual({ opacity: 0.5 });
  expect(normalizeStyle(unset, "View")).toEqual({});
});
const invalid: [string, unknown][] = [
  ["gap", -1],
  ["gap", NaN],
  ["gap", Infinity],
  ["gap", "2"],
  ...["rowGap", "columnGap"].flatMap((key) =>
    [-1, NaN, Infinity, 2 ** 24 + 2, "2", null].map(
      (value) => [key, value] as [string, unknown],
    ),
  ),
  ...[
    "start",
    "end",
    "normal",
    "baseline",
    "space_between",
    "Center",
    null,
    1,
  ].map((value) => ["alignContent", value] as [string, unknown]),
  ["padding", -1],
  ["margin", Infinity],
  ["width", "-5%"],
  ["height", "NaN%"],
  ["minWidth", null],
  ["maxHeight", -1],
  ["opacity", 1.1],
  ["flex", -1],
  ["fontWeight", "600"],
  ["fontWeight", 600],
  ["fontWeight", "SemiBold"],
  ["fontFamily", "Menlo"],
  ["fontFamily", "Monospace"],
  ["fontFamily", null],
  ["fontFamily", 1],
  ...["oblique", "Italic", "", "constructor", null, 1].map(
    (value) => ["fontStyle", value] as [string, unknown],
  ),
  ...[
    "line_through",
    "line-through underline",
    "underline-line-through",
    "Underline",
    "overline",
    "toString",
    null,
    1,
  ].map((value) => ["textDecorationLine", value] as [string, unknown]),
  ...["red", "#12", null, 1].map(
    (value) => ["textDecorationColor", value] as [string, unknown],
  ),
  ...["dashed", "dotted", "double", "Solid", null].map(
    (value) => ["textDecorationStyle", value] as [string, unknown],
  ),
  ["textAlign", "left"],
  ["flexDirection", "reverse"],
  ["alignItems", "baseline"],
  ["alignSelf", "baseline"],
  ["alignSelf", "start"],
  ["alignSelf", "space-between"],
  ["alignSelf", null],
  ["alignSelf", 1],
  ["aspectRatio", 0],
  ["aspectRatio", -1],
  ["aspectRatio", "16 / 9"],
  ["aspectRatio", "1.5"],
  ["aspectRatio", null],
  ["aspectRatio", Number.NaN],
  ["aspectRatio", Number.POSITIVE_INFINITY],
  ["aspectRatio", 2 ** 24 + 2],
  ["aspectRatio", 2 ** -25],
  ["justifyContent", "between"],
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
/** The wire length of one `"N%"` string on an unsigned key (`width`) or a signed one (`top`). */
function percentLength(key: "width" | "top", value: string): unknown {
  const style = normalizeStyle({ [key]: value } as ViewStyle, "View");
  return key === "width" ? style.width : style.inset?.[0];
}
const anySignPercents: [string, number][] = [
  ["5e-7%", 5e-7],
  ["1E2%", 100],
  ["1e+2%", 100],
  ["1e-2%", 0.01],
  ["2.5e-3%", 0.0025],
  [".5%", 0.5],
  [".5e1%", 5],
  ["0%", 0],
  ["007.50%", 7.5],
  ["16777216%", 2 ** 24],
  ["1.6777216e7%", 2 ** 24],
  ["1e-400%", 0],
];
test.each(anySignPercents)(
  "percent %s is accepted on both key kinds",
  (value, percent) => {
    expect(percentLength("width", value)).toEqual({ percent });
    expect(percentLength("top", value)).toEqual({ percent });
  },
);
const signedOnlyPercents: [string, number][] = [
  ["-5e-7%", -5e-7],
  ["+5%", 5],
  ["+1e+2%", 100],
  ["-.5%", -0.5],
  ["-1.6777216e7%", -(2 ** 24)],
  ["-0%", 0],
  ["-0e5%", 0],
  ["-1e-400%", 0],
];
test.each(signedOnlyPercents)(
  "signed percent %s is accepted only on a signed key",
  (value, percent) => {
    const inset = percentLength("top", value);
    expect(inset).toEqual({ percent });
    // toEqual treats -0 and +0 alike; the wire must carry +0.
    expect(Object.is((inset as { percent: number }).percent, percent)).toBe(
      true,
    );
    expect(() => percentLength("width", value)).toThrow(
      `View style.width: invalid value ${value}`,
    );
  },
);
test.each([
  "%",
  ".%",
  "5.%",
  "-.%",
  "e5%",
  ".e5%",
  "5e%",
  "5E+%",
  "5e-%",
  "5ee2%",
  "5e--2%",
  "5e2.5%",
  "5..5%",
  "5.5.5%",
  " 5%",
  "5 %",
  "5e 2%",
  "5%%",
  "Infinity%",
  "-Infinity%",
  "NaN%",
  "0x10%",
  "0b1%",
  "1_0%",
  "\u0665%",
  "--5%",
  "+-5%",
  "-+5%",
  "++5%",
  "16777217%",
  "1.6777217e7%",
  "1e+21%",
  "1e999%",
  "-16777217%",
])("percent %s is rejected on both key kinds", (value) => {
  for (const key of ["width", "top"] as const)
    expect(() => percentLength(key, value)).toThrow(
      `View style.${key}: invalid value ${value}`,
    );
});
test("percentages built from ordinary numbers round-trip, exponent forms included", () => {
  // The case this guards: String() prints the product in exponent form.
  expect(String(5e-9 * 100)).toMatch(/e-/);
  for (const fraction of [5e-9, 1e-7, 0.5, 1]) {
    const percent = fraction * 100;
    expect(percentLength("width", `${percent}%`)).toEqual({ percent });
    expect(percentLength("top", `${-percent}%`)).toEqual({ percent: -percent });
  }
});
test("View rejects text style keys even from untyped JS", () => {
  expect(() => normalizeStyle({ color: "#fff" }, "View")).toThrow(
    new TypeError("View style.color: unsupported on View"),
  );
});

const invalidView: import("./components.js").ViewProps = {
  // @ts-expect-error: View styles deliberately exclude text-only keys.
  style: { color: "#fff" },
};
void invalidView;
// @ts-expect-error: Exact wire optionals reject explicit undefined.
const invalidWire: import("./protocol.js").Props = { style: undefined };
void invalidWire;

const textVariable = { gap: 1, color: "#fff" };
const invalidVariable: import("./components.js").ViewProps = {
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
    new TypeError("Text style.overflow: unsupported on Text"),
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
  ).toThrow(new TypeError("View hoverStyle.color: unsupported on View"));
});

test("an array that applies one registered style shares that style's result", () => {
  const sheet = StyleSheet.create({ row: { gap: 2 }, on: { opacity: 0.5 } });
  const row = normalizeStyle(sheet.row, "View");
  expect(normalizeStyle([sheet.row], "View")).toBe(row);
  expect(normalizeStyle([false, [sheet.row, undefined]], "View")).toBe(row);
  expect(normalizeStyle([undefined, false], "View")).toBe(
    normalizeStyle(undefined, "View"),
  );
  // Two styles still merge, and leave the shared result as it was.
  expect(normalizeStyle([sheet.row, sheet.on], "View")).toEqual({
    gap: 2,
    opacity: 0.5,
  });
  expect(normalizeStyle(sheet.row, "View")).toBe(row);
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

// Runtime twin of `UnsupportedStyle`; the type check below keeps the two identical.
const unsupportedKeys = [
  "backfaceVisibility",
  "borderBlockColor",
  "borderBlockEndColor",
  "borderBlockStartColor",
  "borderBottomColor",
  "borderCurve",
  "borderEndColor",
  "borderEndEndRadius",
  "borderEndStartRadius",
  "borderLeftColor",
  "borderRightColor",
  "borderStartColor",
  "borderStartEndRadius",
  "borderStartStartRadius",
  "borderTopColor",
  "boxShadow",
  "boxSizing",
  "direction",
  "elevation",
  "experimental_backgroundImage",
  "filter",
  "includeFontPadding",
  "insetBlock",
  "insetBlockEnd",
  "insetBlockStart",
  "insetInline",
  "insetInlineEnd",
  "insetInlineStart",
  "isolation",
  "letterSpacing",
  "marginBlock",
  "marginBlockEnd",
  "marginBlockStart",
  "marginInline",
  "marginInlineEnd",
  "marginInlineStart",
  "mixBlendMode",
  "objectFit",
  "outlineColor",
  "outlineOffset",
  "outlineStyle",
  "outlineWidth",
  "overlayColor",
  "paddingBlock",
  "paddingBlockEnd",
  "paddingBlockStart",
  "paddingInline",
  "paddingInlineEnd",
  "paddingInlineStart",
  "pointerEvents",
  "resizeMode",
  "rotation",
  "scaleX",
  "scaleY",
  "textAlignVertical",
  "textShadowColor",
  "textShadowOffset",
  "textShadowRadius",
  "textTransform",
  "tintColor",
  "transform",
  "transformMatrix",
  "transformOrigin",
  "translateX",
  "translateY",
  "userSelect",
  "verticalAlign",
  "writingDirection",
  "zIndex",
] as const satisfies readonly (keyof UnsupportedStyle)[];
const everyUnsupportedKeyListed: [
  Exclude<keyof UnsupportedStyle, (typeof unsupportedKeys)[number]>,
] extends [never]
  ? true
  : false = true;
void everyUnsupportedKeyListed;

test("the unsupported key list has no duplicates", () => {
  expect(new Set(unsupportedKeys).size).toBe(unsupportedKeys.length);
});

test.each(
  unsupportedKeys.flatMap((key) =>
    (["View", "Text"] as const).flatMap((component) =>
      (["style", "hoverStyle"] as const).map(
        (prop) => [key, component, prop] as const,
      ),
    ),
  ),
)("%s is an unsupported style key on %s %s", (key, component, prop) => {
  for (const value of [2, "#000", { width: 1, height: 1 }])
    expect(() =>
      normalizeStyle({ [key]: value } as never, component, prop),
    ).toThrow(
      new TypeError(`${component} ${prop}.${key}: unsupported style key`),
    );
});

test("a React Native key inside a spread conditional names the key, not its value", () => {
  const raised = true;
  const style = { ...(raised ? { borderTopColor: "#000" } : {}), height: 30 };
  expect(() => normalizeStyle(style as never, "View")).toThrow(
    new TypeError("View style.borderTopColor: unsupported style key"),
  );
  // A key outside React Native's list fails the same way.
  expect(() => normalizeStyle({ unknown: 2 } as never, "Text")).toThrow(
    new TypeError("Text style.unknown: unsupported style key"),
  );
  // Registered and array styles take the same path.
  const sheet = StyleSheet.create({ card: style as never });
  expect(() => normalizeStyle(sheet.card, "View")).toThrow(
    new TypeError("View style.borderTopColor: unsupported style key"),
  );
  expect(() => normalizeStyle([{ height: 1 }, style as never], "View")).toThrow(
    new TypeError("View style.borderTopColor: unsupported style key"),
  );
});

// Every declared key that is not `never` has a runtime handler: the two lists split
// the style types between them.
type Declared = Exclude<
  keyof ViewStyle | keyof TextStyle,
  keyof UnsupportedStyle
>;
const supportedValues = {
  flexDirection: "row",
  justifyContent: "center",
  alignItems: "stretch",
  flexWrap: "wrap",
  alignContent: "center",
  alignSelf: "center",
  aspectRatio: 1,
  gap: 1,
  rowGap: 1,
  columnGap: 1,
  padding: 1,
  paddingHorizontal: 1,
  paddingVertical: 1,
  paddingTop: 1,
  paddingRight: 1,
  paddingBottom: 1,
  paddingLeft: 1,
  margin: 1,
  marginHorizontal: 1,
  marginVertical: 1,
  marginTop: 1,
  marginRight: 1,
  marginBottom: 1,
  marginLeft: 1,
  marginStart: 1,
  marginEnd: 1,
  paddingStart: 1,
  paddingEnd: 1,
  position: "absolute",
  inset: 0,
  top: 1,
  right: 1,
  bottom: 1,
  left: 1,
  start: 1,
  end: 1,
  display: "none",
  width: 1,
  height: 1,
  minWidth: 1,
  minHeight: 1,
  maxWidth: 1,
  maxHeight: 1,
  flex: 1,
  flexGrow: 1,
  flexShrink: 1,
  flexBasis: 1,
  backgroundColor: "#000",
  borderWidth: 1,
  borderTopWidth: 1,
  borderRightWidth: 1,
  borderBottomWidth: 1,
  borderLeftWidth: 1,
  borderStartWidth: 1,
  borderEndWidth: 1,
  borderColor: "#000",
  borderRadius: 1,
  borderTopLeftRadius: 1,
  borderTopRightRadius: 1,
  borderBottomRightRadius: 1,
  borderBottomLeftRadius: 1,
  borderTopStartRadius: 1,
  borderTopEndRadius: 1,
  borderBottomEndRadius: 1,
  borderBottomStartRadius: 1,
  borderStyle: "dashed",
  shadowColor: "#000",
  shadowOffset: { width: 1, height: 1 },
  shadowOpacity: 1,
  shadowRadius: 1,
  opacity: 1,
  transitionDuration: 1,
  transitionEasing: "linear",
  cursor: "pointer",
  overflow: "hidden",
  color: "#000",
  fontSize: 1,
  fontWeight: "bold",
  fontFamily: "monospace",
  fontStyle: "italic",
  fontVariant: ["tabular-nums"],
  lineHeight: 1,
  textAlign: "center",
  textDecorationLine: "underline",
  textDecorationColor: "#000",
  textDecorationStyle: "solid",
} as const satisfies Record<Declared, unknown>;
test("every declared style key has a runtime handler", () => {
  for (const [key, value] of Object.entries(supportedValues)) {
    const component = [
      "color",
      "fontSize",
      "fontWeight",
      "fontFamily",
      "fontStyle",
      "fontVariant",
      "lineHeight",
      "textAlign",
      "textDecorationLine",
      "textDecorationColor",
      "textDecorationStyle",
    ].includes(key)
      ? "Text"
      : "View";
    expect(() =>
      normalizeStyle({ [key]: value } as never, component),
    ).not.toThrow();
    expect(unsupportedKeys).not.toContain(key);
  }
});

test("semibold normalizes for text and interaction overlays", () => {
  expect(normalizeStyle({ fontWeight: "semibold" }, "Text")).toEqual({
    font_weight: "semibold",
  });
  expect(
    normalizeOverlay({}, { fontWeight: "semibold" }, "Text", "hoverStyle"),
  ).toEqual({
    font_weight: "semibold",
  });
});

test("fontFamily normalizes for text, inputs and interaction overlays", () => {
  expect(normalizeStyle({ fontFamily: "monospace" }, "Text")).toEqual({
    font_family: "monospace",
  });
  expect(normalizeStyle({ fontFamily: "system" }, "TextInput")).toEqual({
    font_family: "system",
  });
  expect(
    normalizeOverlay({}, { fontFamily: "monospace" }, "Text", "hoverStyle"),
  ).toEqual({ font_family: "monospace" });
  expect(() =>
    normalizeStyle({ fontFamily: "monospace" } as never, "View"),
  ).toThrow(new TypeError("View style.fontFamily: unsupported on View"));
});

test("fontStyle and the decoration keys normalize for Text and its overlays", () => {
  for (const [value, wire] of [
    ["none", "none"],
    ["underline", "underline"],
    ["line-through", "line_through"],
    ["underline line-through", "underline_line_through"],
  ] as const) {
    expect(normalizeStyle({ textDecorationLine: value }, "Text")).toEqual({
      text_decoration_line: wire,
    });
    expect(
      normalizeOverlay({}, { textDecorationLine: value }, "Text", "hoverStyle"),
    ).toEqual({ text_decoration_line: wire });
  }
  expect(
    normalizeStyle(
      {
        fontStyle: "italic",
        textDecorationColor: "#ff000080",
        textDecorationStyle: "solid",
      },
      "Text",
    ),
  ).toEqual({ font_style: "italic", text_decoration_color: [255, 0, 0, 128] });
  // "solid" is the only style GPUI draws, so it is validated and sends nothing.
  expect(normalizeStyle({ textDecorationStyle: "solid" }, "Text")).toEqual({});
  expect(normalizeStyle({ fontStyle: "normal" }, "TextInput")).toEqual({
    font_style: "normal",
  });
  expect(
    normalizeOverlay({}, { fontStyle: "italic" }, "TextInput", "focusStyle"),
  ).toEqual({ font_style: "italic" });
});

test("View refuses all four keys and TextInput the decoration keys", () => {
  for (const [key, value] of [
    ["fontStyle", "italic"],
    ["textDecorationLine", "underline"],
    ["textDecorationColor", "#000"],
    ["textDecorationStyle", "solid"],
  ] as const) {
    expect(() => normalizeStyle({ [key]: value } as never, "View")).toThrow(
      new TypeError(`View style.${key}: unsupported on View`),
    );
    if (key === "fontStyle") continue;
    expect(() =>
      normalizeStyle({ [key]: value } as never, "TextInput"),
    ).toThrow(
      new TypeError(`TextInput style.${key}: unsupported on TextInput`),
    );
    expect(() =>
      normalizeOverlay(
        {},
        { [key]: value } as never,
        "TextInput",
        "hoverStyle",
      ),
    ).toThrow(
      new TypeError(`TextInput hoverStyle.${key}: unsupported on TextInput`),
    );
  }
});

test("flexWrap and alignSelf normalize on Views, in styles and overlays", () => {
  expect(normalizeStyle({ flexWrap: "wrap" }, "View")).toEqual({
    flex_wrap: "wrap",
  });
  expect(normalizeStyle({ flexWrap: "nowrap" }, "View")).toEqual({
    flex_wrap: "no_wrap",
  });
  for (const [value, wire] of [
    ["auto", "auto"],
    ["flex-start", "start"],
    ["center", "center"],
    ["flex-end", "end"],
    ["stretch", "stretch"],
  ] as const) {
    expect(normalizeStyle({ alignSelf: value }, "View")).toEqual({
      align_self: wire,
    });
    expect(normalizeStyle({ alignSelf: value }, "Text")).toEqual({
      align_self: wire,
    });
  }
  expect(
    normalizeOverlay(
      { flexWrap: "nowrap", padding: 2 },
      { flexWrap: "wrap", alignSelf: "flex-end" },
      "View",
      "hoverStyle",
    ),
  ).toEqual({ flex_wrap: "wrap", align_self: "end" });
});

test("flexWrap takes nowrap or wrap only, and Text and TextInput refuse it", () => {
  for (const value of ["wrap-reverse", "no_wrap", "Wrap", null, true, 1]) {
    expect(() => normalizeStyle({ flexWrap: value } as never, "View")).toThrow(
      new TypeError(`View style.flexWrap: invalid value ${String(value)}`),
    );
  }
  for (const component of ["Text", "TextInput"]) {
    for (const value of ["wrap", "nowrap"]) {
      expect(() =>
        normalizeStyle({ flexWrap: value } as never, component),
      ).toThrow(
        new TypeError(
          `${component} style.flexWrap: unsupported on ${component}`,
        ),
      );
      expect(() =>
        normalizeOverlay(
          {},
          { flexWrap: value } as never,
          component,
          "hoverStyle",
        ),
      ).toThrow(
        new TypeError(
          `${component} hoverStyle.flexWrap: unsupported on ${component}`,
        ),
      );
    }
  }
  // Every other host kind takes it, as it takes the other container keys.
  for (const component of ["Image", "ActivityIndicator", "Slider", "Stepper"])
    expect(normalizeStyle({ flexWrap: "wrap" }, component)).toEqual({
      flex_wrap: "wrap",
    });
});

test("aspectRatio passes a ratio in 2^-24..=2^24 through on every kind", () => {
  for (const value of [2 ** -24, 0.5, 16 / 9, 1, 2 ** 24]) {
    for (const component of ["View", "Text", "TextInput", "Image"])
      expect(normalizeStyle({ aspectRatio: value }, component)).toEqual({
        aspect_ratio: value,
      });
  }
  expect(
    normalizeOverlay(
      { width: "100%", aspectRatio: 1 },
      { aspectRatio: 2 },
      "View",
      "pressedStyle",
    ),
  ).toEqual({ aspect_ratio: 2 });
  expect(() =>
    normalizeOverlay(
      {},
      { aspectRatio: "16 / 9" } as never,
      "View",
      "hoverStyle",
    ),
  ).toThrow(new TypeError("View hoverStyle.aspectRatio: invalid value 16 / 9"));
});

test("rowGap and columnGap pass points through beside gap on every kind and overlay", () => {
  for (const component of ["View", "Text", "TextInput", "Image"])
    expect(
      normalizeStyle({ gap: 4, rowGap: 0, columnGap: 2 ** 24 }, component),
    ).toEqual({ gap: 4, row_gap: 0, column_gap: 2 ** 24 });
  // Each is its own wire field; JS never folds one into another.
  expect(normalizeStyle({ rowGap: 3 }, "View")).toEqual({ row_gap: 3 });
  expect(
    normalizeOverlay({ gap: 4 }, { columnGap: 8 }, "View", "hoverStyle"),
  ).toEqual({ column_gap: 8 });
  expect(() =>
    normalizeOverlay({}, { rowGap: -1 }, "View", "pressedStyle"),
  ).toThrow(new TypeError("View pressedStyle.rowGap: invalid value -1"));
});

test("alignContent maps React Native's seven values on every kind and overlay", () => {
  for (const [value, wire] of [
    ["flex-start", "start"],
    ["center", "center"],
    ["flex-end", "end"],
    ["stretch", "stretch"],
    ["space-between", "space_between"],
    ["space-around", "space_around"],
    ["space-evenly", "space_evenly"],
  ] as const) {
    for (const component of ["View", "Text", "TextInput", "Image"])
      expect(normalizeStyle({ alignContent: value }, component)).toEqual({
        align_content: wire,
      });
    expect(
      normalizeOverlay({}, { alignContent: value }, "View", "focusStyle"),
    ).toEqual({ align_content: wire });
  }
  expect(() =>
    normalizeStyle({ justifyContent: "stretch" } as never, "View"),
  ).toThrow(new TypeError("View style.justifyContent: invalid value stretch"));
});
