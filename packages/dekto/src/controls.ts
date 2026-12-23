import { createElement, type ReactNode, useReducer } from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import {
  Pressable,
  type PressableProps,
  Text,
  type TextProps,
  View,
  type ViewProps,
} from "./components.js";
import { textLabel } from "./controls-label.js";
import type { FocusProps, FocusTargetProps } from "./focus-props.js";
import type { HostProps } from "./shadow-tree.js";
import {
  type ColorPair,
  type ColorValue,
  framed,
  normalizeStyle,
  parseColor,
  plainColor,
  resolvedColor,
  type StyleInput,
  StyleSheet,
  shade,
  type ViewStyle,
} from "./style.js";

/** Props shared by Checkbox and Switch. */
interface ToggleProps
  extends Pick<FocusTargetProps, "ref">,
    Pick<
      AccessibilityProps,
      "accessibilityLabel" | "aria-label" | "accessibilityHint"
    > {
  /**
   * Removes press and Tab focus and declares the disabled state. The control draws
   * AppKit's disabled face and its children are faded, so unset label text takes
   * AppKit's disabled control ink.
   */
  disabled?: boolean;
  /** Style of the pressable row that holds the control and its children. */
  style?: StyleInput<ViewStyle>;
  /**
   * Label content after the control, laid out in one row View (gap 8, centred) that
   * fades when disabled. Plain text, such as `Lamp {count}`, goes into one Text there.
   * It is part of the press target, and an unlabelled control is named by its text.
   */
  children?: ReactNode;
}

export interface CheckboxProps extends ToggleProps {
  /** The checked state; `"mixed"` is indeterminate. The app owns it. */
  value: boolean | "mixed";
  /** Called on press with the requested state: `true` from `false` or `"mixed"`. */
  onValueChange?: (value: boolean) => void;
  /**
   * Fill of a checked or mixed box, in place of the accent colour. An off box is black at
   * 25/255 in Light and white at 25/255 in Dark, whatever this says. A checked or mixed box
   * is grey, whatever its colour, while it is disabled and in a window that is not key.
   */
  color?: string;
}

export interface SwitchProps extends ToggleProps {
  /** Whether the switch is on. The app owns it. */
  value: boolean;
  /** Called on press with the requested state, the negation of `value`. */
  onValueChange?: (value: boolean) => void;
  /**
   * Track fill for each state. Off defaults to black at 25/255 in Light and white at 25/255
   * in Dark, on to the accent colour.
   * A disabled switch draws an app's `true` track at 180/255 of its alpha and a `false` one
   * at 111/255. In a window that is not key the `true` track is grey, whatever its colour.
   */
  trackColor?: { false?: string; true?: string };
  /** Fill of the thumb; defaults to white. A soft shadow sets it off from the track. */
  thumbColor?: string;
}

/**
 * The off face of a checkbox or radio and the off track of a switch. AppKit draws
 * all three as one flat ink with no line: black at 25/255 in Light, 230 on white (look-5's
 * and hue-11's offscreen probes), and white at 25/255 in Dark (DARK-3).
 */
const OFF_FACE: ColorPair = {
  light: "#00000019",
  dark: AppKitColor.TOGGLE_OFF_DARK,
};

// AppKit fills a checked box with its own shade of the accent; Dekto draws the person's
// accent itself in both appearances, as SegmentedControl does (DARK-2). Native resolves every
// one of these (HUE-1), so no toggle reads the appearance.
//
// Disabled faces (docs/gpui/components/button.md, "Disabled faces"). look-2's offscreen
// probe of disabled NSButton checkboxes and radios and NSSwitch (cacheDisplay over black
// and over white, solved for alpha): an off face or track is black or white at 13/255
// (242 on white and 41 on the 30 window, as desk-2 read them on screen).

/** Internal: what AppKit leaves of a disabled filled face's alpha (hue-10's probe). */
export const DISABLED_FILL_ALPHA = 180 / 255;

/**
 * Internal: the accent on a disabled NSSwitch that is on, and on the selected segment of a
 * disabled NSSegmentedControl. hue-10's offscreen probe draws both at 180/255. The colour
 * under that alpha is the one that lands on desk-22's on-screen readings (Light 95,157,247 on
 * white, Dark 33,98,188 on the window): the probe's own, (0,116,243) and (11,128,255), has
 * less red, as AppKit blends in the display's colour space and Dekto in sRGB. No system
 * colour is that dimmed accent, so it is the blue one's whatever the accent.
 */
export const DISABLED_ACCENT: ColorPair = {
  light: "#1c74f4b4",
  dark: "#227ffeb4",
};

