import { withOwnerStack } from "./owner-stack.js";
import {
  type Color,
  type Edges,
  type Inset,
  type Justify,
  type Length,
  MAX_ASPECT_RATIO,
  MAX_SHADOW_BLUR,
  MAX_SHADOW_OFFSET,
  MAX_TRANSITION_DURATION_MS,
  MIN_ASPECT_RATIO,
  type Style,
  type TransitionEasing,
  type ColorValue as WireColorValue,
  type SystemColor as WireSystemColor,
} from "./protocol.js";

/** Maximum supported layout measurement in logical points (2^24). */
export const MAX_LAYOUT_POINTS = 2 ** 24;

/**
 * A colour macOS defines, by name. Native reads it for the window, so it follows the
 * appearance, the accent colour and Increase Contrast without running any JS.
 */
export type SystemColor =
  | "label"
  | "secondaryLabel"
  | "tertiaryLabel"
  | "placeholder"
  | "link"
  | "separator"
  | "windowBackground"
  | "controlBackground"
  | "textBackground"
  | "fill"
  | "accent"
  | "accentPressed"
  | "selection"
  | "selectedLabel"
  | "destructive"
  | "destructivePressed"
  | "focusRing";

/**
 * Two plain colours, one for each appearance. Native draws the one for the window's
 * appearance, and a change of appearance swaps them without running any JS.
 */
export interface ColorPair {
  light: string;
  dark: string;
}

/**
 * What `backgroundColor`, `borderColor`, `color` and `textDecorationColor` take, in a
 * style, in every overlay and in `StyleSheet.create`: a CSS hex, `rgb()` or `rgba()`
 * colour, `"transparent"`, a pair of them, or the name of a colour macOS defines. So do
 * `Slider`'s tints, `SplitView`'s `dividerColor` and `ActivityIndicator`'s `color`. Every
 * other colour takes one plain string.
 */
export type ColorValue =
  | SystemColor
  // Not `string`, which would swallow the names above and their completion.
  | (string & NonNullable<unknown>)
  | ColorPair;

export type Dimension = number | "auto" | `${number}%`;
/** A box offset: points, `"N%"` or `"auto"`; unlike a dimension it may be negative. */
export type Offset = number | "auto" | `${number}%`;
interface EdgesStyle {
  padding?: number;
  paddingHorizontal?: number;
  paddingVertical?: number;
  paddingTop?: number;
  paddingRight?: number;
  paddingBottom?: number;
  paddingLeft?: number;
  /** Left-to-right alias of `paddingLeft`, which it overrides whatever the key order. */
  paddingStart?: number;
  /** Left-to-right alias of `paddingRight`, which it overrides whatever the key order. */
  paddingEnd?: number;
  /** Points, or `"auto"` for an equal share of the free space left after growth. */
  margin?: number | "auto";
  marginHorizontal?: number | "auto";
  marginVertical?: number | "auto";
  marginTop?: number | "auto";
  marginRight?: number | "auto";
  marginBottom?: number | "auto";
  marginLeft?: number | "auto";
  /** Left-to-right alias of `marginLeft`, which it overrides whatever the key order. */
  marginStart?: number | "auto";
  /** Left-to-right alias of `marginRight`, which it overrides whatever the key order. */
  marginEnd?: number | "auto";
}
/**
 * React Native style keys that Dekto rejects at commit. Declaring them `never` makes a
 * key that slips past the excess-property check (a spread conditional, a variable, a
 * `StyleSheet.create` entry) a type error instead of a commit-time throw.
 */
