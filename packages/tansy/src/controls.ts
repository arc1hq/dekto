import { createElement, type ReactNode } from "react";
import type { AccessibilityProps } from "./accessibility.js";
import type { AccessibilityRole } from "./protocol.js";
import { Pressable, type PressableProps, Text, View } from "./renderer.js";
import { type StyleInput, StyleSheet, type ViewStyle } from "./style.js";

/** Props shared by Checkbox and Switch. */
interface ToggleProps
  extends Pick<
    AccessibilityProps,
    "accessibilityLabel" | "aria-label" | "accessibilityHint"
  > {
  /**
   * Removes press and Tab focus and declares the disabled state; the control is
   * drawn at half opacity.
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
  /** Fill and border of a checked or mixed box, and the focus ring. */
  color?: string;
}

export interface SwitchProps extends ToggleProps {
  /** Whether the switch is on. The app owns it. */
  value: boolean;
  /** Called on press with the requested state, the negation of `value`. */
  onValueChange?: (value: boolean) => void;
  /** Track fill for each state; the `true` fill also colours the focus ring. */
  trackColor?: { false?: string; true?: string };
  /** Fill of the thumb. */
  thumbColor?: string;
}

const ACCENT = "#2563eb";
const TRACK_OFF = "#c9ccd1";
const THUMB = "#ffffff";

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
  disabled: { opacity: 0.5, cursor: "default" },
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
  check: { color: "#ffffff", fontSize: 12, fontWeight: "bold", lineHeight: 14 },
  dash: { width: 8, height: 2, backgroundColor: "#ffffff" },
  track: { width: 40, height: 24, borderRadius: 12, padding: 2 },
  // The thumb's left margin is the whole on/off motion, so a later style
  // transition can animate exactly this field.
  thumb: { width: 20, height: 20, borderRadius: 10, marginLeft: 0 },
  thumbOn: { marginLeft: 16 },
});

/** The pressable row of a toggle: its semantics, press, focus and ring. */
function toggle(
  props: ToggleProps,
  role: AccessibilityRole,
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
  const { value } = props;
  if (value !== true && value !== false && value !== "mixed")
    throw new TypeError(
      `Checkbox value must be true, false or "mixed": ${String(value)}`,
    );
  const color = props.color ?? ACCENT;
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
 * changes only the track fill and the thumb's left margin. The thumb jumps: there is
 * no motion until style transitions exist.
 */
export function Switch(props: SwitchProps): ReactNode {
  const { value } = props;
  if (typeof value !== "boolean")
    throw new TypeError(`Switch value must be a boolean: ${String(value)}`);
  const on = props.trackColor?.true ?? ACCENT;
  const off = props.trackColor?.false ?? TRACK_OFF;
  const thumb = createElement(View, {
    style: [
      styles.thumb,
      value && styles.thumbOn,
      { backgroundColor: props.thumbColor ?? THUMB },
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