// A filled toggle without its accent, by hue-5d's offscreen probe of NSButton's checkbox and
// radio and of NSSwitch in a window that is not key (macOS 27.2): a face of black or white
// at 36/255 with no stroke, 19/255 when disabled, whatever the accent, `bezelColor` or
// `contentTintColor`. Over it the mark totals 222/255, and disabled 80 in Light and 77 in
// Dark, which is the label ink and the tertiary one. Off faces, tracks and the thumb do not
// change. A disabled checkbox or radio has this look in a key window too (hue-10's probe, and
// desk-22 on screen: 236 in Light and 46 in Dark); only a disabled switch keeps its accent
// there.
const greyLook = (face: ColorPair, ink: "label" | "tertiaryLabel") =>
  StyleSheet.create({
    face: { backgroundColor: face },
    check: { color: ink },
    dot: { backgroundColor: ink },
  });
const GREY = greyLook({ light: "#00000024", dark: "#ffffff24" }, "label");
const DISABLED_GREY = greyLook(
  { light: "#00000013", dark: "#ffffff13" },
  "tertiaryLabel",
);

/** Internal: a filled toggle without its accent: its face, a check mark, and a dash or dot. */
export const greyToggle = (disabled: boolean) =>
  disabled ? DISABLED_GREY : GREY;

/** The disabled off face of a toggle. */
const DISABLED_OFF: ColorPair = {
  light: "#0000000d",
  dark: "#ffffff0d",
};

const styles = StyleSheet.create({
  // The face has the focus ring, which takes no layout.
  control: {
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
    padding: 2,
    borderRadius: 6,
    cursor: "pointer",
  },
  disabled: { cursor: "default" },
  // The app's label: laid out as it would be in the row, and faded when disabled. No
  // min-content floor, so an app Text with `minWidth: 0` wraps inside a narrow row.
  label: { flexDirection: "row", alignItems: "center", gap: 8, minWidth: 0 },
  faded: { opacity: AppKitOpacity.DISABLED },
  // Faces never shrink, so a long label wraps or overflows beside the whole face.
  face: {
    width: 16,
    height: 16,
    flexShrink: 0,
    backgroundColor: OFF_FACE,
    alignItems: "center",
    justifyContent: "center",
  },
  disabledFace: { backgroundColor: DISABLED_OFF },
  box: { borderRadius: 5.5 },
  // NSButton's marks: this glyph's ink is 10 x 9.5 pt at (3, 3.5) of the box at 2x, as
  // AppKit's check mark is, with a stroke a little thinner.
  check: {
    color: "#ffffff",
    fontSize: 13.5,
    fontWeight: "bold",
    lineHeight: 14,
  },
  dash: { width: 7, height: 2, borderRadius: 1, backgroundColor: "#ffffff" },
  // NSSwitch's, 54 x 24 at every control size: a capsule of 32 x 20 that travels 18 (hue-11's
  // offscreen probe, macOS 27.2).
  track: {
    width: 54,
    height: 24,
    flexShrink: 0,
    borderRadius: 12,
    padding: 2,
    transitionDuration: 150,
    transitionEasing: "ease_out",
  },
  // Two shadows are the thumb's only edge, the same in every state and appearance, fitted to
  // NSSwitch and NSSlider on a screen (desk-23): a wide one under a tight one. `slider.rs`
  // draws the same two. A View casts one, so the box that moves casts the wide one and the
  // face that fills it the tight one.
  thumb: {
    width: 32,
    height: 20,
    borderRadius: 10,
    shadowRadius: 10,
    shadowOffset: { width: 0, height: 2.5 },
    shadowOpacity: 0.095,
    marginLeft: 0,
    transitionDuration: 150,
    transitionEasing: "ease_out",
  },
  thumbOn: { marginLeft: 18 },
  thumbFace: {
    height: "100%",
    borderRadius: 10,
    shadowRadius: 1.75,
    shadowOffset: { width: 0, height: 1 },
    shadowOpacity: 0.075,
  },
});

/**
 * Internal: an app's toggle label in one View that fades when `disabled`, so its unset
 * text lands on AppKit's disabled control ink while the face keeps full opacity. Plain
 * text goes into one Text in it. No children, no View.
 */
function appLabel(props: ToggleProps): ReactNode {
  const { children } = props;
  return children === undefined ||
    children === null ||
    typeof children === "boolean"
    ? children
    : createElement(
        View,
        { style: [styles.label, props.disabled === true && styles.faded] },
        textLabel(children),
      );
}

/** The faded style of a disabled toggle's own label text. */
export const fadedLabel = styles.faded;

/**
 * Internal: the face of a checkbox or radio, as View props: 16 x 16 in the corners of `shape`,
 * flat, and filled with `color` when `filled`, or with AppKit's grey while disabled or in a
 * window that is not key. Native draws the focus ring round it while its row has the focus.
 */
export const toggleFace = (
  shape: ViewStyle,
  filled: boolean,
  disabled: boolean,
  color: string,
): ViewProps => ({
  style: [
    styles.face,
    shape,
    filled
      ? disabled
        ? DISABLED_GREY.face
        : { backgroundColor: color }
      : disabled && styles.disabledFace,
  ],
  focusRing: true,
  ...(filled && !disabled && { inactiveStyle: GREY.face }),
});

