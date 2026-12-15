import type { TextInputProps, TextProps, ViewProps } from "./components.js";
import type { SystemColor as WireSystemColor } from "./protocol.js";
import {
  type ColorValue,
  StyleSheet,
  type SystemColor,
  type TextStyle,
  type UnsupportedStyle,
  type ViewStyle,
} from "./style.js";

// `pnpm -r typecheck` fails if any rejected shape below starts to type-check, or if a
// supported shape stops type-checking.

declare const raised: boolean;

// Every React Native key Dekto supports, on the component that accepts it.
const viewKeys: ViewStyle = {
  flexDirection: "row",
  justifyContent: "space-between",
  alignItems: "stretch",
  flexWrap: "wrap",
  alignContent: "space-between",
  alignSelf: "center",
  aspectRatio: 1.5,
  gap: 2,
  rowGap: 3,
  columnGap: 4,
  padding: 1,
  paddingHorizontal: 1,
  paddingVertical: 1,
  paddingTop: 1,
  paddingRight: 1,
  paddingBottom: 1,
  paddingLeft: 1,
  margin: -1,
  marginHorizontal: 1,
  marginVertical: 1,
  marginTop: 1,
  marginRight: 1,
  marginBottom: 1,
  marginLeft: 1,
  marginStart: "auto",
  marginEnd: -1,
  paddingStart: 1,
  paddingEnd: 1,
  position: "absolute",
  inset: 0,
  top: "10%",
  right: -2,
  bottom: "auto",
  left: 3,
  start: "5%",
  end: "auto",
  display: "none",
  width: 4,
  height: "50%",
  minWidth: "auto",
  minHeight: 0,
  maxWidth: "150%",
  maxHeight: 99,
  flex: 1,
  flexGrow: 2,
  flexShrink: 3,
  flexBasis: "25%",
  backgroundColor: "#abc",
  borderWidth: 1,
  borderColor: "#1234",
  borderRadius: 3,
  opacity: 0.5,
  overflow: "hidden",
  cursor: "pointer",
};
const textKeys: TextStyle = {
  color: "#fff",
  fontSize: 12,
  fontWeight: "semibold",
  fontFamily: "monospace",
  fontStyle: "italic",
  fontVariant: ["tabular-nums"],
  lineHeight: 14,
  textAlign: "center",
  textDecorationLine: "underline line-through",
  textDecorationColor: "#00f",
  textDecorationStyle: "solid",
};
// Supported keys still pass through a spread conditional and `StyleSheet.create`.
const supportedSpread: ViewProps = {
  style: { ...(raised ? { borderWidth: 2 } : {}), height: 30 },
};
const supportedTextSpread: TextProps = {
  style: { ...(raised ? { fontSize: 2 } : {}), color: "#000" },
};
const supportedSheet = StyleSheet.create({
  card: { ...viewKeys, ...(raised ? { borderRadius: 4 } : {}) },
  label: textKeys,
});

// The SEC-14a report: the excess-property check does not look inside a spread.
const reported: ViewProps = {
  // @ts-expect-error: borderTopColor is unsupported, even inside a spread conditional.
  style: { ...(raised ? { borderTopColor: "#000" } : {}), height: 30 },
};