export interface UnsupportedStyle {
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderTopColor?: never;
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderRightColor?: never;
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderBottomColor?: never;
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderLeftColor?: never;
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderStartColor?: never;
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderEndColor?: never;
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderBlockColor?: never;
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderBlockStartColor?: never;
  /** Unsupported in Dekto: one `borderColor` covers every side. */
  borderBlockEndColor?: never;
  /** Unsupported in Dekto: corners are physical; use the `Top` and `Bottom` corner keys. */
  borderStartStartRadius?: never;
  /** Unsupported in Dekto: corners are physical; use the `Top` and `Bottom` corner keys. */
  borderStartEndRadius?: never;
  /** Unsupported in Dekto: corners are physical; use the `Top` and `Bottom` corner keys. */
  borderEndStartRadius?: never;
  /** Unsupported in Dekto: corners are physical; use the `Top` and `Bottom` corner keys. */
  borderEndEndRadius?: never;
  /** Unsupported in Dekto: corners are circular. */
  borderCurve?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  marginBlock?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  marginBlockStart?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  marginBlockEnd?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  marginInline?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  marginInlineStart?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  marginInlineEnd?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  paddingBlock?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  paddingBlockStart?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  paddingBlockEnd?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  paddingInline?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  paddingInlineStart?: never;
  /** Unsupported in Dekto: edges are physical; use the `Top`, `Bottom`, `Left` and `Right` keys. */
  paddingInlineEnd?: never;
  /** Unsupported in Dekto: offsets are physical; use `top`, `right`, `bottom` and `left`. */
  insetBlock?: never;
  /** Unsupported in Dekto: offsets are physical; use `top`, `right`, `bottom` and `left`. */
  insetBlockStart?: never;
  /** Unsupported in Dekto: offsets are physical; use `top`, `right`, `bottom` and `left`. */
  insetBlockEnd?: never;
  /** Unsupported in Dekto: offsets are physical; use `top`, `right`, `bottom` and `left`. */
  insetInline?: never;
  /** Unsupported in Dekto: offsets are physical; use `top`, `right`, `bottom` and `left`. */
  insetInlineStart?: never;
  /** Unsupported in Dekto: offsets are physical; use `top`, `right`, `bottom` and `left`. */
  insetInlineEnd?: never;
  /** Unsupported in Dekto: paint and hit order are tree order. */
  zIndex?: never;
  /** Unsupported in Dekto: paint and hit order are tree order. */
  elevation?: never;
  /** Unsupported in Dekto. */
  boxSizing?: never;
  /** Unsupported in Dekto. */
  direction?: never;
  /** Unsupported in Dekto. */
  boxShadow?: never;
  /** Unsupported in Dekto. */
  transform?: never;
  /** Unsupported in Dekto. */
  transformOrigin?: never;
  /** Unsupported in Dekto. */
  transformMatrix?: never;
  /** Unsupported in Dekto. */
  rotation?: never;
  /** Unsupported in Dekto. */
  scaleX?: never;
  /** Unsupported in Dekto. */
  scaleY?: never;
  /** Unsupported in Dekto. */
  translateX?: never;
  /** Unsupported in Dekto. */
  translateY?: never;
  /** Unsupported in Dekto. */
  backfaceVisibility?: never;
  /** Unsupported in Dekto. */
  outlineColor?: never;
  /** Unsupported in Dekto. */
  outlineOffset?: never;
  /** Unsupported in Dekto. */
  outlineStyle?: never;
  /** Unsupported in Dekto. */
  outlineWidth?: never;
  /** Unsupported in Dekto. */
  pointerEvents?: never;
  /** Unsupported in Dekto. */
  isolation?: never;
  /** Unsupported in Dekto. */
  filter?: never;
  /** Unsupported in Dekto. */
  mixBlendMode?: never;
  /** Unsupported in Dekto. */
  experimental_backgroundImage?: never;
  /** Unsupported in Dekto. */
  letterSpacing?: never;
  /** Unsupported in Dekto. */
  textShadowColor?: never;
  /** Unsupported in Dekto. */
  textShadowOffset?: never;
  /** Unsupported in Dekto. */
  textShadowRadius?: never;
  /** Unsupported in Dekto. */
  textTransform?: never;
  /** Unsupported in Dekto. */
  userSelect?: never;
  /** Unsupported in Dekto. */
  verticalAlign?: never;
  /** Unsupported in Dekto. */
  textAlignVertical?: never;
  /** Unsupported in Dekto. */
  includeFontPadding?: never;
  /** Unsupported in Dekto. */
  writingDirection?: never;
  /** Unsupported in Dekto: use the Image `resizeMode` prop. */
  resizeMode?: never;
  /** Unsupported in Dekto: use the Image `resizeMode` prop. */
  objectFit?: never;
  /** Unsupported in Dekto. */
  tintColor?: never;
  /** Unsupported in Dekto. */
  overlayColor?: never;
}
interface LayoutStyle extends EdgesStyle, UnsupportedStyle {
  /** "absolute" takes the box out of flow, placed against its parent's padding box. */
  position?: "relative" | "absolute";
  /** All four offsets; `top`, `right`, `bottom` and `left` override it per edge. */
  inset?: Offset;
  top?: Offset;
  right?: Offset;
  bottom?: Offset;
  left?: Offset;
  /** Left-to-right alias of `left`, which it overrides whatever the key order. */
  start?: Offset;
  /** Left-to-right alias of `right`, which it overrides whatever the key order. */
  end?: Offset;
  /**
   * "none" hides the node as the `hidden` prop does (either one hides it); "flex" or no
   * key leaves it shown. Not in an overlay: hover, press or focus cannot hide a node.
   */
  display?: "none" | "flex";
  flexDirection?: "row" | "column";
  justifyContent?:
    | "flex-start"
    | "center"
    | "flex-end"
    | "space-between"
    | "space-around"
    | "space-evenly";
  alignItems?: "flex-start" | "center" | "flex-end" | "stretch";
  /**
   * "wrap" starts a new line where the next child would overflow the main axis; lines
   * pack as `alignContent` says and `gap` spaces them too. No "wrap-reverse".
   */
  flexWrap?: "nowrap" | "wrap";
  /**
   * How a wrapping container spreads its lines across the cross space its declared,
   * minimum or stretched size leaves; "flex-start" by default, as in React Native. No
   * effect on a container kept on one line.
   */
  alignContent?:
    | "flex-start"
    | "center"
    | "flex-end"
    | "stretch"
    | "space-between"
    | "space-around"
    | "space-evenly";
  /** This child's cross alignment; "auto" is its parent's `alignItems`. No "baseline". */
  alignSelf?: "auto" | "flex-start" | "center" | "flex-end" | "stretch";
  /**
   * Width over height: an axis left auto takes its size from the other, such as
   * `width: "100%", aspectRatio: 16 / 9`. A finite number in 2^-24..=2^24; React
   * Native's string form ("16 / 9") is not accepted.
   */
  aspectRatio?: number;
  /** Space between children on both axes; `rowGap` and `columnGap` override one. */
  gap?: number;
  /** Space between rows, the vertical gap; defaults to `gap`. */
  rowGap?: number;
  /** Space between columns, the horizontal gap; defaults to `gap`. */
  columnGap?: number;
  width?: Dimension;
  height?: Dimension;
  minWidth?: Dimension;
  minHeight?: Dimension;
  maxWidth?: Dimension;
  maxHeight?: Dimension;
  flexGrow?: number;
  flexShrink?: number;
  flexBasis?: Dimension;
  flex?: number;
  backgroundColor?: ColorValue;
  /** Every side's width; a side key overrides it whatever the key order. */
  borderWidth?: number;
  borderTopWidth?: number;
  borderRightWidth?: number;
  borderBottomWidth?: number;
  borderLeftWidth?: number;
  /** Left-to-right alias of `borderLeftWidth`, which it overrides whatever the key order. */
  borderStartWidth?: number;
  /** Left-to-right alias of `borderRightWidth`, which it overrides whatever the key order. */
  borderEndWidth?: number;
  /** One colour for every side. */
  borderColor?: ColorValue;
  /** Every corner's radius; a corner key overrides it whatever the key order. */
  borderRadius?: number;
  borderTopLeftRadius?: number;
  borderTopRightRadius?: number;
  borderBottomRightRadius?: number;
  borderBottomLeftRadius?: number;
  /** Left-to-right alias of `borderTopLeftRadius`, which it overrides whatever the key order. */
  borderTopStartRadius?: number;
  /** Left-to-right alias of `borderTopRightRadius`, which it overrides whatever the key order. */
  borderTopEndRadius?: number;
  /** Left-to-right alias of `borderBottomRightRadius`, which it overrides whatever the key order. */
  borderBottomEndRadius?: number;
  /** Left-to-right alias of `borderBottomLeftRadius`, which it overrides whatever the key order. */
  borderBottomStartRadius?: number;
  /** How every side is stroked; defaults to solid. */
  borderStyle?: "solid" | "dashed";
  /**
   * The drop shadow's colour, black by default. The shadow follows the border box and
   * its corner radii, under the fill; it is drawn only while `shadowOpacity` times the
   * colour's alpha is above zero. One plain colour, never a `ColorPair` or a
   * `SystemColor`. Not on TextInput, ActivityIndicator, Slider or Stepper.
   */
  shadowColor?: string;
  /**
   * How far the shadow moves, in points, at most 1024 either way on each axis;
   * `{ width: 0, height: -3 }` by default.
   */
  shadowOffset?: { width: number; height: number };
  /** 0..=1, multiplied into `shadowColor`'s alpha; 0 by default, which draws no shadow. */
  shadowOpacity?: number;
  /** Blur radius in points, 0..=256; 3 by default. */
  shadowRadius?: number;
  opacity?: number;
  /** Whole milliseconds in 0..=MAX_TRANSITION_DURATION_MS; defaults to zero. */
  transitionDuration?: number;
  /** Native curves, not CSS cubic-bezier curves; defaults to ease_in_out. */
  transitionEasing?: TransitionEasing;
  /** Shown while the pointer is over the node or a descendant, innermost first. */
  cursor?: "default" | "pointer" | "text";
}
export interface ViewStyle extends LayoutStyle {
  /** "hidden" clips descendants' painting and input to the padding box. */
  overflow?: "visible" | "hidden";
  color?: never;
  fontSize?: never;
  fontWeight?: never;
  fontFamily?: never;
  fontStyle?: never;
  fontVariant?: never;
  lineHeight?: never;
  textAlign?: never;
  textDecorationLine?: never;
  textDecorationColor?: never;
  textDecorationStyle?: never;
}
export interface TextStyle extends LayoutStyle {
  overflow?: never;
  /** Unsupported on Text and TextInput: their text breaks lines itself. */
  flexWrap?: never;
  color?: ColorValue;
  fontSize?: number;
  fontWeight?: "normal" | "medium" | "semibold" | "bold";
  /**
   * "system", "monospace" (the system monospaced font), or a family the app ships in
   * `assets/fonts/<Family>/`, by its folder name. A family the app does not declare
   * throws at commit.
   */
  fontFamily?: "system" | "monospace" | (string & NonNullable<unknown>);
  /** The family's italic face at the same weight; there is no "oblique". */
  fontStyle?: "normal" | "italic";
  /**
   * Digit spacing: "tabular-nums" gives every digit one advance, so columns of figures
   * line up; "proportional-nums" (or none) is the font's own. Other React Native
   * variants are unsupported. Nested Text inherits it until a span declares its own.
   */
  fontVariant?: readonly ("tabular-nums" | "proportional-nums")[];
  lineHeight?: number;
  textAlign?: "start" | "center" | "end";
  /**
   * Lines under or through the text, 1 pt thick; nested Text inherits them and "none"
   * cancels an enclosing span's. Text only: TextInput refuses the decoration keys.
   */
  textDecorationLine?:
    | "none"
    | "underline"
    | "line-through"
    | "underline line-through";
  /** The lines' colour; the text's own colour when absent. */
  textDecorationColor?: ColorValue;
  /** "solid" only: the one style the lines are drawn in. */
  textDecorationStyle?: "solid";
}
export type StyleInput<T> =
  | T
  | readonly StyleInput<T>[]
  | false
  | null
  | undefined
  | 0
  | "";