/**
 * The pressable row of a toggle: its semantics, press and focus, then the control, whose own
 * `focusRing` native draws for the row, and its label.
 */
export function toggle(
  props: ToggleProps,
  role: "checkbox" | "switch" | "radio",
  checked: boolean | "mixed",
  press: () => void,
  control: ReactNode,
  label: ReactNode,
): ReactNode {
  const disabled = props.disabled === true;
  const row: PressableProps = {
    style: [styles.control, props.style, disabled && styles.disabled],
    focusable: !disabled && "keyboard",
    accessibilityRole: role,
    accessibilityState: { checked, disabled },
  };
  if (!disabled) row.onPress = press;
  if (props.ref !== undefined) row.ref = props.ref;
  if (props.accessibilityLabel !== undefined)
    row.accessibilityLabel = props.accessibilityLabel;
  if (props["aria-label"] !== undefined)
    row["aria-label"] = props["aria-label"];
  if (props.accessibilityHint !== undefined)
    row.accessibilityHint = props.accessibilityHint;
  return createElement(Pressable, row, control, label);
}

/**
 * A tri-state checkbox built from Pressable and Views; the state lives in JS. Space
 * and Enter press it while it has focus, as they press any focused Pressable.
 */
export function Checkbox(props: CheckboxProps): ReactNode {
  const { value } = props;
  if (value !== true && value !== false && value !== "mixed")
    throw new TypeError(
      `Checkbox value must be true, false or "mixed": ${String(value)}`,
    );
  const disabled = props.disabled === true;
  const color = plainColor(props.color, "Checkbox", "color") ?? "accent";
  const grey = greyToggle(disabled);
  // The mark is decoration: the checked state is declared on the row.
  const mark =
    value === true
      ? createElement(
          Text,
          {
            style: [styles.check, disabled && grey.check],
            ...(!disabled && { inactiveStyle: grey.check }),
            accessibilityElementsHidden: true,
          },
          "✓",
        )
      : value === "mixed"
        ? createElement(View, {
            style: [styles.dash, disabled && grey.dot],
            ...(!disabled && { inactiveStyle: grey.dot }),
          })
        : null;
  const box = createElement(
    View,
    toggleFace(styles.box, value !== false, disabled, color),
    mark,
  );
  const callback = props.onValueChange;
  return toggle(
    props,
    "checkbox",
    value,
    () => callback?.(value !== true),
    box,
    appLabel(props),
  );
}

/**
 * An on/off switch built from Pressable and Views; the state lives in JS. Toggling
 * natively animates the track fill and thumb margin; reduce motion snaps both.
 */
export function Switch(props: SwitchProps): ReactNode {
  const { value } = props;
  if (typeof value !== "boolean")
    throw new TypeError(`Switch value must be a boolean: ${String(value)}`);
  const disabled = props.disabled === true;
  const on = plainColor(props.trackColor?.true, "Switch", "trackColor.true");
  const off = plainColor(props.trackColor?.false, "Switch", "trackColor.false");
  // An app's off track has no AppKit twin to measure: 111/255 is about what the disabled
  // default keeps of its alpha, 13 of 25.
  const [own, fallback, alpha] = value
    ? [on, disabled ? DISABLED_ACCENT : "accent", DISABLED_FILL_ALPHA]
    : [off, disabled ? DISABLED_OFF : OFF_FACE, 111 / 255];
  const fill =
    own === undefined
      ? fallback
      : disabled
        ? shade(own, 1, alpha, "Switch", "trackColor")
        : own;
  const thumb = createElement(
    View,
    { style: [styles.thumb, value && styles.thumbOn] },
    createElement(View, {
      style: [
        styles.thumbFace,
        {
          backgroundColor:
            // NSSwitch's is opaque white on and off, enabled and disabled, in both
            // appearances and in a window that is not key (hue-10's probe, macOS 27.2).
            plainColor(props.thumbColor, "Switch", "thumbColor") ?? "#ffffff",
        },
      ],
    }),
  );
  const track = createElement(
    View,
    {
      style: [styles.track, { backgroundColor: fill }],
      focusRing: true,
      ...(value && { inactiveStyle: greyToggle(disabled).face }),
    },
    thumb,
  );
  const callback = props.onValueChange;
  return toggle(
    props,
    "switch",
    value,
    () => callback?.(!value),
    track,
    appLabel(props),
  );
}

/** Declaration of an indeterminate native progress arc, with no default label. */
export interface ActivityIndicatorProps extends AccessibilityProps {
  /** Whether the arc is visible and rotating; defaults to true. */
  animating?: boolean;
  /** Diameter in points: small is 20 (default), large is 36. */
  size?: "small" | "large" | number;
  /**
   * Arc colour: one colour, a `ColorPair` or a `SystemColor`. Defaults natively to #999999
   * and is never inherited.
   */
  color?: ColorValue;
  /** Box style, applied after the size defaults. */
  style?: StyleInput<ViewStyle>;
}