// One key per group of the list, in each place a style is written.
const inlineView: ViewProps = {
  // @ts-expect-error: per-side border colours are unsupported in an inline object.
  style: { height: 30, borderTopColor: "#000" },
};
const inlineText: TextProps = {
  // @ts-expect-error: letterSpacing is unsupported in an inline object.
  style: { color: "#000", letterSpacing: 1 },
};
// fontVariant (v62) takes the two numeric spacing members only, Text only.
const smallCaps: TextProps = {
  // @ts-expect-error: "small-caps" is not a supported variant.
  style: { color: "#000", fontVariant: ["small-caps"] },
};
const variantString: TextProps = {
  // @ts-expect-error: fontVariant is an array, not a string.
  style: { color: "#000", fontVariant: "tabular-nums" },
};
const viewVariant: ViewProps = {
  // @ts-expect-error: fontVariant is a text key, so View rejects it.
  style: { height: 30, fontVariant: ["tabular-nums"] },
};
const frozenVariant = ["tabular-nums"] as const;
const hoverVariant: TextProps = {
  style: { fontVariant: [] },
  hoverStyle: { fontVariant: frozenVariant },
};
// fontStyle and the decoration keys (v61) take React Native's values, Text only.
const obliqueFace: TextProps = {
  // @ts-expect-error: fontStyle has no "oblique".
  style: { color: "#000", fontStyle: "oblique" },
};
const wireLine: TextProps = {
  // @ts-expect-error: textDecorationLine takes React Native's spelling, not the wire's.
  style: { color: "#000", textDecorationLine: "line_through" },
};
const dashedLine: TextProps = {
  // @ts-expect-error: "solid" is the only decoration style.
  style: { color: "#000", textDecorationStyle: "dashed" },
};
const viewFace: ViewProps = {
  // @ts-expect-error: fontStyle is a text key, so View rejects it.
  style: { height: 30, fontStyle: "italic" },
};
const viewLine: ViewProps = {
  // @ts-expect-error: textDecorationLine is a text key, so View rejects it.
  style: { height: 30, textDecorationLine: "underline" },
};
const hoverLine: TextProps = {
  hoverStyle: { textDecorationLine: "underline", textDecorationColor: "#00f" },
};
// A family's name type-checks; whether the app declares it is checked at commit.
const fontName: TextProps = {
  style: { color: "#000", fontFamily: "Inter" },
};
const fontNumber: TextProps = {
  // @ts-expect-error: fontFamily is a name, never a number.
  style: { fontFamily: 1 },
};
const viewFamily: ViewProps = {
  // @ts-expect-error: fontFamily is a text key, so View rejects it.
  style: { height: 30, fontFamily: "monospace" },
};
const inlineHover: ViewProps = {
  // @ts-expect-error: overlays share the style type, so boxShadow fails there too.
  hoverStyle: { opacity: 0.5, boxShadow: "0 2px 4px #000" },
};
// Every margin key takes "auto" (v60); padding never does, and margins take no percentage.
const autoMargins: ViewStyle = {
  margin: "auto",
  marginHorizontal: "auto",
  marginVertical: "auto",
  marginTop: "auto",
  marginRight: "auto",
  marginBottom: "auto",
  marginLeft: "auto",
};
const autoMarginOverlay: TextProps = { hoverStyle: { marginLeft: "auto" } };
const percentMargin: ViewProps = {
  // @ts-expect-error: margins take points or "auto", never a percentage.
  style: { marginLeft: "50%" },
};
const autoPadding: ViewProps = {
  // @ts-expect-error: padding takes points only.
  style: { padding: "auto" },
};
const spreadView: ViewProps = {
  // @ts-expect-error: marginInline is unsupported inside a spread conditional.
  style: { ...(raised ? { marginInline: 4 } : {}), height: 30 },
};
const spreadText: TextProps = {
  // @ts-expect-error: letterSpacing is unsupported inside a spread conditional.
  style: { ...(raised ? { letterSpacing: 1 } : {}), fontSize: 12 },
};
const spreadArray: ViewProps = {
  // @ts-expect-error: zIndex is unsupported inside a spread in a style array.
  style: [viewKeys, { ...(raised ? { zIndex: 1 } : {}), height: 30 }],
};
const sheetView = StyleSheet.create({
  // @ts-expect-error: transform is unsupported inside StyleSheet.create.
  card: { height: 30, transform: [{ rotate: "45deg" }] },
});
const sheetText = StyleSheet.create({
  // @ts-expect-error: textTransform is unsupported inside StyleSheet.create.
  label: { color: "#000", textTransform: "uppercase" },
});
const sheetSpread = StyleSheet.create({
  // @ts-expect-error: elevation is unsupported inside a spread in StyleSheet.create.
  row: { ...(raised ? { elevation: 4 } : {}), height: 30 },
});
const textWrap: TextProps = {
  // @ts-expect-error: flexWrap is unsupported on Text, whose text breaks its own lines.
  style: { color: "#000", flexWrap: "wrap" },
};
const inputWrap: TextInputProps = {
  // @ts-expect-error: flexWrap is unsupported on TextInput, as on Text.
  style: { height: 30, flexWrap: "nowrap" },
};
// The same shapes without flexWrap type-check, so each error above is flexWrap's.
const textSelf: TextProps = { style: { color: "#000", alignSelf: "flex-end" } };
const inputSelf: TextInputProps = { style: { height: 30, alignSelf: "auto" } };
const reverseWrap: ViewProps = {
  // @ts-expect-error: flexWrap takes "nowrap" or "wrap"; there is no "wrap-reverse".
  style: { height: 30, flexWrap: "wrap-reverse" },
};
const baselineSelf: ViewProps = {
  // @ts-expect-error: alignSelf has no "baseline".
  style: { height: 30, alignSelf: "baseline" },
};
const declared = { height: 30, elevation: 1 };
const variableView: ViewProps = {
  // @ts-expect-error: elevation is unsupported on a previously declared object.
  style: declared,
};
// Per-side widths, per-corner radii and borderStyle (v63) on every decorated kind and
// in an overlay.
const sidesView: ViewProps = {
  style: {
    borderBottomWidth: 1,
    borderTopStartRadius: 6,
    borderStyle: "dashed",
  },
  hoverStyle: { borderStartWidth: 2, borderBottomRightRadius: 0 },
};
const sidesText: TextProps = {
  style: { color: "#000", borderEndWidth: 1, borderTopLeftRadius: 4 },
};
const sidesInput: TextInputProps = {
  style: { borderBottomWidth: 1, borderStyle: "solid" },
  focusStyle: { borderBottomEndRadius: 2 },
};
const dottedBorder: ViewProps = {
  // @ts-expect-error: borderStyle takes "solid" or "dashed"; there is no "dotted".
  style: { height: 30, borderStyle: "dotted" },
};
const logicalCorner: ViewProps = {
  // @ts-expect-error: corners are physical; there is no start-start corner.
  style: { height: 30, borderStartStartRadius: 4 },
};
// A pair (HUE-1) in the four style colours, in a base, an overlay and a style sheet.
const paired: ViewProps = {
  style: {
    backgroundColor: { light: "#fff4ce", dark: "#4a3d12" },
    borderColor: { light: "#000", dark: "#fff" },
  },
  hoverStyle: { backgroundColor: { light: "#eee", dark: "#222" } },
};
const pairedText: TextProps = {
  style: {
    color: { light: "#000", dark: "#fff" },
    textDecorationColor: { light: "#00f", dark: "#9cf" },
  },
};
const halfPair: ViewProps = {
  // @ts-expect-error: a pair needs both colours.
  style: { backgroundColor: { light: "#fff" } },
};
const pairedShadow: ViewProps = {
  // @ts-expect-error: a shadow takes one plain colour.
  style: { shadowColor: { light: "#000", dark: "#fff" } },
};
// A name macOS defines (HUE-1), in the same places as a pair. A misspelt one is a string
// like any other and throws at commit.
const named: ViewProps = {
  style: { backgroundColor: "fill", borderColor: "separator" },
  hoverStyle: { backgroundColor: "accentPressed" },
};
const namedText = StyleSheet.create({
  note: { color: "secondaryLabel", textDecorationColor: "link" },
});
const namedPair: ViewProps = {
  // @ts-expect-error: a pair's colours are strings, not other pairs.
  style: { backgroundColor: { light: { light: "#fff", dark: "#000" } } },
};
/** A public name's spelling on the wire. */
type Snake<Name extends string> = Name extends `${infer First}${infer Rest}`
  ? First extends Lowercase<First>
    ? `${First}${Snake<Rest>}`
    : `_${Lowercase<First>}${Snake<Rest>}`
  : "";
