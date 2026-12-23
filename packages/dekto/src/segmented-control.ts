import {
  createElement,
  type ReactNode,
  useImperativeHandle,
  useState,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import { type PressableProps, View } from "./components.js";
import { DISABLED_ACCENT, DISABLED_FILL_ALPHA } from "./controls.js";
import type { FocusTargetProps, ViewHandle } from "./focus-props.js";
import {
  type ColorPair,
  type ColorValue,
  plainColor,
  type StyleInput,
  StyleSheet,
  shade,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

/** A segment's visible label and optional per-segment declarations. */
export interface SegmentedControlSegment<Label extends string = string> {
  label: Label;
  enabled?: boolean;
  accessibilityLabel?: string;
}

/** A controlled selection request, in the React Native event shape. */
export interface SegmentedControlChangeEvent {
  nativeEvent: { selectedSegmentIndex: number; value: string };
}

/**
 * A controlled row of choices sized from their labels and no wider than its parent;
 * undefined or -1 selects nothing. `Label` is the type of the labels, inferred from
 * `values`: `values={["Day", "Week"]}` gives `"Day" | "Week"`, so `onValueChange` takes a
 * `useState<"Day" | "Week">` setter.
 */
export interface SegmentedControlProps<Label extends string = string>
  extends Pick<
    AccessibilityProps,
    "accessibilityLabel" | "aria-label" | "accessibilityHint"
  > {
  /**
   * Holds one handle on the whole control. `focus()` goes to the segment that has focus,
   * else to the one Tab enters on: the selected segment, or the first enabled one when that
   * is disabled or there is none. `blur()` and `isFocused()` cover every segment.
   */
  ref?: FocusTargetProps["ref"];
  values: readonly (Label | SegmentedControlSegment<Label>)[];
  selectedIndex?: number;
  onChange?: (event: SegmentedControlChangeEvent) => void;
  onValueChange?: (value: Label, index: number) => void;
  enabled?: boolean;
  /** Arrow navigation also selects the focused segment; defaults to false. */
  selectionFollowsFocus?: boolean;
  accessibilityRole?: "radiogroup" | "tablist";
  /**
   * Selected fill, in place of the accent colour. A selected segment draws it a tenth darker
   * in Light and lighter in Dark while it is held, and at 180/255 of its alpha while it is
   * disabled. In a window that is not key it is grey, as on the Mac, whatever this is.
   */
  tintColor?: string;
  /** Track colour, in both appearances; defaults to black at 20/255 in Light, white at 20/255 in Dark. */
  backgroundColor?: string;
  /**
   * Unselected label style, over #222222 ink in Light and white at 216/255 in Dark and
   * 4 pt horizontal margins.
   */
  fontStyle?: StyleInput<TextStyle>;
  /**
   * Selected label style, over `fontStyle` and white ink. In a window that is not key,
   * where the selected segment is grey, the label has the unselected ones' colour.
   */
  activeFontStyle?: StyleInput<TextStyle>;
  /** Track style, over `maxWidth: "100%"` and `minWidth: 0`. */
  style?: StyleInput<ViewStyle>;
}

// In a window that is not key NSSegmentedControl's selected segment is grey, whatever the
// accent or its own tint (hue-5c's offscreen probe, every segment style alike): black or
// white at 50/255 in all, and 35/255 when disabled. These are what lands there over the
// track's 20/255.
const INACTIVE_SELECTED: ColorPair = { light: "#00000021", dark: "#ffffff21" };
const INACTIVE_DISABLED: ColorPair = { light: "#00000010", dark: "#ffffff10" };

/**
 * The selected segment's fill while it is held: the accent's own held shade, and a tenth of
 * black over an app's tint in Light and of white in Dark, as hue-10's offscreen probe draws a
 * held NSSegmentedControl with a `selectedSegmentBezelColor`. In a window that is not key the
 * grey one covers it.
 */
function heldFill(tint: string | undefined): ColorValue {
  if (tint === undefined) return "accentPressed";
  const mixed = (level: number) =>
    shade(tint, 0.9, 1, "SegmentedControl", "tintColor", level);
  return { light: mixed(0), dark: mixed(255) };
}

// NSSegmentedControl drawn offscreen under aqua and darkAqua (DARK-2, look-5): a track
// of black or white at 20/255, NSColor.separatorColor (black or white at 25/255) over
// it, and labelColor ink in Dark. AppKit fills the selected segment with its own shade
// of the accent in each appearance; Dekto draws the person's accent itself in both. The
// selected label is white in both. Native resolves the pairs and the names (HUE-1).
//
// Geometry (look-5's probe): the control is 24 pt tall, the selected fill covers the
// whole face, and a separator is 14 pt long, 5 pt from the top and bottom. So the track
// has no padding, and a segment pads a 17 pt default line by 3.5 pt; an app font still
// sizes it, as no height is fixed.
//
// Every segment sizes from its label (an auto basis that grows), as NSTabView sizes its
// tabs and NSSegmentedControl's sizeToFit does: a track with room to spare gives each
// segment its label plus an equal share of the rest, and one with no width of its own is
// as wide as its labels. A zero basis would give equal segments, but Taffy 0.15 sizes a
// track with no width from those zero bases in a centring or start-aligned column, a
// 60 pt track for three segments that overflow it (tz-1). A Text's min-content width is
// its unwrapped width, so with no bound a track is as wide as its labels even in a
// narrower parent, past its edge. The track's maximum fits it to such a parent and its
// zero minimum lets a row shrink it for margins and siblings, as Tabs' box does; the
// segments then shrink in proportion to their labels and margins (no minimum), each
// one-line label cut with a tail ellipsis, as NSSegmentedControl cuts a label longer than
// its segment (look-6's headless probe, tz-3). The app's style comes after the bound.
//
// Flex layout never shrinks a box below its padding, and a segment that pads its label by
// 10 pt on each side is at least 20 pt wide (desk-10 saw four of them run 16.5 pt past a
// 63.5 pt track, tz-4). So the 10 pt beside each label is split: 6 pt of segment padding
// and 4 pt of label margin. A segment then shrinks to 12 pt, its padding, so four fit a
// 50 pt track, as NSSegmentedControl keeps its segments inside its bounds. A segment's
// content basis counts the margins, so it sizes as before wherever it does not shrink,
// and a narrow parent's shortfall comes off each segment in proportion to its label plus
// 8 pt: the less of it margin, the closer to the label's own proportion, which leaves a
// short label more room (tz-6: all 8 pt as margin left "Draft" 20.4 pt of room at 560 pt,
// too little for "D…").
const styles = StyleSheet.create({
  track: {
    flexDirection: "row",
    borderRadius: 6,
    maxWidth: "100%",
    minWidth: 0,
    backgroundColor: "fill",
  },
  segment: {
    flexGrow: 1,
    flexShrink: 1,
    flexBasis: "auto",
    minWidth: 0,
    alignItems: "center",
    justifyContent: "center",
    paddingVertical: 3.5,
    paddingHorizontal: 6,
    borderRadius: 5,
    cursor: "pointer",
    // No transition: a label's ink cannot fade, so over a fading fill the new label was
    // white on the light track for the first frames, and the old one dark on the accent
    // (desk-21). Without one, fill and ink change in the same frame.
  },
  // A disabled segment keeps its separator, as NSSegmentedControl does (look-4's
  // headless probe), and fades only its label: the selected one is white at 128/255
  // over the dimmed fill in both appearances, as desk-2 read AppKit's; an unselected one
  // lands on 172 on the Light track and 99 on the Dark one, as before (AppKit: 175 and
  // 98).
  disabled: { cursor: "default" },
  disabledText: { opacity: AppKitOpacity.DISABLED },
  disabledActiveText: { opacity: 128 / 255 },
  label: { marginHorizontal: 4 },
  text: { color: { light: "#222222", dark: AppKitColor.LABEL_DARK } },
  activeText: { color: "#ffffff" },
  // AppKit's separator ends fade over one device pixel (the probe's end rows solve to
  // 78 % of the line); a half-point radius rounds each end of the 1 pt line over the
  // same pixel.
  separator: {
    position: "absolute",
    right: 1,
    top: 5,
    bottom: 5,
    width: 1,
    borderRadius: 0.5,
    // Not "separator", whose measured Light value is one level darker.
    backgroundColor: { light: "#00000019", dark: AppKitColor.SEPARATOR_DARK },
  },
});

/**
 * What an app's ref on one SegmentedControl acts on. The track takes no focus, only its
 * segments do, and the one Tab enters on changes with the selection. So the ref holds one
 * handle for the control's whole life, which finds the segment at each call.
 */
function segmentFocus() {
  const segments: (ViewHandle | null)[] = [];
  const focused = () => segments.find((segment) => segment?.isFocused());
  const handle: ViewHandle = {
    focus: () => (focused() ?? segments[focus.entry])?.focus(),
    // All of them: one that took focus just now may not have reported it yet.
    blur() {
      for (const segment of segments) segment?.blur();
    },
    isFocused: () => focused() !== undefined,
  };
  const focus = { handle, segments, entry: 0 };
  return focus;
}

/** Declares radio or tab semantics without keeping a second copy of app selection. */
export function SegmentedControl<const Label extends string = string>(
  props: SegmentedControlProps<Label>,
): ReactNode;
export function SegmentedControl(props: SegmentedControlProps): ReactNode {
  const [focus] = useState(segmentFocus);
  useImperativeHandle(props.ref, () => focus.handle, [focus]);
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
  const tint =
    plainColor(props.tintColor, "SegmentedControl", "tintColor") ?? "accent";
  const canFocus = (segment: SegmentedControlSegment | undefined) =>
    segment !== undefined &&
    props.enabled !== false &&
    segment.enabled !== false;
  const entry = canFocus(segments[selected])
    ? selected
    : Math.max(0, segments.findIndex(canFocus));
  // The unselected labels' ink, which the selected one has while its fill is grey.
  const { color: ink = styles.text.color }: TextStyle = Object.assign(
    {},
    ...([props.fontStyle] as readonly unknown[]).flat(Infinity),
  );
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
        props.backgroundColor != null && {
          backgroundColor: plainColor(
            props.backgroundColor,
            "SegmentedControl",
            "backgroundColor",
          ),
        },
        props.style,
      ],
    },
    segments.map((segment, index) => {
      const active = selected === index;
      const enabled = canFocus(segment);
      const row: PressableProps = {
        accessibilityRole: role === "tablist" ? "tab" : "radio",
        accessibilityLabel: segment.accessibilityLabel ?? segment.label,
        accessibilityState:
          role === "tablist"
            ? { selected: active, disabled: !enabled }
            : { checked: active, disabled: !enabled },
        focusable: enabled && "keyboard",
        focusRing: true,
        style: [
          styles.segment,
          {
            backgroundColor: !active
              ? "transparent"
              : enabled
                ? tint
                : props.tintColor === undefined
                  ? DISABLED_ACCENT
                  : shade(
                      props.tintColor,
                      1,
                      DISABLED_FILL_ALPHA,
                      "SegmentedControl",
                      "tintColor",
                    ),
          },
          !enabled && styles.disabled,
        ],
      };
      if (active && enabled)
        row.pressedStyle = { backgroundColor: heldFill(props.tintColor) };
      if (active)
        row.inactiveStyle = {
          backgroundColor: enabled ? INACTIVE_SELECTED : INACTIVE_DISABLED,
        };
      if (props.ref)
        row.ref = (handle) => {
          focus.segments[index] = handle;
          // A new function each render, so every commit of the control sets this again.
          focus.entry = entry;
        };
      if (enabled) {
        row.onPress = () => {
          if (active) return;
          props.onChange?.({
            nativeEvent: { selectedSegmentIndex: index, value: segment.label },
          });
          props.onValueChange?.(segment.label, index);
        };
      }
      // Host elements directly: `row` already has what Pressable would add to it.
      return createElement(
        "View",
        { ...row, key: index },
        createElement(
          "Text",
          {
            accessibilityElementsHidden: true,
            numberOfLines: 1,
            style: [
              styles.label,
              styles.text,
              props.fontStyle,
              active && styles.activeText,
              active && props.activeFontStyle,
              !enabled &&
                (active ? styles.disabledActiveText : styles.disabledText),
            ],
            ...(active && {
              inactiveStyle: enabled
                ? { color: ink }
                : { color: ink, opacity: AppKitOpacity.DISABLED },
            }),
          },
          segment.label,
        ),
        index < segments.length - 1 &&
          createElement("View", {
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