/**
 * A native progress arc that animates without JS and freezes under reduce motion.
 * Stopping hides the arc while retaining its box. There is no hidesWhenStopped
 * prop because native stopped indicators always have that behavior.
 */
export function ActivityIndicator(props: ActivityIndicatorProps): ReactNode {
  const {
    size = "small",
    color,
    style,
    animating = true,
    ...accessibility
  } = props;
  const diameter = size === "small" ? 20 : size === "large" ? 36 : size;
  if (typeof diameter !== "number")
    throw new TypeError(
      `ActivityIndicator size must be small, large or a number: ${String(size)}`,
    );
  return createElement("ActivityIndicator", {
    ...accessibility,
    animating,
    style: [
      { width: diameter, height: diameter },
      style,
      color === undefined ? false : { color },
    ],
  });
}

/** Shared native range control options. */
interface SliderOptions
  extends FocusProps<ViewStyle>,
    Pick<FocusTargetProps, "ref">,
    AccessibilityProps {
  /** Lower bound, default 0. */
  minimumValue?: number;
  /** Upper bound, default 1. */
  maximumValue?: number;
  /** Step anchored at minimumValue; default 0 means continuous. */
  step?: number;
  disabled?: boolean;
  /**
   * The filled part; defaults to the accent colour. Each tint is one colour, a `ColorPair` or
   * a `SystemColor`. The filled part is grey in a window that is not key and while the slider
   * is disabled.
   */
  minimumTrackTintColor?: ColorValue;
  /** The empty part; defaults to black at 25/255 in Light and white at 25/255 in Dark. */
  maximumTrackTintColor?: ColorValue;
  thumbTintColor?: ColorValue;
  style?: StyleInput<ViewStyle>;
  hoverStyle?: StyleInput<ViewStyle>;
  pressedStyle?: StyleInput<ViewStyle>;
  hidden?: boolean;
  onValueChange?: (value: number) => void;
  onSlidingStart?: (value: number) => void;
  onSlidingComplete?: (value: number) => void;
}

/**
 * Mode is fixed at mount; remount with a new key to change it. Controlled sliders
 * reconcile native changes to `value`; accept edits by updating it in onValueChange.
 */
export type SliderProps = SliderOptions &
  (
    | {
        /** Controlled value, clamped and snapped to the declared range. */
        value: number;
        defaultValue?: never;
      }
    | {
        value?: never;
        /** Initial value only; later changes are ignored. */
        defaultValue?: number;
      }
  );

/** A fresh object ensures ignored native changes still cause a React commit. */
const renewSlider = (_: object) => ({});

/** Throws unless every value is a finite number within the wire's magnitude bound. */
function checkNumbers(component: string, values: unknown[]): void {
  for (const value of values)
    if (
      typeof value !== "number" ||
      !Number.isFinite(value) ||
      Math.abs(value) > Number.MAX_SAFE_INTEGER
    )
      throw new TypeError(
        `${component} numbers must be finite and within the safe magnitude bound`,
      );
}

/**
 * Native slider: dragging and painting continue while JS is busy.
 * Every delivered onSlidingStart is paired with one onSlidingComplete, including
 * when hidden mid-slide, unless unmounted. Completion uses the last native value
 * observed by JS, using the current completion callback or the callback present
 * at slide start if it was removed. The default height is 16 points; user style wins.
 * Keyboard focus (Tab, not a click) draws the system's focus ring round the thumb, whatever
 * the tints; a focusStyle replaces it.
 */
export function Slider(props: SliderProps): ReactNode {
  const [, reconcileInput] = useReducer(renewSlider, {});
  const {
    value: controlledValue,
    defaultValue,
    minimumValue = 0,
    maximumValue = 1,
    step = 0,
    disabled = false,
    minimumTrackTintColor,
    maximumTrackTintColor,
    thumbTintColor,
    style,
    ...common
  } = props;
  checkNumbers("Slider", [
    minimumValue,
    maximumValue,
    step,
    defaultValue === undefined ? minimumValue : defaultValue,
    controlledValue === undefined ? minimumValue : controlledValue,
  ]);
  if (step < 0 || maximumValue < minimumValue)
    throw new TypeError(
      "Slider requires nonnegative step and maximumValue >= minimumValue",
    );
  if (typeof disabled !== "boolean")
    throw new TypeError("Slider disabled must be boolean");
  return createElement("Slider", {
    ...common,
    reconcileInput,
    focusable: !disabled && (props.focusable ?? true),
    style: [{ height: 16 }, style],
    slider: {
      min: minimumValue,
      max: maximumValue,
      step,
      ...(controlledValue === undefined
        ? { default_value: defaultValue ?? minimumValue }
        : {
            value: controlledValue,
            ...(defaultValue === undefined
              ? {}
              : { default_value: defaultValue }),
          }),
      disabled,
      value_change: Boolean(
        props.onValueChange || props.onSlidingStart || props.onSlidingComplete,
      ),
      slide: Boolean(props.onSlidingStart || props.onSlidingComplete),
      ...(minimumTrackTintColor === undefined
        ? {}
        : {
            fill_color: resolvedColor(
              minimumTrackTintColor,
              "Slider",
              "minimumTrackTintColor",
            ),
          }),
      ...(maximumTrackTintColor === undefined
        ? {}
        : {
            track_color: resolvedColor(
              maximumTrackTintColor,
              "Slider",
              "maximumTrackTintColor",
            ),
          }),
      ...(thumbTintColor === undefined
        ? {}
        : {
            thumb_color: resolvedColor(
              thumbTintColor,
              "Slider",
              "thumbTintColor",
            ),
          }),
    },
  });
}

