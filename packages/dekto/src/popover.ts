import { createElement, type ReactNode } from "react";
import type { AccessibilityProps } from "./accessibility.js";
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
   * border in Light, and #373737, NSPopover's panel over the Dark window colour on
   * macOS 27.2, with a #575757 rim in Dark, and NSPopover's drop shadow in both. A `backgroundColor` or
   * `borderColor` here is used in both. Each shadow key replaces only its own part of
   * the default shadow; `shadowOpacity: 0` removes it.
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
// panel is a vibrant material whose Dark value depends on what is behind it. On macOS
// 27.2 a real NSPopover in Dark over the 30 window reads 55 (POPUP-DARK, 2x), with an
// NSTextField's fill a darker 27 on it, as a field's opaque 30 is on Dekto's. The rim of
// 87 is desk-1's (macOS 26.5), as Menu's. Text with no colour follows the system label
// colour (v51), near-white in Dark, so the panel keeps its text readable. The Light
// border is the Light separator, as Menu's and Picker's.
const styles = StyleSheet.create({
  box: {
    borderWidth: 1,
    borderRadius: 8,
    padding: 12,
    borderColor: {
      light: AppKitColor.SEPARATOR_LIGHT,
      dark: AppKitColor.POPUP_RIM_DARK,
    },
    backgroundColor: { light: "#ffffff", dark: AppKitColor.POPUP_PANEL_DARK },
  },
});

function AnchoredPopover(
  props: PopoverOptions & { anchor: AnchorToken | MenuPoint },
): ReactNode {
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
    style: [styles.box, props.style],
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
