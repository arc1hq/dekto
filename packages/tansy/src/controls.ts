import { createElement, type ReactNode, useReducer } from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { useColorScheme } from "./appearance.js";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import type { FocusProps } from "./focus-props.js";
import {
  Pressable,
  type PressableProps,
  Text,
  View,
  type ViewProps,
} from "./renderer.js";
import {
  parseColor,
  type StyleInput,
  StyleSheet,
  type ViewStyle,
} from "./style.js";

/** Props shared by Checkbox and Switch. */
interface ToggleProps
  extends Pick<
    AccessibilityProps,
    "accessibilityLabel" | "aria-label" | "accessibilityHint"
  > {
  /**
   * Removes press and Tab focus and declares the disabled state; the control is
   * drawn faded, so unset label text takes AppKit's disabled control ink.
   */
  disabled?: boolean;
  /** Style of the pressable row that holds the control and its children. */
  style?: StyleInput<ViewStyle>;
  /**
   * Label content after the control. It is part of the press target, and an
   * unlabelled control is named by its text.
   */
  children?: ReactNode;
}

export interface CheckboxProps extends ToggleProps {
  /** The checked state; `"mixed"` is indeterminate. The app owns it. */
  value: boolean | "mixed";
  /** Called on press with the requested state: `true` from `false` or `"mixed"`. */
  onValueChange?: (value: boolean) => void;
  /**
   * Fill and border of a checked or mixed box, and the focus ring. An off box is white
   * with a #8c9096 border in Light, and white at 25/255 with no border in Dark.
   */
  color?: string;
}

export interface SwitchProps extends ToggleProps {
  /** Whether the switch is on. The app owns it. */
  value: boolean;
  /** Called on press with the requested state, the negation of `value`. */
  onValueChange?: (value: boolean) => void;
  /**
   * Track fill for each state; the `true` fill also colours the focus ring. Off
   * defaults to #c9ccd1 in Light and white at 25/255 in Dark, on to #007AFF in both.
   */
  trackColor?: { false?: string; true?: string };
  /** Fill of the thumb; defaults to white in Light and white at 221/255 in Dark. */
  thumbColor?: string;
}

const TRACK_OFF = "#c9ccd1";
const THUMB = "#ffffff";
// Dark is AppKit drawn offscreen under darkAqua (DARK-3). An off NSButton checkbox or
// radio and an off NSSwitch track are one flat face of white at 25/255 with no stroke,
// and the NSSwitch thumb is white at 221/255 in both states. AppKit fills a checked box
// with its own shade of the accent; Tansy keeps the nominal accent in both appearances,
// so the fill and the focus ring stay one colour, as SegmentedControl does (DARK-2).
const THUMB_DARK = "#ffffffdd";

const styles = StyleSheet.create({
  // The ring is a border that is always present, so focus changes only its colour
  // and never moves the content.
  control: {
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
    borderWidth: 2,
    borderColor: "transparent",
    borderRadius: 6,
    cursor: "pointer",
  },
  disabled: { opacity: AppKitOpacity.DISABLED, cursor: "default" },
  box: {
    width: 16,
    height: 16,
    borderWidth: 1,
    borderColor: "#8c9096",
    borderRadius: 3,
    backgroundColor: "#ffffff",
    alignItems: "center",
    justifyContent: "center",
  },
  darkBox: {
    borderColor: "transparent",
    backgroundColor: AppKitColor.TOGGLE_OFF_DARK,
  },
  check: { color: "#ffffff", fontSize: 12, fontWeight: "bold", lineHeight: 14 },
  dash: { width: 8, height: 2, backgroundColor: "#ffffff" },
  track: {
    width: 40,
    height: 24,
    borderRadius: 12,
    padding: 2,
    transitionDuration: 150,
    transitionEasing: "ease_out",
  },
  thumb: {
    width: 20,
    height: 20,
    borderRadius: 10,
    marginLeft: 0,
    transitionDuration: 150,
    transitionEasing: "ease_out",
  },
  thumbOn: { marginLeft: 16 },
});

/** The pressable row of a toggle: its semantics, press, focus and ring. */
export function toggle(
  props: ToggleProps,
  role: "checkbox" | "switch" | "radio",
  checked: boolean | "mixed",
  ring: string,
  press: () => void,
  control: ReactNode,
): ReactNode {
  const disabled = props.disabled === true;
  const row: PressableProps = {
    style: [styles.control, props.style, disabled && styles.disabled],
    focusable: !disabled,
    accessibilityRole: role,
    accessibilityState: { checked, disabled },
  };
  if (!disabled) {
    row.onPress = press;
    row.focusStyle = { borderColor: ring };
  }
  if (props.accessibilityLabel !== undefined)
    row.accessibilityLabel = props.accessibilityLabel;
  if (props["aria-label"] !== undefined)
    row["aria-label"] = props["aria-label"];
  if (props.accessibilityHint !== undefined)
    row.accessibilityHint = props.accessibilityHint;
  return createElement(Pressable, row, control, props.children);
}