/** Options of the native arrows-only Stepper. */
interface StepperOptions
  extends FocusProps<ViewStyle>,
    Pick<FocusTargetProps, "ref">,
    AccessibilityProps {
  /** Lower bound, default 0. */
  minimumValue?: number;
  /** Upper bound, default 59 (the AppKit default); at least minimumValue. */
  maximumValue?: number;
  /** Amount one arrow press adds or removes; strictly positive, default 1. */
  step?: number;
  /**
   * Whether stepping past an end continues from the other end; default true, as
   * in AppKit. Without wrapping a press past an end stops at that end.
   */
  wraps?: boolean;
  /** Whether a held arrow repeats (after 500 ms, then every 100 ms); default true. */
  autorepeat?: boolean;
  /** Refuses native input and focus, and declares the disabled state. */
  disabled?: boolean;
  /** Box style. With no width or height the native leaf keeps its own size. */
  style?: StyleInput<ViewStyle>;
  hoverStyle?: StyleInput<ViewStyle>;
  pressedStyle?: StyleInput<ViewStyle>;
  hidden?: boolean;
  /** Called with each native change; never for a reply to the app's own value. */
  onValueChange?: (value: number) => void;
}

/**
 * Mode is fixed at mount; remount with a new key to change it. A controlled
 * stepper reconciles native changes to `value`; accept a step by updating it in
 * onValueChange.
 */
export type StepperProps = StepperOptions &
  (
    | {
        /** Controlled value, clamped to the declared range. */
        value: number;
        defaultValue?: never;
      }
    | {
        value?: never;
        /** Initial value only, clamped; later changes are ignored. Default minimumValue. */
        defaultValue?: number;
      }
  );

/**
 * Native up/down arrows that step a number: pressing, holding and arrow keys keep
 * stepping while JS is busy. The leaf draws no number; show the value beside it,
 * for example in a Text or TextInput. Set accessibilityLabel to name it.
 */
export function Stepper(props: StepperProps): ReactNode {
  const [, reconcileInput] = useReducer(renewSlider, {});
  const {
    value: controlledValue,
    defaultValue,
    minimumValue = 0,
    maximumValue = 59,
    step = 1,
    wraps = true,
    autorepeat = true,
    disabled = false,
    ...common
  } = props;
  checkNumbers("Stepper", [
    minimumValue,
    maximumValue,
    step,
    defaultValue === undefined ? minimumValue : defaultValue,
    controlledValue === undefined ? minimumValue : controlledValue,
  ]);
  if (step <= 0 || maximumValue < minimumValue)
    throw new TypeError(
      "Stepper requires positive step and maximumValue >= minimumValue",
    );
  for (const flag of [wraps, autorepeat, disabled])
    if (typeof flag !== "boolean")
      throw new TypeError(
        "Stepper wraps, autorepeat and disabled must be boolean",
      );
  return createElement("Stepper", {
    ...common,
    reconcileInput,
    focusable: !disabled && (props.focusable ?? true),
    stepper: {
      min: minimumValue,
      max: maximumValue,
      step,
      ...(controlledValue === undefined ? {} : { value: controlledValue }),
      ...(defaultValue === undefined ? {} : { default_value: defaultValue }),
      wraps,
      autorepeat,
      disabled,
      value_change: Boolean(props.onValueChange),
    },
  });
}