export const StyleSheet = {
  /**
   * One point, the width of a macOS separator line. React Native derives it from the
   * screen's scale once at startup; a Dekto window's scale changes as it moves between
   * displays, and a `StyleSheet.create` style is normalized once, so no scale-derived
   * constant could stay right.
   */
  hairlineWidth: 1,
  create<T extends Record<string, ViewStyle | TextStyle>>(styles: T): T {
    for (const style of Object.values(styles)) {
      if (!cached.has(style)) cached.set(style, new Map());
      if (process.env.NODE_ENV !== "production") Object.freeze(style);
    }
    return styles;
  },
};

/** `key` is the prop-qualified name, such as `style.gap` or `hoverStyle.gap`. */
function invalid(component: string, key: string, value: unknown): never {
  refuse(`${component} ${key}: invalid value ${String(value)}`);
}
/** The key itself is rejected whatever its value, so the message omits the value. */
function unsupported(component: string, key: string, reason: string): never {
  refuse(`${component} ${key}: unsupported ${reason}`);
}
/**
 * Every style refusal: a component's render normalizes some styles itself, so not every one
 * is thrown where the host config adds the owner stack.
 */
function refuse(message: string): never {
  const error = new TypeError(message);
  throw process.env.NODE_ENV === "production" ? error : withOwnerStack(error);
}
function numeric(
  value: unknown,
  component: string,
  key: string,
  signed = false,
): number {
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    Math.abs(value) > MAX_LAYOUT_POINTS ||
    (!signed && value < 0)
  )
    return invalid(component, key, value);
  return value;
}
/** Index just past the run of ASCII digits starting at `index`. */
function skipDigits(text: string, index: number): number {
  let cursor = index;
  for (let code = text.charCodeAt(cursor); code >= 48 && code <= 57; )
    code = text.charCodeAt(++cursor);
  return cursor;
}
/**
 * The number before `%` in a `"N%"` length, or undefined when it is not one. The
 * grammar is CSS's `<number>`, which covers every finite `String(number)`, including
 * exponent forms such as `5e-7` and `1e+21`: an optional sign only when `signed`,
 * then `D`, `D.D` or `.D`, then optionally `e`/`E`, an optional sign and `D`. The
 * scan reads character codes in place, so a valid length allocates only the slice
 * that `Number` parses. The caller guarantees the final `%`, which no step of the
 * grammar matches, so every scan stops at or before it.
 */
