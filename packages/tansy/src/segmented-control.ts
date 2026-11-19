import { createElement, type ReactNode } from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { AppKitColor } from "./appkit-palette.js";
import { Pressable, type PressableProps, Text, View } from "./renderer.js";
import {
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

/** A segment's visible label and optional per-segment declarations. */
export interface SegmentedControlSegment {
  label: string;
  enabled?: boolean;
  accessibilityLabel?: string;
}

/** A controlled selection request, in the React Native event shape. */
export interface SegmentedControlChangeEvent {
  nativeEvent: { selectedSegmentIndex: number; value: string };
}

/** A controlled row of equally sized choices; undefined or -1 selects nothing. */
export interface SegmentedControlProps
  extends Pick<
    AccessibilityProps,
    "accessibilityLabel" | "aria-label" | "accessibilityHint"
  > {
  values: readonly (string | SegmentedControlSegment)[];
  selectedIndex?: number;
  onChange?: (event: SegmentedControlChangeEvent) => void;
  onValueChange?: (value: string, index: number) => void;
  enabled?: boolean;
  /** Arrow navigation also selects the focused segment; defaults to false. */
  selectionFollowsFocus?: boolean;
  accessibilityRole?: "radiogroup" | "tablist";
  tintColor?: string;
  backgroundColor?: string;
  fontStyle?: StyleInput<TextStyle>;
  activeFontStyle?: StyleInput<TextStyle>;
  style?: StyleInput<ViewStyle>;
}

const styles = StyleSheet.create({
  track: { flexDirection: "row", borderRadius: 6, padding: 2 },
  segment: {
    flexGrow: 1,
    flexBasis: 0,
    alignItems: "center",
    justifyContent: "center",
    paddingHorizontal: 8,
    paddingVertical: 3,
    borderWidth: 2,
    borderColor: "transparent",
    borderRadius: 5,
    cursor: "pointer",
    transitionDuration: 150,
    transitionEasing: "ease_out",
  },
  disabled: { opacity: 0.5, cursor: "default" },
  text: { color: "#222222" },
  activeText: { color: "#ffffff" },
  separator: {
    position: "absolute",
    right: -1,
    top: 3,
    bottom: 3,
    width: 1,
    backgroundColor: AppKitColor.SEPARATOR_LIGHT,
  },
});

/** Declares radio or tab semantics without keeping a second copy of app selection. */
export function SegmentedControl(props: SegmentedControlProps): ReactNode {
  if (!Array.isArray(props.values) || props.values.length === 0)
    throw new TypeError("SegmentedControl values must be a nonempty array");
  const segments: SegmentedControlSegment[] = [];
  for (const value of props.values) {
    if (typeof value === "string") segments.push({ label: value });
    else if (
      value !== null &&
      typeof value === "object" &&
      !Array.isArray(value) &&
      typeof value.label === "string" &&
      (value.enabled === undefined || typeof value.enabled === "boolean") &&
      (value.accessibilityLabel === undefined ||
        typeof value.accessibilityLabel === "string")
    )
      segments.push(value);
    else
      throw new TypeError(
        "SegmentedControl values must be strings or labelled segments",
      );
  }
  const selected = props.selectedIndex ?? -1;
  if (
    props.selectedIndex !== undefined &&
    (typeof props.selectedIndex !== "number" ||
      !Number.isInteger(selected) ||
      selected < -1 ||
      selected >= segments.length)
  )
    throw new TypeError(
      "SegmentedControl selectedIndex must be -1 or a valid segment index",
    );
  const role =
    props.accessibilityRole === undefined
      ? "radiogroup"
      : props.accessibilityRole;
  if (role !== "radiogroup" && role !== "tablist")
    throw new TypeError("SegmentedControl role must be radiogroup or tablist");
  if (props.enabled !== undefined && typeof props.enabled !== "boolean")
    throw new TypeError("SegmentedControl enabled must be a boolean");
  if (
    props.selectionFollowsFocus !== undefined &&
    typeof props.selectionFollowsFocus !== "boolean"
  )
    throw new TypeError(
      "SegmentedControl selectionFollowsFocus must be a boolean",
    );
  const tint = props.tintColor ?? AppKitColor.ACCENT;
  return createElement(
    View,
    {
      focusGroup: {
        orientation: "horizontal",
        wrap: true,
        activation: props.selectionFollowsFocus ? "automatic" : "manual",
      },
      accessibilityRole: role,
      accessibilityLabel: props["aria-label"] ?? props.accessibilityLabel ?? "",
      ...(props.accessibilityHint === undefined
        ? {}
        : { accessibilityHint: props.accessibilityHint }),
      style: [
        styles.track,
        { backgroundColor: props.backgroundColor ?? "#e5e5ea" },
        props.style,
      ],
    },
    segments.map((segment, index) => {
      const active = selected === index;
      const enabled = props.enabled !== false && segment.enabled !== false;
      const row: PressableProps = {
        accessibilityRole: role === "tablist" ? "tab" : "radio",
        accessibilityLabel: segment.accessibilityLabel ?? segment.label,
        accessibilityState:
          role === "tablist"
            ? { selected: active, disabled: !enabled }
            : { checked: active, disabled: !enabled },
        focusable: enabled,
        style: [
          styles.segment,
          { backgroundColor: active ? tint : "transparent" },
          !enabled && styles.disabled,
        ],
      };
      if (enabled) {
        row.focusStyle = { borderColor: tint };
        row.onPress = () => {
          if (active) return;
          props.onChange?.({
            nativeEvent: { selectedSegmentIndex: index, value: segment.label },
          });
          props.onValueChange?.(segment.label, index);
        };
      }
      return createElement(
        Pressable,
        { ...row, key: index },
        createElement(
          Text,
          {
            accessibilityElementsHidden: true,
            style: [
              styles.text,
              props.fontStyle,
              active && styles.activeText,
              active && props.activeFontStyle,
            ],
          },
          segment.label,
        ),
        index < segments.length - 1 &&
          createElement(View, {
            accessibilityElementsHidden: true,
            style: [
              styles.separator,
              { opacity: active || selected === index + 1 ? 0 : 1 },
            ],
          }),
      );
    }),
  );
}