// Each public name is one of the wire's, and each of the wire's has its public name.
export const everyNameIsWired: Snake<SystemColor> extends WireSystemColor
  ? true
  : false = true;
export const everyWireNameIsPublic: WireSystemColor extends Snake<SystemColor>
  ? true
  : false = true;
// The names survive in `ColorValue`, or an editor could not complete them.
export const namesAreListed: "secondaryLabel" extends Extract<
  ColorValue,
  SystemColor
>
  ? true
  : false = true;
// The four iOS shadow keys (v64) on View, Text and Image and in an overlay.
const shadowView: ViewProps = {
  style: {
    shadowColor: "#000",
    shadowOffset: { width: 0, height: 2 },
    shadowOpacity: 0.3,
    shadowRadius: 4,
  },
  hoverStyle: { shadowRadius: 8 },
};
const shadowText: TextProps = {
  style: { color: "#000", shadowOpacity: 0.2 },
};
const halfOffset: ViewProps = {
  // @ts-expect-error: shadowOffset needs both a width and a height, as in React Native.
  style: { shadowOffset: { width: 2 } },
};
const elevated: ViewProps = {
  // @ts-expect-error: elevation stays unsupported; it is Android's.
  style: { height: 30, elevation: 4 },
};
const textShadow: TextProps = {
  // @ts-expect-error: text shadows stay unsupported.
  style: { color: "#000", textShadowRadius: 2 },
};
const ratioView: ViewProps = { style: { width: "100%", aspectRatio: 16 / 9 } };
const ratioText: TextProps = { style: { color: "#000", aspectRatio: 2 } };
const ratioString: ViewProps = {
  // @ts-expect-error: aspectRatio is a number; React Native's "16 / 9" string is not.
  style: { width: "100%", aspectRatio: "16 / 9" },
};
// Text and TextInput take the line keys as they take `gap`.
const linesText: TextProps = {
  style: { color: "#000", rowGap: 1, columnGap: 2, alignContent: "center" },
};
const linesInput: TextInputProps = {
  style: { height: 30, rowGap: 1, columnGap: 2, alignContent: "stretch" },
};
const normalContent: ViewProps = {
  // @ts-expect-error: alignContent has no "normal", "start" or "baseline".
  style: { height: 30, alignContent: "normal" },
};
const stringGap: ViewProps = {
  // @ts-expect-error: rowGap is a number of points, not a string.
  style: { height: 30, rowGap: "4" },
};
// `display` takes "none" and "flex" on every kind; logical edges are LTR aliases.
const displayText: TextProps = { style: { color: "#000", display: "flex" } };
const displayInput: TextInputProps = { style: { height: 30, display: "none" } };
const displayGrid: ViewProps = {
  // @ts-expect-error: display takes "none" or "flex" only.
  style: { height: 30, display: "grid" },
};
const autoPaddingStart: ViewProps = {
  // @ts-expect-error: paddingStart takes points only, as every padding key does.
  style: { paddingStart: "auto" },
};
const percentMarginEnd: ViewProps = {
  // @ts-expect-error: marginEnd takes points or "auto", never a percentage.
  style: { marginEnd: "50%" },
};
const hairline: number = StyleSheet.hairlineWidth;