/**
 * A tri-state checkbox built from Pressable and Views; the state lives in JS. Space
 * and Enter press it while it has focus, as they press any focused Pressable.
 */
export function Checkbox(props: CheckboxProps): ReactNode {
  const dark = useColorScheme() === "dark";
  const { value } = props;
  if (value !== true && value !== false && value !== "mixed")
    throw new TypeError(
      `Checkbox value must be true, false or "mixed": ${String(value)}`,
    );
  const color = props.color ?? AppKitColor.ACCENT;
  const filled = value !== false;
  // The mark is decoration: the checked state is declared on the row.
  const mark =
    value === true
      ? createElement(
          Text,
          { style: styles.check, accessibilityElementsHidden: true },
          "✓",
        )
      : value === "mixed"
        ? createElement(View, { style: styles.dash })
        : null;
  const box = createElement(
    View,
    {
      style: [
        styles.box,
        dark && styles.darkBox,
        filled && { backgroundColor: color, borderColor: color },
      ],
    },
    mark,
  );
  const callback = props.onValueChange;
  return toggle(
    props,
    "checkbox",
    value,
    color,
    () => callback?.(value !== true),
    box,
  );
}

/**
 * An on/off switch built from Pressable and Views; the state lives in JS. Toggling
 * natively animates the track fill and thumb margin; reduce motion snaps both.
 */
export function Switch(props: SwitchProps): ReactNode {
  const dark = useColorScheme() === "dark";
  const { value } = props;
  if (typeof value !== "boolean")
    throw new TypeError(`Switch value must be a boolean: ${String(value)}`);
  const on = props.trackColor?.true ?? AppKitColor.ACCENT;
  const off =
    props.trackColor?.false ?? (dark ? AppKitColor.TOGGLE_OFF_DARK : TRACK_OFF);
  const thumb = createElement(View, {
    style: [
      styles.thumb,
      value && styles.thumbOn,
      { backgroundColor: props.thumbColor ?? (dark ? THUMB_DARK : THUMB) },
    ],
  });
  const track = createElement(
    View,
    { style: [styles.track, { backgroundColor: value ? on : off }] },
    thumb,
  );
  const callback = props.onValueChange;
  return toggle(props, "switch", value, on, () => callback?.(!value), track);
}

/** Declaration of an indeterminate native progress arc, with no default label. */
export interface ActivityIndicatorProps extends AccessibilityProps {
  /** Whether the arc is visible and rotating; defaults to true. */
  animating?: boolean;
  /** Diameter in points: small is 20 (default), large is 36. */
  size?: "small" | "large" | number;
  /** Arc colour; defaults natively to #999999 and is never inherited. */
  color?: string;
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
interface SliderOptions extends FocusProps<ViewStyle>, AccessibilityProps {
  /** Lower bound, default 0. */
  minimumValue?: number;
  /** Upper bound, default 1. */
  maximumValue?: number;
  /** Step anchored at minimumValue; default 0 means continuous. */
  step?: number;
  disabled?: boolean;
  minimumTrackTintColor?: string;
  maximumTrackTintColor?: string;
  thumbTintColor?: string;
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

/**
 * Native slider: dragging and painting continue while JS is busy.
 * Every delivered onSlidingStart is paired with one onSlidingComplete, including
 * when hidden mid-slide, unless unmounted. Completion uses the last native value
 * observed by JS, using the current completion callback or the callback present
 * at slide start if it was removed. The default height is 20 points; user style wins.
 * Keyboard focus (Tab, not a click) draws a native ring in minimumTrackTintColor
 * around the thumb, like the Checkbox and Switch rings; a focusStyle replaces it.
 */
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
    style: [{ height: 20 }, style],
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
            fill_color: parseColor(
              minimumTrackTintColor,
              "Slider",
              "minimumTrackTintColor",
            ),
          }),
      ...(maximumTrackTintColor === undefined
        ? {}
        : {
            track_color: parseColor(
              maximumTrackTintColor,
              "Slider",
              "maximumTrackTintColor",
            ),
          }),
      ...(thumbTintColor === undefined
        ? {}
        : {
            thumb_color: parseColor(thumbTintColor, "Slider", "thumbTintColor"),
          }),
    },
  });
}

/** Options of the native arrows-only Stepper. */
interface StepperOptions extends FocusProps<ViewStyle>, AccessibilityProps {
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
  /** Fill colour; defaults to #007AFF in both appearances. */
  color?: string;
  /**
   * Track colour; defaults to #d9dce1 in Light and white at 20/255 in Dark. When set it
   * wins over a `style` background.
   */
  trackColor?: string;
  /**
   * Track style, after the defaults of width 160, height 4 and borderRadius 2. Its
   * background replaces the default track colour but not an explicit `trackColor`.
   * Padding and borders shrink the area the fill spans; the fill keeps radius 2.
   */
  style?: StyleInput<ViewStyle>;
  /** Removes the bar from layout, paint and the semantic tree. */
  hidden?: boolean;
}