/** A determinate horizontal progress bar; use ActivityIndicator for unknown progress. */
export interface ProgressBarProps
  extends Pick<
    AccessibilityProps,
    | "accessibilityLabel"
    | "aria-label"
    | "accessibilityHint"
    | "tooltip"
    | "accessibilityElementsHidden"
    | "aria-hidden"
  > {
  /**
   * Completed fraction. A finite number is clamped to 0..1, so rounding just past an
   * end draws an empty or full bar, as Slider clamps its value; -0 is 0. NaN,
   * infinities and non-numbers throw a TypeError during render.
   */
  value: number;
  /** Fill colour; defaults to the accent colour. In a window that is not key the fill is grey. */
  color?: string;
  /**
   * Track colour; defaults to black at 15/255 in Light and white at 20/255 in Dark, with an
   * edge of half a point. When set it wins over a `style` background and has no edge.
   */
  trackColor?: string;
  /**
   * Track style, after the defaults of width 160, height 8 and borderRadius 4. With no
   * `width`, an `alignSelf: "stretch"` here drops the default width, so the bar stretches
   * across a column. It is never narrower than 160 unless `minWidth` says so, as in a row,
   * where a stretch is vertical. Its
   * background replaces the default track colour but not an explicit `trackColor`.
   * A background, border or corner radius here takes the default track's edge off.
   * Padding and borders shrink the area the fill spans; the fill keeps radius 4.
   */
  style?: StyleInput<ViewStyle>;
  /** Removes the bar from layout, paint and the semantic tree. */
  hidden?: boolean;
}

// NSProgressIndicator's bar, drawn offscreen (DARK-3, hue-12) and seen on a screen (desk-23):
// 8 pt thick with round ends, its empty part a faint ink with an edge that the fill covers, and
// a fill of the nominal accent. In a window that is not key the fill is grey 170 in both
// appearances, under every accent (hue-5d's probe). NSProgressIndicator has no colour of an
// app's own; NSSlider greys its `trackFillColor`, so `color` turns grey too.
const PROGRESS_TRACK = {
  height: 8,
  borderRadius: 4,
  backgroundColor: {
    light: "#0000000f",
    dark: AppKitColor.CONTROL_FILL_DARK,
  },
} as const satisfies ViewStyle;
const progressStyles = StyleSheet.create({
  track: { width: 160, ...PROGRESS_TRACK },
  // A definite width wins over a stretch, so a bar the app stretches has none of its own and
  // takes its parent's. The minimum keeps it from shrinking to its fill in a row, where a
  // stretch is vertical. A grow needs no such track: the width is only the basis it starts
  // from, and the bar shrinks below it (controls-1's on-screen probe).
  stretchedTrack: { minWidth: 160, ...PROGRESS_TRACK },
  // No border of the track's, which would be drawn over the fill. Over the track it comes to
  // AppKit's black at 32/255 and white at 29/255.
  edge: {
    position: "absolute",
    inset: 0,
    borderRadius: 4,
    borderWidth: 0.5,
    borderColor: { light: "#00000012", dark: "#ffffff0a" },
  },
  // At least 4 pt of fill show, at 0 too. A clip cuts square, so the fill in it is never
  // narrower than the bar's two round ends and begins as the bar does.
  shown: { height: "100%", minWidth: 4, flexShrink: 0, overflow: "hidden" },
  fill: { height: "100%", minWidth: 8, borderRadius: 4 },
  inactiveFill: { backgroundColor: "#aaaaaa" },
});

/**
 * A bar of Views: a track that declares one read-only `progressbar` semantic with the
 * numeric value `{now: value, min: 0, max: 1}`, its edge, and an accessibility-hidden fill
 * whose width is that fraction of the track's content box, 4 points at least. Changes snap:
 * width has no native transition. The bar has no default name; give it a label.
 */
export function ProgressBar(props: ProgressBarProps): ReactNode {
  const { value, color, trackColor } = props;
  if (typeof value !== "number" || !Number.isFinite(value))
    throw new TypeError(
      `ProgressBar value must be a finite number: ${String(value)}`,
    );
  // Math.max(-0, 0) is +0, so a clamped -0 is already canonical.
  const fraction = Math.min(Math.max(value, 0), 1);
  const fill = createElement(
    View,
    {
      accessibilityElementsHidden: true,
      style: [progressStyles.shown, { width: `${fraction * 100}%` }],
    },
    createElement(View, {
      style: [
        progressStyles.fill,
        {
          backgroundColor:
            plainColor(color, "ProgressBar", "color") ?? "accent",
        },
      ],
      inactiveStyle: progressStyles.inactiveFill,
    }),
  );
  const own = normalizeStyle(props.style, "View");
  const stretched = own.width === undefined && own.align_self === "stretch";
  // An app's own track has its own look, by the rule a TextInput's frame has.
  const edge =
    trackColor === undefined &&
    framed(own) &&
    createElement(View, {
      accessibilityElementsHidden: true,
      style: progressStyles.edge,
    });
  // Named props only: an untyped caller's press, focus or children never reach it.
  const track: ViewProps = {
    accessibilityRole: "progressbar",
    accessibilityValue: { now: fraction, min: 0, max: 1 },
    style: [
      stretched ? progressStyles.stretchedTrack : progressStyles.track,
      props.style,
      trackColor === undefined
        ? false
        : {
            backgroundColor: plainColor(
              trackColor,
              "ProgressBar",
              "trackColor",
            ),
          },
    ],
  };
  if (props.hidden !== undefined) track.hidden = props.hidden;
  if (props.accessibilityLabel !== undefined)
    track.accessibilityLabel = props.accessibilityLabel;
  if (props["aria-label"] !== undefined)
    track["aria-label"] = props["aria-label"];
  if (props.accessibilityHint !== undefined)
    track.accessibilityHint = props.accessibilityHint;
  if (props.tooltip !== undefined) track.tooltip = props.tooltip;
  if (props.accessibilityElementsHidden !== undefined)
    track.accessibilityElementsHidden = props.accessibilityElementsHidden;
  if (props["aria-hidden"] !== undefined)
    track["aria-hidden"] = props["aria-hidden"];
  return createElement(View, track, edge, fill);
}