function percentage(text: string, signed: boolean): number | undefined {
  const end = text.length - 1;
  let cursor = 0;
  const first = text.charCodeAt(0);
  // 43 is "+", 45 is "-".
  if (signed && (first === 43 || first === 45)) cursor++;
  const integerStart = cursor;
  cursor = skipDigits(text, cursor);
  const integerDigits = cursor - integerStart;
  // 46 is ".".
  if (text.charCodeAt(cursor) === 46) {
    const fractionStart = cursor + 1;
    cursor = skipDigits(text, fractionStart);
    // A dot needs digits after it: CSS rejects "5." and a lone ".".
    if (cursor === fractionStart) return undefined;
  } else if (integerDigits === 0) return undefined;
  const marker = text.charCodeAt(cursor);
  // 69 is "E", 101 is "e".
  if (marker === 69 || marker === 101) {
    cursor++;
    const exponentSign = text.charCodeAt(cursor);
    if (exponentSign === 43 || exponentSign === 45) cursor++;
    const exponentStart = cursor;
    cursor = skipDigits(text, exponentStart);
    if (cursor === exponentStart) return undefined;
  }
  if (cursor !== end) return undefined;
  const amount = Number(text.slice(0, end));
  if (!Number.isFinite(amount) || Math.abs(amount) > MAX_LAYOUT_POINTS)
    return undefined;
  // "-0%" and underflows such as "-1e-400%" parse as -0; the wire carries +0.
  return amount === 0 ? 0 : amount;
}
/** `signed` admits negative points and a leading sign in `"N%"`, for box offsets. */
function length(
  value: unknown,
  component: string,
  key: string,
  signed = false,
): Length {
  if (value === "auto") return value;
  if (typeof value === "string" && value.endsWith("%")) {
    const percent = percentage(value, signed);
    if (percent === undefined) return invalid(component, key, value);
    return { percent };
  }
  return { points: numeric(value, component, key, signed) };
}

/**
 * Internal: `color` as hex, with `fraction` of its RGB and the rest of `level`, 0 for black
 * and 255 for white, and its alpha scaled by `opacity`. Throws as `parseColor` does for a colour
 * it cannot read.
 */
export function shade(
  color: string,
  fraction: number,
  opacity: number,
  component: string,
  key: string,
  level = 0,
): string {
  const [red, green, blue, alpha] = parseColor(color, component, key);
  const rest = level * (1 - fraction);
  return `#${[
    red * fraction + rest,
    green * fraction + rest,
    blue * fraction + rest,
    alpha * opacity,
  ]
    .map((channel) => Math.round(channel).toString(16).padStart(2, "0"))
    .join("")}`;
}