// Dark is NSProgressIndicator's bar drawn offscreen under darkAqua (DARK-3): a track of
// white at 20/255 and a fill of the nominal accent, as in Light.
const PROGRESS_TRACK = "#d9dce1";

const progressStyles = StyleSheet.create({
  track: { width: 160, height: 4, borderRadius: 2 },
  fill: { height: "100%", flexShrink: 0, borderRadius: 2 },
});

/**
 * Two Views: a track that declares one read-only `progressbar` semantic with the
 * numeric value `{now: value, min: 0, max: 1}`, and an accessibility-hidden fill
 * whose width is that fraction of the track's content box. Changes snap: width has
 * no native transition. The bar has no default name; give it a label.
 */
export function ProgressBar(props: ProgressBarProps): ReactNode {
  const dark = useColorScheme() === "dark";
  const { value, color, trackColor } = props;
  if (typeof value !== "number" || !Number.isFinite(value))
    throw new TypeError(
      `ProgressBar value must be a finite number: ${String(value)}`,
    );
  // Math.max(-0, 0) is +0, so a clamped -0 is already canonical.
  const fraction = Math.min(Math.max(value, 0), 1);
  const fill = createElement(View, {
    accessibilityElementsHidden: true,
    style: [
      progressStyles.fill,
      {
        width: `${fraction * 100}%`,
        backgroundColor: color ?? AppKitColor.ACCENT,
      },
    ],
  });
  // Named props only: an untyped caller's press, focus or children never reach it.
  const track: ViewProps = {
    accessibilityRole: "progressbar",
    accessibilityValue: { now: fraction, min: 0, max: 1 },
    style: [
      progressStyles.track,
      {
        backgroundColor: dark ? AppKitColor.CONTROL_FILL_DARK : PROGRESS_TRACK,
      },
      props.style,
      trackColor === undefined ? false : { backgroundColor: trackColor },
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
  return createElement(View, track, fill);
}

/** A labelled desktop button with native hover, press and keyboard focus styling. */
export interface ButtonProps
  extends Pick<
    AccessibilityProps,
    "accessibilityLabel" | "aria-label" | "accessibilityHint" | "tooltip"
  > {
  /** Visible text and the default accessible name. */
  title: string;
  /** Called by native pointer, keyboard or assistive activation. */
  onPress?: () => void;
  /** Removes activation and focus, declares disabled and dims the button. */
  disabled?: boolean;
  /** Background accent; defaults to #007AFF. Text stays white. */
  color?: string;
}

const buttonStyles = StyleSheet.create({
  body: {
    borderRadius: 6,
    borderWidth: 2,
    borderColor: "transparent",
    paddingVertical: 4,
    paddingHorizontal: 12,
    alignItems: "center",
    justifyContent: "center",
    cursor: "pointer",
  },
  title: { color: "#ffffff", fontSize: 13 },
  // Not AppKitOpacity.DISABLED: the title is white on the accent, not the label ink,
  // so that opacity would leave it at about 1.4:1. AppKit's disabled push button is a
  // grey title on a light face, a look Button does not draw yet.
  disabled: { opacity: 0.5, cursor: "default" },
});

/** Darken RGB while preserving alpha, including for custom translucent accents. */
function buttonShade(color: string, fraction: number): string {
  const [red, green, blue, alpha] = parseColor(color, "Button", "color");
  return `#${[red * fraction, green * fraction, blue * fraction, alpha]
    .map((channel) => Math.round(channel).toString(16).padStart(2, "0"))
    .join("")}`;
}

/**
 * One Pressable and one Text; native overlays keep interaction live while JS is
 * busy. A reserved transparent border makes the focus ring layout-neutral.
 */
export function Button(props: ButtonProps): ReactNode {
  if (typeof props.title !== "string")
    throw new TypeError("Button title must be a string");
  if (props.disabled !== undefined && typeof props.disabled !== "boolean")
    throw new TypeError("Button disabled must be boolean");
  const disabled = props.disabled === true;
  const color = props.color ?? AppKitColor.ACCENT;
  const button: PressableProps = {
    accessibilityRole: "button",
    accessibilityLabel: props.accessibilityLabel ?? props.title,
    accessibilityState: { disabled },
    focusable: !disabled,
    style: [
      buttonStyles.body,
      { backgroundColor: color },
      disabled && buttonStyles.disabled,
    ],
  };
  if (!disabled) {
    if (props.onPress !== undefined) button.onPress = props.onPress;
    button.hoverStyle = { backgroundColor: buttonShade(color, 0.9) };
    button.pressedStyle = { backgroundColor: buttonShade(color, 0.8) };
    button.focusStyle = { borderColor: AppKitColor.FOCUS_RING };
  }
  if (props["aria-label"] !== undefined)
    button["aria-label"] = props["aria-label"];
  if (props.accessibilityHint !== undefined)
    button.accessibilityHint = props.accessibilityHint;
  if (props.tooltip !== undefined) button.tooltip = props.tooltip;
  return createElement(
    Pressable,
    button,
    createElement(Text, { style: buttonStyles.title }, props.title),
  );
}
