import { createElement, type ReactNode } from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { useColorScheme } from "./appearance.js";
import { AppKitColor } from "./appkit-palette.js";
import {
  type MenuPlacement,
  type MenuPoint,
  useAnchorToken,
  usePopoverLayer,
  withAnchor,
} from "./menu.js";
import type { AnchorToken } from "./shadow-tree.js";
import { type StyleInput, StyleSheet, type ViewStyle } from "./style.js";

interface PopoverOptions
  extends Pick<AccessibilityProps, "accessibilityLabel"> {
  /** The popover's content: any components, such as fields and buttons. */
  children?: ReactNode;
  /** Whether the popover is open. Only an open popover mounts its layer. Defaults to false. */
  visible?: boolean;
  /** Side of the anchor the popover opens on, and its alignment. Defaults to `"bottom-start"`. */
  placement?: MenuPlacement;
  /** Gap between the anchor and the popover, from 0 to 2^24 points. Defaults to 0. */
  offset?: number;
  /** Makes the popover at least as wide as its anchor (top and bottom sides only). */
  matchAnchorWidth?: boolean;
  /**
   * Called when the open popover should close: Escape, a press outside it, window
   * deactivation or a lost anchor. The popover stays open until `visible` is false.
   */
  onRequestClose?: () => void;
  /**
   * Style of the popover box, over the default bordered box: white with a #c6c6c8
   * border in Light, and #191919, NSPopover's panel over the Dark window colour, with
   * a #575757 rim in Dark. A `backgroundColor` or `borderColor` here is used in both.
   */
  style?: StyleInput<ViewStyle>;
}

export interface PopoverProps extends PopoverOptions {
  /**
   * What the popover opens from: an element, rendered inside one plain anchor View (an
   * extra flex item of its parent), or a window point.
   */
  anchor: ReactNode | MenuPoint;
}

// Light is `NSColor.windowBackgroundColor`, 255, as Modal's opaque fill. NSPopover's
// panel is a vibrant material whose Dark value depends on what is behind it. desk-1
// measured a real NSPopover on screen in Dark over the 30 window (macOS 26.5, 2x):
// panel 25, a field's NSTextField bezel fill an opaque 30 inside it, and a 1 pt inner
// rim of 87 inside a 1 px outer line of 4 (Dekto draws the inner rim, opaque, as Menu
// does). Text with no colour follows the system label colour (v51), near-white in
// Dark, so the panel keeps its text readable. The Light border is the Light separator,
// as Menu's and Picker's.
const box = {
  borderWidth: 1,
  borderRadius: 8,
  padding: 12,
} as const;

const styles = StyleSheet.create({
  light: {
    ...box,
    borderColor: AppKitColor.SEPARATOR_LIGHT,
    backgroundColor: "#ffffff",
  },
  dark: {
    ...box,
    borderColor: AppKitColor.POPUP_RIM_DARK,
    backgroundColor: AppKitColor.POPUP_PANEL_DARK,
  },
});

function AnchoredPopover(
  props: PopoverOptions & { anchor: AnchorToken | MenuPoint },
): ReactNode {
  const dark = useColorScheme() === "dark";
  return usePopoverLayer({
    component: "Popover",
    anchor: props.anchor,
    placement: props.placement,
    offset: props.offset,
    matchAnchorWidth: props.matchAnchorWidth,
    // Tab moves among the popover's controls and wraps inside it; native gives the
    // layer the Dialog role.
    navigation: "tab",
    initialFocus: undefined,
    style: [dark ? styles.dark : styles.light, props.style],
    // Not focusable itself, so native's modal initial focus lands on the first control.
    focusable: false,
    visible: props.visible,
    accessibilityLabel: props.accessibilityLabel,
    onRequestClose: props.onRequestClose,
    children: props.children,
  });
}

/**
 * Arbitrary content in a native popover layer above the window, anchored to an element
 * or a window point. Opening and closing are one commit each; placement, dismissal
 * requests and Tab navigation scoped to the popover are native. JS owns closing.
 */
export function Popover(props: PopoverProps): ReactNode {
  const token = useAnchorToken();
  const { anchor, ...options } = props;
  return withAnchor(token, anchor, (resolved) =>
    createElement(AnchoredPopover, { ...options, anchor: resolved }),
  );
}