/** CSS numeric colors only; named colors deliberately require explicit hex. */
export function parseColor(
  value: unknown,
  component: string,
  key: string,
): Color {
  if (value === "transparent") return [0, 0, 0, 0];
  if (typeof value !== "string") return invalid(component, key, value);
  if (/^#[\da-f]{3,4}$/i.test(value))
    return parseColor(
      `#${value
        .slice(1)
        .split("")
        .map((character) => character + character)
        .join("")}`,
      component,
      key,
    );
  if (/^#[\da-f]{6}(?:[\da-f]{2})?$/i.test(value))
    return [
      Number.parseInt(value.slice(1, 3), 16),
      Number.parseInt(value.slice(3, 5), 16),
      Number.parseInt(value.slice(5, 7), 16),
      value.length === 9 ? Number.parseInt(value.slice(7, 9), 16) : 255,
    ];
  const match = /^rgba?\((.*)\)$/.exec(value);
  if (!match?.[1]) return invalid(component, key, value);
  const body = match[1].trim();
  let parts: string[];
  if (body.includes(",")) {
    parts = body.split(/\s*,\s*/);
  } else {
    const sections = body.split(/\s*\/\s*/);
    const rgb = sections[0]?.split(/\s+/) ?? [];
    if (sections.length > 2 || rgb.length !== 3)
      return invalid(component, key, value);
    parts = sections.length === 2 ? [...rgb, sections[1] ?? ""] : rgb;
  }
  if (parts.length !== 3 && parts.length !== 4)
    return invalid(component, key, value);
  const channels = parts.map((part, index) => {
    if (!/^(?:\d+(?:\.\d*)?|\.\d+)%?$/.test(part))
      return invalid(component, key, value);
    const percent = part.endsWith("%");
    const amount = Number(percent ? part.slice(0, -1) : part);
    const maximum = percent ? 100 : index === 3 ? 1 : 255;
    if (amount > maximum) return invalid(component, key, value);
    return Math.round((amount / maximum) * 255);
  });
  const [red, green, blue, alpha = 255] = channels;
  if (red === undefined || green === undefined || blue === undefined)
    return invalid(component, key, value);
  return [red, green, blue, alpha];
}
/** The wire's name of each `SystemColor`, which is the same name in snake case. */
const systemColors = new Map<unknown, WireSystemColor>(
  "label secondaryLabel tertiaryLabel placeholder link separator windowBackground controlBackground textBackground fill accent accentPressed selection selectedLabel destructive destructivePressed focusRing"
    .split(" ")
    .map((name) => [
      name,
      // Any letter but a small one: the capitals' own range reads as a stage ID to
      // `check:repo`.
      name.replace(
        /[^a-z]/g,
        (letter) => `_${letter.toLowerCase()}`,
      ) as WireSystemColor,
    ]),
);
/**
 * Internal: a component's colour prop, which takes one plain colour. Checked before it
 * goes on into a style key, which would take a `ColorPair` or a `SystemColor` as well
 * (HUE-1).
 */
export function plainColor<Value extends string | undefined>(
  color: Value,
  component: string,
  key: string,
): Value {
  return systemColors.has(color) || (color && typeof color === "object")
    ? invalid(component, key, color)
    : color;
}

type Handler = (
  output: Style,
  value: unknown,
  component: string,
  key: string,
) => void;
const handlers: Record<string, Handler> = Object.create(null);
// Each registered style, and its normalized result by component.
const cached = new WeakMap<object, Map<string, Style>>();
// `display` sets the element's `hidden` and is no wire field: each normalized style
// that declares it maps here to whether it is "none". Keyed by the result, the entry
// is shared by every user of a cached registered style.
const displays = new WeakMap<Style, boolean>();
// Most host nodes have no overlays; share their immutable empty declaration.
const emptyStyle: Style = Object.freeze({});
handlers.gap = (output, value, component, key) => {
  output.gap = numeric(value, component, key);
};
handlers.rowGap = (output, value, component, key) => {
  output.row_gap = numeric(value, component, key);
};
handlers.columnGap = (output, value, component, key) => {
  output.column_gap = numeric(value, component, key);
};
handlers.flexGrow = (output, value, component, key) => {
  output.grow = numeric(value, component, key);
};
handlers.flexShrink = (output, value, component, key) => {
  output.shrink = numeric(value, component, key);
};
handlers.borderStyle = (output, value, component, key) => {
  if (value !== "solid" && value !== "dashed") invalid(component, key, value);
  // A declared "solid" is sent: in an overlay it overrides a dashed base.
  output.border_style = value;
};
handlers.fontSize = (output, value, component, key) => {
  output.font_size = numeric(value, component, key);
};
handlers.lineHeight = (output, value, component, key) => {
  output.line_height = numeric(value, component, key);
};
handlers.width = (output, value, component, key) => {
  output.width = length(value, component, key);
};
handlers.height = (output, value, component, key) => {
  output.height = length(value, component, key);
};
handlers.minWidth = (output, value, component, key) => {
  output.min_width = length(value, component, key);
};
handlers.minHeight = (output, value, component, key) => {
  output.min_height = length(value, component, key);
};
handlers.maxWidth = (output, value, component, key) => {
  output.max_width = length(value, component, key);
};
handlers.maxHeight = (output, value, component, key) => {
  output.max_height = length(value, component, key);
};
handlers.flexBasis = (output, value, component, key) => {
  output.basis = length(value, component, key);
};
/**
 * Internal: a colour that native resolves for its window, as the wire has it: a name, or a
 * pair, which is sent as its light colour and then its dark one.
 */
export function resolvedColor(
  value: unknown,
  component: string,
  key: string,
): WireColorValue {
  if (!value || typeof value !== "object")
    return systemColors.get(value) ?? parseColor(value, component, key);
  const { light, dark } = value as ColorPair;
  // Another key would be dropped in silence.
  if (Object.keys(value).length > 2)
    invalid(component, key, Object.keys(value));
  return [
    ...parseColor(light, component, `${key}.light`),
    ...parseColor(dark, component, `${key}.dark`),
  ];
}
/** The handler of a style key whose colour native resolves for its window. */
const appearanceColor =
  (
    field: "background" | "border_color" | "color" | "text_decoration_color",
  ): Handler =>
  (output, value, component, key) => {
    output[field] = resolvedColor(value, component, key);
  };
handlers.backgroundColor = appearanceColor("background");
handlers.borderColor = appearanceColor("border_color");
handlers.color = appearanceColor("color");
handlers.flexDirection = (output, value, component, key) => {
  if (value !== "row" && value !== "column") invalid(component, key, value);
  output.direction = value;
};
/** The wire name of a `justifyContent` value, shared by `alignContent`. */
function justify(value: unknown, component: string, key: string): Justify {
  switch (value) {
    case "flex-start":
      return "start";
    case "center":
      return "center";
    case "flex-end":
      return "end";
    case "space-between":
      return "space_between";
    case "space-around":
      return "space_around";
    case "space-evenly":
      return "space_evenly";
    default:
      return invalid(component, key, value);
  }
}
handlers.justifyContent = (output, value, component, key) => {
  output.justify = justify(value, component, key);
};
handlers.alignContent = (output, value, component, key) => {
  output.align_content =
    value === "stretch" ? value : justify(value, component, key);
};
handlers.alignItems = (output, value, component, key) => {
  switch (value) {
    case "flex-start":
      output.align = "start";
      return;
    case "center":
      output.align = "center";
      return;
    case "flex-end":
      output.align = "end";
      return;
    case "stretch":
      output.align = "stretch";
      return;
    default:
      invalid(component, key, value);
  }
};
handlers.flexWrap = (output, value, component, key) => {
  if (value === "nowrap") output.flex_wrap = "no_wrap";
  else if (value === "wrap") output.flex_wrap = value;
  else invalid(component, key, value);
};
handlers.alignSelf = (output, value, component, key) => {
  switch (value) {
    case "auto":
    case "center":
    case "stretch":
      output.align_self = value;
      return;
    case "flex-start":
      output.align_self = "start";
      return;
    case "flex-end":
      output.align_self = "end";
      return;
    default:
      invalid(component, key, value);
  }
};
handlers.aspectRatio = (output, value, component, key) => {
  if (
    typeof value !== "number" ||
    !(value >= MIN_ASPECT_RATIO && value <= MAX_ASPECT_RATIO)
  )
    invalid(component, key, value);
  output.aspect_ratio = value;
};
handlers.fontWeight = (output, value, component, key) => {
  if (
    value !== "normal" &&
    value !== "medium" &&
    value !== "semibold" &&
    value !== "bold"
  )
    invalid(component, key, value);
  output.font_weight = value;
};
/** The families this session declares, read from the host once; none without one. */
let declaredFamilies: ReadonlySet<string> | undefined;
handlers.fontFamily = (output, value, component, key) => {
  if (value !== "system" && value !== "monospace") {
    declaredFamilies ??= new Set(globalThis.__dekto?.startup.fonts ?? []);
    if (typeof value !== "string" || !declaredFamilies.has(value)) {
      // A development build also says what it would take: most often the name is a
      // typing slip, or the font is not in the folder the session read.
      if (process.env.NODE_ENV !== "production") {
        const names = [...declaredFamilies].join(", ");
        refuse(
          `${component} ${key}: invalid value ${String(value)}; it takes "system", "monospace" or a family in assets/fonts${names === "" ? ", which has none" : `: ${names}`}`,
        );
      }
      invalid(component, key, value);
    }
  }
  output.font_family = value;
};
handlers.fontStyle = (output, value, component, key) => {
  if (value !== "normal" && value !== "italic") invalid(component, key, value);
  output.font_style = value;
};
// A declaration is always sent, "[]" too: it overrides an enclosing span's or the base
// style's tabular, which a style normalized once on its own cannot see.
handlers.fontVariant = (output, value, component, key) => {
  const spacing =
    Array.isArray(value) && value.includes("tabular-nums")
      ? "tabular"
      : "proportional";
  // Every member must name that spacing: any other variant, or both, is invalid.
  if (
    !Array.isArray(value) ||
    value.some((entry) => entry !== `${spacing}-nums`)
  )
    invalid(component, key, value);
  output.font_numeric_spacing = spacing;
};
handlers.textDecorationLine = (output, value, component, key) => {
  output.text_decoration_line =
    value === "none" || value === "underline"
      ? value
      : value === "line-through"
        ? "line_through"
        : value === "underline line-through"
          ? "underline_line_through"
          : invalid(component, key, value);
};
handlers.textDecorationColor = appearanceColor("text_decoration_color");
// Solid is the only stroke GPUI draws, so the key is checked and sends nothing.
handlers.textDecorationStyle = (_, value, component, key) => {
  if (value !== "solid") invalid(component, key, value);
};
handlers.textAlign = (output, value, component, key) => {
  if (value !== "start" && value !== "center" && value !== "end")
    invalid(component, key, value);
  output.text_align = value;
};
handlers.position = (output, value, component, key) => {
  if (value !== "relative" && value !== "absolute")
    invalid(component, key, value);
  output.position = value;
};
handlers.overflow = (output, value, component, key) => {
  if (value !== "visible" && value !== "hidden") invalid(component, key, value);
  output.overflow = value;
};
handlers.cursor = (output, value, component, key) => {
  if (value !== "default" && value !== "pointer" && value !== "text")
    invalid(component, key, value);
  output.cursor = value;
};
handlers.transitionDuration = (output, value, component, key) => {
  const duration = numeric(value, component, key);
  if (!Number.isInteger(duration) || duration > MAX_TRANSITION_DURATION_MS)
    invalid(component, key, value);
  output.transition_duration = duration;
};
handlers.transitionEasing = (output, value, component, key) => {
  if (
    value !== "linear" &&
    value !== "ease_in" &&
    value !== "ease_out" &&
    value !== "ease_in_out"
  )
    invalid(component, key, value);
  output.transition_easing = value;
};
handlers.opacity = (output, value, component, key) => {
  const opacity = numeric(value, component, key);
  if (opacity > 1) invalid(component, key, value);
  output.opacity = opacity;
};
// The shadow keys one normalization read, folded into one wire field after its loop.
let shadow:
  | { color?: Color; x?: number; y?: number; opacity?: number; blur?: number }
  | undefined;
// Normalized styles that declare a shadow key, which an overlay completes from its base.
const shadows = new WeakSet<Style>();
handlers.shadowColor = (_, value, component, key) => {
  shadow ??= {};
  shadow.color = parseColor(value, component, key);
};
handlers.shadowOffset = (_, value, component, key) => {
  const axis = (points: unknown) =>
    typeof points === "number" && Math.abs(points) <= MAX_SHADOW_OFFSET
      ? points
      : invalid(component, key, value);
  shadow ??= {};
  shadow.x = axis((value as { width?: unknown } | null)?.width);
  shadow.y = axis((value as { height?: unknown } | null)?.height);
};
handlers.shadowOpacity = (_, value, component, key) => {
  const opacity = numeric(value, component, key);
  if (opacity > 1) invalid(component, key, value);
  shadow ??= {};
  shadow.opacity = opacity;
};
handlers.shadowRadius = (_, value, component, key) => {
  const blur = numeric(value, component, key);
  if (blur > MAX_SHADOW_BLUR) invalid(component, key, value);
  shadow ??= {};
  shadow.blur = blur;
};
// Kinds whose look native draws, and TextInput, take no shadow.
const unshadowed = new Set([
  "TextInput",
  "ActivityIndicator",
  "Slider",
  "Stepper",
]);
const textKeys = new Set([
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
]);
const edgeKeys = new Set([
  "padding",
  "paddingHorizontal",
  "paddingVertical",
  "paddingTop",
  "paddingRight",
  "paddingBottom",
  "paddingLeft",
  "margin",
  "marginHorizontal",
  "marginVertical",
  "marginTop",
  "marginRight",
  "marginBottom",
  "marginLeft",
  "paddingStart",
  "paddingEnd",
  "marginStart",
  "marginEnd",
]);
const insetKeys = new Set([
  "inset",
  "top",
  "right",
  "bottom",
  "left",
  "start",
  "end",
]);
/** The props that take a style; errors name the prop that held the bad value. */
export type StyleProp =
  | "style"
  | "focusStyle"
  | "hoverStyle"
  | "pressedStyle"
  | "dropStyle"
  | "selectedStyle"
  | "inactiveStyle";
/**
 * Whether a TextInput in `style`, a `normalizeStyle` result, draws the Mac's text-field
 * frame (HUE-1), and a ProgressBar its track's edge: it has no box of its own. One of these
 * fields takes the whole frame off at any value, so `borderWidth: 0` leaves a bare input.
 */
export function framed(style: Style): boolean {
  return !(
    ["background", "border_color", "border_width", "border_radius"] as const
  ).some((field) => style[field] !== undefined);
}
/** Inline objects take one own-key pass; registered objects reuse per-kind results. */
export function normalizeStyle(
  input: StyleInput<ViewStyle | TextStyle>,
  component: string,
  prop: StyleProp = "style",
): Style {
  if (!input) return emptyStyle;
  if (Array.isArray(input)) {
    // `[styles.row, on && styles.on]` while off is `styles.row`, so it shares its result.
    const set = input.filter(Boolean);
    if (!set[1]) return normalizeStyle(set[0], component, prop);
  }
  const kinds = cached.get(input as object);
  let result = kinds?.get(component);
  if (!result) {
    result = normalizeUncached(input, component, prop);
    kinds?.set(component, result);
  }
  return result;
}
function normalizeUncached(
  input: StyleInput<ViewStyle | TextStyle>,
  component: string,
  prop: StyleProp,
): Style {
  // Arrays must merge before validation: an overridden invalid value is ignored.
  let flat: object;
  if (Array.isArray(input)) {
    const merged: Record<string, unknown> = {};
    const flatten = (value: StyleInput<ViewStyle | TextStyle>): void => {
      if (!value) return;
      if (Array.isArray(value)) {
        for (const entry of value) flatten(entry);
      } else {
        for (const key of Object.keys(value))
          merged[key] = Reflect.get(value, key);
      }
    };
    flatten(input);
    flat = merged;
  } else flat = input || {};
  const output: Style = {};
  const edges: Record<string, number | "auto"> = Object.create(null);
  const insets: Record<string, Inset[number]> = Object.create(null);
  let flex: number | undefined;
  // Cleared before the loop, as a handler that throws leaves its keys behind; cast to
  // the declared type, so flow analysis sees the handlers' writes.
  shadow = undefined as typeof shadow;
  for (const key of Object.keys(flat)) {
    const value: unknown = Reflect.get(flat, key);
    // An undefined value is the key absent, as in React Native, where
    // `{ width: wide ? 10 : undefined }` is common and a later array entry unsets.
    if (value === undefined) continue;
    const label = `${prop}.${key}`;
    if (key === "flex") {
      flex = numeric(value, component, label);
      continue;
    }
    // A width is an edge of the `border` family, a radius one of `radius`.
    const border =
      /^border(?:(Top|Right|Bottom|Left|Start|End)?Width|((?:Top|Bottom)(?:Left|Right|Start|End))?Radius)$/.exec(
        key,
      );
    if (border) {
      edges[
        border[0].endsWith("Width")
          ? `border${border[1] ?? ""}`
          : `radius${border[2] ?? ""}`
      ] = numeric(value, component, label);
      continue;
    }
    if (edgeKeys.has(key)) {
      const margin = key.startsWith("margin");
      edges[key] =
        margin && value === "auto"
          ? value
          : numeric(value, component, label, margin);
      continue;
    }
    if (insetKeys.has(key)) {
      insets[key] = length(value, component, label, true);
      continue;
    }
    if (key === "display") {
      if (value !== "none" && value !== "flex")
        invalid(component, label, value);
      displays.set(output, value === "none");
      continue;
    }
    const handler = handlers[key];
    if (!handler) unsupported(component, label, "style key");
    if (
      (component === "View" && textKeys.has(key)) ||
      (component === "Text" && key === "overflow") ||
      ((component === "Text" || component === "TextInput") &&
        key === "flexWrap") ||
      (component === "TextInput" && key.startsWith("textDecoration")) ||
      (unshadowed.has(component) && key.startsWith("shadow"))
    )
      unsupported(component, label, `on ${component}`);
    handler(output, value, component, label);
  }
  if (shadow) {
    shadows.add(output);
    const [red, green, blue, alpha] = shadow.color ?? [0, 0, 0, 255];
    const shown = Math.round(alpha * (shadow.opacity ?? 0));
    // Nothing is drawn below one alpha step, so nothing is sent; an overlay sends a
    // transparent shadow instead (`normalizeOverlay`).
    if (shown)
      output.shadow = {
        color: [red, green, blue, shown],
        offset_x: shadow.x ?? 0,
        offset_y: shadow.y ?? -3,
        blur: shadow.blur ?? 3,
      };
  }
  if (flex !== undefined) {
    output.grow ??= flex;
    output.shrink ??= flex > 0 ? 1 : 0;
    output.basis ??= flex > 0 ? { points: 0 } : "auto";
  }
  const declaredEdges = Object.keys(edges);
  if (declaredEdges.length) {
    // The first declared key of `suffixes` in `family`, else the family key, else 0.
    const pick = (family: string, ...suffixes: string[]) => {
      for (const suffix of suffixes) {
        const value = edges[family + suffix];
        if (value !== undefined) return value;
      }
      return edges[family] ?? 0;
    };
    for (const family of edgeFamilies) {
      // `edges` holds only declared keys, each named after its family.
      if (!declaredEdges.some((key) => key.startsWith(family))) continue;
      // A write through the family key takes only what both fields take. Only margin
      // keys parse "auto", so each tuple fits the field it is written to. Start and End
      // are Left and Right (left to right), and win over them as in Yoga; a border has
      // no Vertical or Horizontal key.
      const sides = [
        pick(family, "Top", "Vertical"),
        pick(family, "End", "Right", "Horizontal"),
        pick(family, "Bottom", "Vertical"),
        pick(family, "Start", "Left", "Horizontal"),
      ] as Edges;
      if (family === "border") output.border_width = uniform(sides);
      else output[family] = sides;
    }
    if (declaredEdges.some((key) => key.startsWith("radius")))
      output.border_radius = uniform([
        pick("radius", "TopStart", "TopLeft"),
        pick("radius", "TopEnd", "TopRight"),
        pick("radius", "BottomEnd", "BottomRight"),
        pick("radius", "BottomStart", "BottomLeft"),
      ] as Edges);
  }
  // Like the edge families, one side completes the whole wire tuple; `insets` holds
  // only declared keys.
  if (Object.keys(insets).length)
    output.inset = [
      insets.top ?? insets.inset ?? "auto",
      insets.end ?? insets.right ?? insets.inset ?? "auto",
      insets.bottom ?? insets.inset ?? "auto",
      insets.start ?? insets.left ?? insets.inset ?? "auto",
    ];
  return output;
}
const edgeFamilies = ["padding", "margin", "border"] as const;

/** Four equal border widths or radii are one number on the wire, as before v63. */
function uniform(four: Edges): number | Edges {
  return four.every((value) => value === four[0]) ? four[0] : four;
}

/** Whether `style`, a `normalizeStyle` result, declared `display: "none"`. */
export function displayNone(style: Style): boolean {
  return displays.get(style) === true;
}

/** Wire fields an overlay sends resolved from the base style under it. */
const completedFields = [
  "padding",
  "margin",
  "inset",
  "grow",
  "shrink",
  "basis",
  "border_width",
  "border_radius",
] as const;

/**
 * Normalizes a hover or pressed overlay that native applies over `base`, field by wire
 * field. Padding, margin, inset, border widths and radii are one wire field each,
 * `flex` sets three and the four shadow keys make one, so an overlay that touches them
 * sends those fields resolved from `[base, overlay]`: a hover `paddingTop` keeps the
 * base's other edges instead of zeroing them, and a hover `shadowRadius` keeps the
 * base's colour, offset and opacity.
 */
export function normalizeOverlay(
  base: StyleInput<ViewStyle | TextStyle>,
  overlay: StyleInput<ViewStyle | TextStyle>,
  component: string,
  prop: Exclude<StyleProp, "style">,
): Style {
  const own = normalizeStyle(overlay, component, prop);
  // Checked on the overlay's own result: the merge below carries the base's display,
  // and a registered overlay may come from a cache filled for a base style.
  if (displays.has(own))
    unsupported(component, `${prop}.display`, `in ${prop}`);
  const shadowed = shadows.has(own);
  if (!shadowed && !completedFields.some((field) => own[field] !== undefined))
    return own;
  const merged = normalizeStyle([base, overlay], component, prop);
  // `own` may be a cached result shared by every user of a registered style.
  const completed: Style = { ...own };
  const complete = <Field extends (typeof completedFields)[number]>(
    field: Field,
  ) => {
    if (own[field] !== undefined && merged[field] !== undefined)
      completed[field] = merged[field];
  };
  for (const field of completedFields) complete(field);
  // Any shadow key sends the shadow `[base, overlay]` resolves to, and a transparent
  // one when that draws nothing, so the overlay replaces the base's either way.
  if (shadowed)
    completed.shadow = merged.shadow ?? {
      color: [0, 0, 0, 0],
      offset_x: 0,
      offset_y: 0,
      blur: 0,
    };
  return completed;
}
