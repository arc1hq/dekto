import {
  createContext,
  createElement,
  type ReactNode,
  useContext,
} from "react";
import { useColorScheme } from "./appearance.js";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import { Image, type ImageProps, Pressable, Text, View } from "./renderer.js";
import type { StyleInput, ViewStyle } from "./style.js";
import { useTitlebar } from "./titlebar.js";

/** A toolbar declaration, placed as the first child of the root column. */
export interface ToolbarProps {
  /** Actions, spaces and optional app-owned title text, in display order. */
  children?: ReactNode;
  /** Applied after the row, inset and minimum-height defaults. */
  style?: StyleInput<ViewStyle>;
  /** Names the toolbar for assistive technology. */
  accessibilityLabel?: string;
  /** Overrides accessibilityLabel when both are present. */
  "aria-label"?: string;
  /** Makes empty space a native window drag region; defaults to true. */
  windowDrag?: boolean;
}

/** A labelled toolbar action; selection remains owned by the app. */
export interface ToolbarItemProps {
  /** Accessible name and visible text when no icon is supplied. */
  label: string;
  /** Overrides the label used by assistive technology. */
  accessibilityLabel?: string;
  /** Decorative image, centred in the item. */
  icon?: ImageProps["source"];
  /** Shows text alongside an icon; defaults to false. */
  showsLabel?: boolean;
  /** Called for native pointer, keyboard and assistive activation. */
  onPress?: () => void;
  /** Removes activation and focus and dims the item. */
  disabled?: boolean;
  /**
   * Declares checked state and paints a selected background. Absent (or null), the
   * item is not a toggle; any other non-boolean throws a TypeError at render.
   */
  selected?: boolean;
}

/** Spacing inside a toolbar. */
export interface ToolbarSpacerProps {
  /** Grows to fill unused space; otherwise reserves eight points. */
  flexible?: boolean;
}

const Unified = /* @__PURE__ */ createContext(false);

/**
 * Horizontal manual focus group with native dragging. Place first in the root
 * column; add title text as a Text child. Items dim natively while the window is not
 * key; title text the app owns dims only with its own `inactiveStyle`.
 */
export function Toolbar({
  windowDrag = true,
  style,
  children,
  ...labels
}: ToolbarProps): ReactNode {
  const titlebar = useTitlebar();
  return createElement(
    Unified.Provider,
    { value: titlebar.height >= 52 },
    createElement(
      View,
      {
        ...labels,
        ...(windowDrag ? { windowDrag: true } : {}),
        accessibilityRole: "toolbar",
        focusGroup: {
          orientation: "horizontal",
          wrap: false,
          activation: "manual",
        },
        style: [
          {
            flexDirection: "row",
            alignItems: "center",
            gap: 8,
            paddingRight: 8,
            minHeight: titlebar.style === "transparent" ? titlebar.height : 40,
            paddingLeft: Math.max(titlebar.leading, 8),
          },
          style,
        ],
      },
      children,
    ),
  );
}

/** Native interaction styles; icon-only defaults are 36×36 unified or 30×24 compact. */
export function ToolbarItem(props: ToolbarItemProps): ReactNode {
  // Native decodes a checked state strictly; refused here, the error names this prop.
  if (props.selected != null && typeof props.selected !== "boolean")
    throw new TypeError("selected must be a boolean");
  const unified = useContext(Unified);
  const dark = useColorScheme() === "dark";
  const background = dark ? "#303033" : "#e5e5ea";
  const disabled = props.disabled === true;
  const showsLabel = !props.icon || props.showsLabel;
  return createElement(
    Pressable,
    {
      accessibilityRole: "button",
      accessibilityLabel: props.accessibilityLabel ?? props.label,
      // Only a toggle item (one that passes `selected`) is checkable; a checked
      // state on a plain item would publish it as a checkbox.
      accessibilityState:
        props.selected === undefined
          ? { disabled }
          : { checked: props.selected, disabled },
      focusable: !disabled,
      ...(!disabled && props.onPress ? { onPress: props.onPress } : {}),
      hoverStyle: disabled ? undefined : { backgroundColor: background },
      pressedStyle: disabled
        ? undefined
        : { backgroundColor: dark ? "#555558" : "#c6c6c8" },
      focusStyle: disabled
        ? undefined
        : { borderColor: AppKitColor.FOCUS_RING },
      style: {
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "center",
        gap: 8,
        minWidth: unified ? 36 : 30,
        height: unified ? 36 : 24,
        // A text item's 8 pt beside its label are the label's margins (below).
        paddingHorizontal: props.icon && showsLabel ? 8 : 0,
        borderRadius: 6,
        borderWidth: 2,
        borderColor: "transparent",
        backgroundColor: props.selected ? background : "transparent",
        opacity: disabled ? AppKitOpacity.DISABLED : 1,
      },
    },
    props.icon &&
      createElement(Image, {
        source: props.icon,
        accessibilityElementsHidden: true,
        style: { width: 16, height: 16 },
        // AppKit keeps about 40% of a bordered item symbol's contrast while the window
        // is not key (TL-5: 0.43 Light, 0.40 Dark); a bitmap can only fade.
        inactiveStyle: { opacity: 0.4 },
      }),
    showsLabel &&
      createElement(
        Text,
        {
          accessibilityElementsHidden: true,
          // One line, cut with a tail ellipsis inside an item a crowded toolbar squeezes
          // to its minimum instead of painted past its sides. A text item's 8 pt beside
          // the label are the label's margins, not item padding, so the item keeps its
          // natural width, and the label's maximum (the content box, which bounds only
          // a laid-out item) keeps the item's whole inner width for it there, where
          // padding would leave 10 of 30 pt. Beside an icon no room is left.
          numberOfLines: 1,
          style: [
            { fontSize: 13, color: dark ? "#f5f5f7" : "#1d1d1f" },
            props.icon
              ? { minWidth: 0 }
              : { marginHorizontal: 8, maxWidth: "100%", textAlign: "center" },
          ],
          // NSToolbar's item text ink while the window is not key (TL-5 measurement).
          inactiveStyle: { color: dark ? "#6e6e6e" : "#b2b2b2" },
        },
        props.label,
      ),
  );
}

/** Non-interactive space that preserves the toolbar's native drag region. */
export function ToolbarSpacer({ flexible }: ToolbarSpacerProps): ReactNode {
  return createElement(View, {
    style: flexible ? { flexGrow: 1 } : { width: 8 },
  });
}