/** A labelled push button that looks as macOS draws one, in any appearance and accent (HUE-1). */
export interface ButtonProps
  extends Pick<FocusTargetProps, "ref">,
    Pick<
      AccessibilityProps,
      "accessibilityLabel" | "aria-label" | "accessibilityHint" | "tooltip"
    > {
  /** Visible text and the default accessible name. */
  title: string;
  /** Called by native pointer, keyboard or assistive activation. */
  onPress?: () => void;
  /**
   * `"standard"` (the default) is the grey push button, `"accent"` the one filled with the
   * accent colour, for the main action of a window or sheet, and `"borderless"` a grey
   * title with no face, which darkens while it is held. The grey face is translucent, so a
   * button that floats over other content needs an opaque View right behind it.
   */
  variant?: "standard" | "accent" | "borderless";
  /**
   * Return presses this button, wherever the focus is in its sheet or window, also on
   * another button: give it to the one main action. A field's `onSubmit` comes first, and
   * so do a few others that do more with Return than be pressed. While this button is
   * `disabled`, Return presses no other button either. Without a `variant` it is an
   * `"accent"` one.
   */
  isDefault?: boolean;
  /** The action destroys something: a red title, or a red face when the button is filled. */
  destructive?: boolean;
  /**
   * Removes activation and focus, declares disabled and draws AppKit's disabled push
   * button: a grey face (none when borderless) and the title in the disabled control ink,
   * whatever the other props.
   */
  disabled?: boolean;
  /**
   * A face in this plain colour with a white title, darker under the pointer and when
   * held. It wins over `variant` and `destructive`.
   */
  color?: string;
}

// 24 pt high, as NSButton is (look-d's offscreen probe): the title's 16 pt line and 4 pt of
// padding above and below it. The sides are 12 pt.
const BUTTON_BODY = {
  borderRadius: 6,
  paddingVertical: 4,
  paddingHorizontal: 12,
  alignItems: "center",
  justifyContent: "center",
  cursor: "pointer",
} as const satisfies ViewStyle;
const BUTTON_TITLE = { fontSize: 13, lineHeight: 16 } as const;

// Whole styles, not parts an element joins: every button of one look then shares one
// normalized style. Their colours are names and pairs that native resolves, so no state
// and no change of appearance, accent or contrast runs JS (HUE-1).
const buttonStyles = StyleSheet.create({
  standard: { ...BUTTON_BODY, backgroundColor: "fill" },
  accent: { ...BUTTON_BODY, backgroundColor: "accent" },
  destructive: { ...BUTTON_BODY, backgroundColor: "destructive" },
  bare: BUTTON_BODY,
  // The same probe: a held NSButton's face is black or white at 43/255. No system colour
  // has that value.
  standardPressed: {
    backgroundColor: { light: "#0000002b", dark: "#ffffff2b" },
  },
  accentPressed: { backgroundColor: "accentPressed" },
  destructivePressed: { backgroundColor: "destructivePressed" },
  // A filled button in a window that is not key.
  grey: { backgroundColor: "fill" },
  title: { ...BUTTON_TITLE, color: "label" },
  // An NSButton with no border (`isBordered = false`), by hue-5c's offscreen probe: the
  // secondary label ink at rest, the label's while held, no face and no hover look. With
  // `contentTintColor` red, which is what a destructive one is here, the held title is the
  // red with AppKit's pressed effect. That is no colour name, and no accent changes it.
  bareTitle: { ...BUTTON_TITLE, color: "secondaryLabel" },
  bareTitlePressed: { color: "label" },
  destructiveTitlePressed: { color: { light: "#d72023", dark: "#ff7073" } },
  destructiveTitle: { ...BUTTON_TITLE, color: "destructive" },
  filledTitle: { ...BUTTON_TITLE, color: "#ffffff" },
  inactiveTitle: { color: "label" },
  // In a selected row whose list has the focus, every title AppKit draws is white, the red
  // and the grey one too, at rest and held (hue-5c's probe, `backgroundStyle = .emphasized`).
  // A filled button's is white already.
  selectedTitle: { color: "selectedLabel" },
  // AppKit's disabled push button (look-2's offscreen probe of a disabled NSButton, both
  // appearances): a face of black or white at 10/255, 245 on white and 39 on the 30
  // window (desk-1 and desk-2 read 245 and 38 on screen), and the title in
  // disabledControlTextColor over it, 184 and 92 (desk: 182 and 92). One grey at
  // 21/255 composites to both faces over the window colour, so Button reads no
  // appearance; the title is the unset label ink at the shared disabled opacity, which
  // is that ink.
  disabled: {
    ...BUTTON_BODY,
    backgroundColor: AppKitColor.DISABLED_FACE,
    cursor: "default",
  },
  disabledBare: { ...BUTTON_BODY, cursor: "default" },
  disabledTitle: { ...BUTTON_TITLE, opacity: AppKitOpacity.DISABLED },
});