export const styleTypeChecks = [
  viewKeys,
  textKeys,
  supportedSpread,
  supportedTextSpread,
  supportedSheet,
  reported,
  inlineView,
  inlineText,
  smallCaps,
  variantString,
  viewVariant,
  hoverVariant,
  obliqueFace,
  wireLine,
  dashedLine,
  viewFace,
  viewLine,
  hoverLine,
  fontName,
  fontNumber,
  viewFamily,
  inlineHover,
  autoMargins,
  autoMarginOverlay,
  percentMargin,
  autoPadding,
  spreadView,
  spreadText,
  spreadArray,
  sheetView,
  sheetText,
  sheetSpread,
  textWrap,
  inputWrap,
  textSelf,
  inputSelf,
  reverseWrap,
  baselineSelf,
  variableView,
  paired,
  pairedText,
  halfPair,
  pairedShadow,
  named,
  namedText,
  namedPair,
  shadowView,
  shadowText,
  halfOffset,
  elevated,
  textShadow,
  sidesView,
  sidesText,
  sidesInput,
  dottedBorder,
  logicalCorner,
  ratioView,
  ratioText,
  ratioString,
  linesText,
  linesInput,
  normalContent,
  stringGap,
  displayText,
  displayInput,
  displayGrid,
  autoPaddingStart,
  percentMarginEnd,
  hairline,
];

// Every unsupported key, not only one per group, in the shapes above. `Accepted`
// names the shapes built from one key that type-check; for every unsupported key it
// must be empty. A value of any type is rejected because the declared type is `never`.
type Inline<Name extends string> = { height: number } & Record<Name, number>;
type Spread<Name extends string> = { height: number } & Partial<
  Record<Name, number>
>;
// `StyleSheet.create` checks each entry against its constraint's value type. A generic
// `{ card: ... }` compared with the whole parameter type passed for every key in
// TypeScript 5.9, so these checks compare the entry.
type SheetEntry = Parameters<typeof StyleSheet.create>[0][string];
type Shape = "inline" | "spread" | "sheet" | "sheet spread";
type Accepted<Name extends string, Target> =
  | (Inline<Name> extends Target ? "inline" : never)
  | (Spread<Name> extends Target ? "spread" : never)
  | (Inline<Name> extends SheetEntry ? "sheet" : never)
  | (Spread<Name> extends SheetEntry ? "sheet spread" : never);
// `-?`: the mapping is homomorphic, so optional members would add `undefined`.
type AcceptedForAnyKey<Target> = {
  [Name in keyof UnsupportedStyle]-?: Accepted<Name, Target>;
}[keyof UnsupportedStyle];
type Empty<Union> = [Union] extends [never] ? true : false;
// Each key admits no value at all on either component, whatever the value's type.
type Admitted<Style> = {
  [Name in keyof UnsupportedStyle]-?: Exclude<
    Style[Name & keyof Style],
    undefined
  >;
}[keyof UnsupportedStyle];
export const viewAdmitsNothing: Empty<Admitted<ViewStyle>> = true;
export const textAdmitsNothing: Empty<Admitted<TextStyle>> = true;
export const noUnsupportedViewKey: Empty<AcceptedForAnyKey<ViewStyle>> = true;
export const noUnsupportedTextKey: Empty<AcceptedForAnyKey<TextStyle>> = true;
// Guards the predicate itself: every shape built from a supported key passes.
export const viewControl: Empty<
  Exclude<Shape, Accepted<"borderWidth", ViewStyle>>
> = true;
export const textControl: Empty<
  Exclude<Shape, Accepted<"fontSize", TextStyle>>
> = true;
