import { createElement, type ReactNode } from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { useColorScheme } from "./appearance.js";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import { Pressable, type PressableProps, Text, View } from "./renderer.js";
import {
  type StyleInput,
  StyleSheet,
  shade,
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
  /** Selected fill and focus ring; a disabled selected segment draws it at 111/255 of its alpha. */
  tintColor?: string;
  /** Track colour, in both appearances; defaults to black at 20/255 in Light, white at 20/255 in Dark. */
  backgroundColor?: string;
  /** Unselected label style, over #222222 ink in Light and white at 216/255 in Dark. */
  fontStyle?: StyleInput<TextStyle>;
  activeFontStyle?: StyleInput<TextStyle>;
  style?: StyleInput<ViewStyle>;
}

// AppKit's dimmed selected fill needs a key window, which a headless probe cannot draw,
// so a disabled selected segment takes desk-2's on-screen reading of it over the track,
// converted from the capture's display profile to sRGB (the same transform returns
// Tansy's on-screen accent as exactly #007AFF). An app tintColor draws at 111/255 of its
// alpha instead, as a disabled toggle draws an app colour.
const DISABLED_SELECTED = "#91b8f1";
const DISABLED_SELECTED_DARK = "#2b538b";

// NSColor.separatorColor under aqua, the Light mirror of AppKitColor.SEPARATOR_DARK.
const SEPARATOR = "#00000019";

// NSSegmentedControl drawn offscreen under aqua and darkAqua (DARK-2, look-5): a track
// of black or white at 20/255, NSColor.separatorColor (black or white at 25/255) over
// it, and labelColor ink in Dark. AppKit fills the selected segment with its own shade
// of the accent in each appearance; Tansy keeps the nominal accent in both, so the fill
// and the focus ring stay one colour. The selected label is white in both.
//
// Geometry (look-5's probe): the control is 24 pt tall, the selected fill covers the
// whole face, and a separator is 14 pt long, 5 pt from the top and bottom. So the track
// has no padding, and a segment keeps its 2 pt ring border and pads a 17 pt default
// line by 1.5 pt; an app font still sizes it, as no height is fixed.
const styles = StyleSheet.create({
  track: { flexDirection: "row", borderRadius: 6 },
  segment: {
    flexGrow: 1,
    flexBasis: 0,
    alignItems: "center",
    justifyContent: "center",
    paddingHorizontal: 8,
    paddingVertical: 1.5,
    borderWidth: 2,
    borderColor: "transparent",
    borderRadius: 5,
    cursor: "pointer",
    transitionDuration: 150,
    transitionEasing: "ease_out",
  },
  // A Text's min-content width is its unwrapped width, so a segment's automatic minimum
  // is its whole label and a long one pushes the row past a bar narrower than its
  // labels. Tabs' bar sizes each segment from its label instead (an auto basis), as
  // NSTabView sizes its tabs: a bar with room to spare gives each segment its label
  // plus an equal share of the rest, a bar with no width of its own is as wide as its
  // labels (even past a narrower row or centring column), and a narrower one shrinks
  // the segments in proportion to their labels (no minimum), each one-line label cut
  // with a tail ellipsis, as NSSegmentedControl cuts a label longer than its segment
  // (look-6's headless probe). A zero basis would give equal segments, but Taffy sizes a
  // bar with no width from those zero bases in a centring column, cutting every label to
  // nothing, so only the standalone control, which keeps each label's width as its
  // minimum, declares one.
  fittedSegment: { flexBasis: "auto", flexShrink: 1, minWidth: 0 },
  // A disabled segment keeps its separator, as NSSegmentedControl does (look-4's
  // headless probe), and fades only its label: the selected one is white at 128/255
  // over the dimmed fill in both appearances, as desk-2 read AppKit's; an unselected one
  // lands on 172 on the Light track and 99 on the Dark one, as before (AppKit: 175 and
  // 98).
  disabled: { cursor: "default" },
  disabledText: { opacity: AppKitOpacity.DISABLED },
  disabledActiveText: { opacity: 128 / 255 },
  text: { color: "#222222" },
  darkText: { color: AppKitColor.LABEL_DARK },
  activeText: { color: "#ffffff" },
  // AppKit's separator ends fade over one device pixel (the probe's end rows solve to
  // 78 % of the line); a half-point radius rounds each end of the 1 pt line over the
  // same pixel.
  separator: {
    position: "absolute",
    right: -1,
    top: 3,
    bottom: 3,
    width: 1,
    borderRadius: 0.5,
    backgroundColor: SEPARATOR,
  },
  darkSeparator: { backgroundColor: AppKitColor.SEPARATOR_DARK },
});

/** Declares radio or tab semantics without keeping a second copy of app selection. */
export function SegmentedControl(props: SegmentedControlProps): ReactNode {
  return renderSegmentedControl(props, useColorScheme() === "dark", false);
}

/**
 * Tabs' bar, which the package entry does not export: a SegmentedControl whose segments
 * size from their labels and may shrink below them, each label one line cut with a tail
 * ellipsis.
 */
export function TabBar(props: SegmentedControlProps): ReactNode {
  return renderSegmentedControl(props, useColorScheme() === "dark", true);
}

function renderSegmentedControl(
  props: SegmentedControlProps,
  dark: boolean,
  fitted: boolean,
): ReactNode {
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
        {
          backgroundColor:
            props.backgroundColor ??
            (dark
              ? AppKitColor.CONTROL_FILL_DARK
              : AppKitColor.CONTROL_FILL_LIGHT),
        },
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
          {
            backgroundColor: !active
              ? "transparent"
              : enabled
                ? tint
                : props.tintColor === undefined
                  ? dark
                    ? DISABLED_SELECTED_DARK
                    : DISABLED_SELECTED
                  : shade(
                      props.tintColor,
                      1,
                      111 / 255,
                      "SegmentedControl",
                      "tintColor",
                    ),
          },
          fitted && styles.fittedSegment,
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
            ...(fitted ? { numberOfLines: 1 } : {}),
            style: [
              dark ? styles.darkText : styles.text,
              props.fontStyle,
              active && styles.activeText,
              active && props.activeFontStyle,
              !enabled &&
                (active ? styles.disabledActiveText : styles.disabledText),
            ],
          },
          segment.label,
        ),
        index < segments.length - 1 &&
          createElement(View, {
            accessibilityElementsHidden: true,
            style: [
              styles.separator,
              dark && styles.darkSeparator,
              { opacity: active || selected === index + 1 ? 0 : 1 },
            ],
          }),
      );
    }),
  );
}