/**
 * One Pressable and one Text; native overlays keep interaction live while JS is
 * busy, and the focus ring is native too and takes no layout.
 */
export function Button(props: ButtonProps): ReactNode {
  if (typeof props.title !== "string")
    throw new TypeError("Button title must be a string");
  if (props.disabled !== undefined && typeof props.disabled !== "boolean")
    throw new TypeError("Button disabled must be boolean");
  if (props.destructive !== undefined && typeof props.destructive !== "boolean")
    throw new TypeError("Button destructive must be boolean");
  if (props.isDefault !== undefined && typeof props.isDefault !== "boolean")
    throw new TypeError("Button isDefault must be boolean");
  const { destructive, isDefault } = props;
  const variant = props.variant ?? (isDefault ? "accent" : "standard");
  if (
    variant !== "standard" &&
    variant !== "accent" &&
    variant !== "borderless"
  )
    throw new TypeError(
      `Button variant must be "standard", "accent" or "borderless": ${String(variant)}`,
    );
  const disabled = props.disabled === true;
  const color = props.color ?? null;
  // Checked even when disabled, so a bad colour fails whatever the state.
  if (color !== null) parseColor(color, "Button", "color");
  const bare = color === null && variant === "borderless";
  const button: PressableProps & Pick<HostProps, "defaultAction"> = {
    accessibilityRole: "button",
    accessibilityLabel: props.accessibilityLabel ?? props.title,
    accessibilityState: { disabled },
    focusable: !disabled && "keyboard",
    focusRing: true,
  };
  // Also while disabled: without a `press` beside it native lets Return press nothing.
  if (isDefault) button.defaultAction = true;
  const title: Pick<
    TextProps,
    "style" | "inactiveStyle" | "pressedStyle" | "selectedStyle"
  > = {};
  if (disabled) {
    button.style = bare ? buttonStyles.disabledBare : buttonStyles.disabled;
    title.style = buttonStyles.disabledTitle;
    title.selectedStyle = buttonStyles.selectedTitle;
  } else {
    if (props.onPress !== undefined) button.onPress = props.onPress;
    if (color !== null) {
      button.style = [buttonStyles.bare, { backgroundColor: color }];
      button.hoverStyle = {
        backgroundColor: shade(color, 0.9, 1, "Button", "color"),
      };
      button.pressedStyle = {
        backgroundColor: shade(color, 0.8, 1, "Button", "color"),
      };
      title.style = buttonStyles.filledTitle;
    } else if (variant === "accent") {
      button.style = destructive
        ? buttonStyles.destructive
        : buttonStyles.accent;
      button.pressedStyle = destructive
        ? buttonStyles.destructivePressed
        : buttonStyles.accentPressed;
      button.inactiveStyle = buttonStyles.grey;
      title.style = buttonStyles.filledTitle;
      title.inactiveStyle = buttonStyles.inactiveTitle;
    } else {
      button.style = bare ? buttonStyles.bare : buttonStyles.standard;
      title.style = destructive
        ? buttonStyles.destructiveTitle
        : bare
          ? buttonStyles.bareTitle
          : buttonStyles.title;
      title.selectedStyle = buttonStyles.selectedTitle;
      // Native presses the title with the button it is directly in.
      if (bare)
        title.pressedStyle = destructive
          ? buttonStyles.destructiveTitlePressed
          : buttonStyles.bareTitlePressed;
      else button.pressedStyle = buttonStyles.standardPressed;
    }
  }
  if (props.ref !== undefined) button.ref = props.ref;
  if (props["aria-label"] !== undefined)
    button["aria-label"] = props["aria-label"];
  if (props.accessibilityHint !== undefined)
    button.accessibilityHint = props.accessibilityHint;
  if (props.tooltip !== undefined) button.tooltip = props.tooltip;
  // Host elements directly: `button` already has what Pressable would add to it.
  return createElement(
    "View",
    button,
    createElement("Text", title, props.title),
  );
}
