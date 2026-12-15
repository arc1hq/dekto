import {
  createContext,
  createElement,
  Fragment,
  type ReactNode,
  useContext,
  useMemo,
  useState,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { useColorScheme } from "./appearance.js";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import { type PressableProps, View, type ViewProps } from "./components.js";
import { RootPortalContext } from "./modal.js";
import type { AccessibilityState, PopoverLayer } from "./protocol.js";
import {
  type AnchorToken,
  type HostProps,
  newAnchorToken,
} from "./shadow-tree.js";
import {
  plainColor,
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

export type MenuSide = "top" | "bottom" | "left" | "right";
export type MenuAlign = "start" | "center" | "end";
/** `"<side>-<align>"`, or `"<side>"` for the centre of that side. */
export type MenuPlacement = MenuSide | `${MenuSide}-${MenuAlign}`;
/** A point in window logical points, such as a context-menu request's page point. */
export interface MenuPoint {
  x: number;
  y: number;
}

interface MenuOptions extends Pick<AccessibilityProps, "accessibilityLabel"> {
  children?: ReactNode;
  /** Whether the menu is open. Only an open menu mounts its layer. Defaults to false. */
  visible?: boolean;
  /** Side of the anchor the menu opens on, and its alignment. Defaults to `"bottom-start"`. */
  placement?: MenuPlacement;
  /** Gap between the anchor and the menu, from 0 to 2^24 points. Defaults to 0. */
  offset?: number;
  /** Makes the menu at least as wide as its anchor (top and bottom sides only). */
  matchAnchorWidth?: boolean;
  /**
   * Called when the open menu should close: Escape, a press outside it, window
   * deactivation, a lost anchor, or a press on an enabled item (after its `onPress`).
   */
  onRequestClose?: () => void;
  /**
   * Style of the menu box, over the default bordered box, which follows the window's
   * appearance: white in Light, dark grey in Dark. A `backgroundColor` here is used in
   * both, and then the items' default ink should be overridden to match.
   */
  style?: StyleInput<ViewStyle>;
  /**
   * Fill of the highlighted item, in place of the default: a pale accent in Light,
   * `NSColor.selectedContentBackgroundColor` in Dark, each chosen for the default ink.
   * A menu that paints its own surface and ink sets one its ink reads on; no item
   * style can, because the highlight follows native focus. Hex or `rgb()`.
   */
  highlightColor?: string;
}

export interface MenuProps extends MenuOptions {
  /**
   * What the menu opens from: an element, rendered inside one plain anchor View (an
   * extra flex item of its parent), or a window point, as for a context menu.
   */
  anchor: ReactNode | MenuPoint;
}

/** Internal: a menu anchored to a token one of the caller's own host elements carries. */
export interface AnchoredMenuProps extends MenuOptions {
  anchor: AnchorToken | MenuPoint;
  /** Which item native focuses on open; absent means the wire default, `"first"`. */
  initialFocus?: NonNullable<PopoverLayer["initial_focus"]>;
}

export interface MenuItemProps
  extends Pick<AccessibilityProps, "accessibilityLabel"> {
  /**
   * The item's text: black on the white Light panel, the Dark label colour on the
   * Dark panel. `titleStyle` colours win.
   */
  title?: string;
  /**
   * A custom row that replaces `title`. Colour does not inherit from a View; Text in
   * it with no colour follows the system label colour (protocol v51), which reads on
   * the default panel in both appearances.
   */
  children?: ReactNode;
  /** Called on press, before the menu's `onRequestClose`. */
  onPress?: () => void;
  /** Removes press and focus, so keyboard navigation skips the item; drawn faded. */
  disabled?: boolean;
  /** Makes the item a `menuitemcheckbox` (or a checked `menuitemradio`) with this state. */
  checked?: boolean;
  /** `"menuitemradio"` for one choice of a group; `checked` is then its state. */
  role?: "menuitemradio";
  /** Style of the item row, over the default. */
  style?: StyleInput<ViewStyle>;
  /** Style of the `title` text. */
  titleStyle?: StyleInput<TextStyle>;
}

export interface MenuSeparatorProps {
  style?: StyleInput<ViewStyle>;
}

const SIDES: readonly string[] = ["top", "bottom", "left", "right"];
const ALIGNS: readonly string[] = ["start", "center", "end"];
const isSide = (value: string | undefined): value is MenuSide =>
  value !== undefined && SIDES.includes(value);
const isAlign = (value: string): value is MenuAlign => ALIGNS.includes(value);
// The wire bound on popover points and offsets.
const MAX_POINTS = 2 ** 24;

/** The public component a popover layer belongs to, named in its errors. */
type PopoverComponent = "Menu" | "Popover";

/** Wire side and align of a placement; anything else would fail the whole batch. */
export function parsePlacement(
  placement: MenuPlacement,
  component: PopoverComponent = "Menu",
): Pick<Required<PopoverLayer>, "side" | "align"> {
  const parts = typeof placement === "string" ? placement.split("-") : [];
  const [side, align = "center", ...rest] = parts;
  if (!isSide(side) || !isAlign(align) || rest.length)
    throw new TypeError(
      `${component} placement must be "<side>" or "<side>-<align>" (top|bottom|left|right, start|center|end): ${JSON.stringify(placement)}`,
    );
  return { side, align };
}

function bounded(
  component: PopoverComponent,
  name: string,
  value: number,
  minimum: number,
): number {
  if (!(typeof value === "number" && value >= minimum && value <= MAX_POINTS))
    throw new TypeError(
      `${component} ${name} must be a number from ${minimum} to 2^24: ${String(value)}`,
    );
  return value;
}

function isPoint(anchor: unknown): anchor is MenuPoint {
  // A React element, portal, array or promise never has an `x` key.
  return typeof anchor === "object" && anchor !== null && "x" in anchor;
}

/** Internal: a token that lives as long as the calling component. */
export function useAnchorToken(): AnchorToken {
  return useState(newAnchorToken)[0];
}

/**
 * Internal: `props` for a View or Pressable that is itself the anchor `token` names,
 * so a component can anchor a menu to its own box without a wrapper View.
 */
export function anchorProps<Props extends ViewProps | PressableProps>(
  props: Props,
  token: AnchorToken,
): Props {
  return { ...props, anchor: token };
}

/**
 * Internal: `anchor` rendered inside one plain anchor View that carries `token` (or
 * nothing for a point), followed by `layer` given what it anchors to. The layer keeps
 * its place in the tree when the anchor kind changes, so it is patched, not remounted.
 */
export function withAnchor(
  token: AnchorToken,
  anchor: ReactNode | MenuPoint,
  layer: (resolved: AnchorToken | MenuPoint) => ReactNode,
): ReactNode {
  const point = isPoint(anchor);
  return createElement(
    Fragment,
    null,
    point ? null : createElement("View", { anchor: token }, anchor),
    layer(point ? anchor : token),
  );
}

/**
 * Internal: one popover layer as `usePopoverLayer` mounts it. Every field is required
 * (possibly `undefined`) so a wrapper cannot forget to forward one.
 */
export interface PopoverLayerSpec {
  component: PopoverComponent;
  anchor: AnchorToken | MenuPoint;
  visible: boolean | undefined;
  placement: MenuPlacement | undefined;
  offset: number | undefined;
  matchAnchorWidth: boolean | undefined;
  navigation: NonNullable<PopoverLayer["navigation"]>;
  initialFocus: NonNullable<PopoverLayer["initial_focus"]> | undefined;
  /** Style of the layer box, its default included. */
  style: StyleInput<ViewStyle>;
  focusable: boolean;
  accessibilityLabel: string | undefined;
  onRequestClose: (() => void) | undefined;
  children: ReactNode;
}

/**
 * Internal: the popover layer `spec` declares, portalled to the window root while
 * visible. A hook (it reads the root portal context); it validates every field on
 * each render, open or not, so a bad prop fails before any batch.
 */
export function usePopoverLayer(spec: PopoverLayerSpec): ReactNode {
  const portal = useContext(RootPortalContext);
  const { component, anchor, onRequestClose, initialFocus } = spec;
  if (!portal)
    throw new Error(
      `${component} must be rendered inside a Dekto createRoot tree`,
    );
  const host: HostProps = {
    layer: {
      popover: {
        anchor: isPoint(anchor)
          ? {
              point: [
                bounded(component, "anchor x", anchor.x, -MAX_POINTS),
                bounded(component, "anchor y", anchor.y, -MAX_POINTS),
              ],
            }
          : anchor,
        ...parsePlacement(spec.placement ?? "bottom-start", component),
        offset: bounded(component, "offset", spec.offset ?? 0, 0),
        match_width: spec.matchAnchorWidth === true,
        navigation: spec.navigation,
        // Omitted when unset, so a plain Menu's layer keeps its pre-v25 shape.
        ...(initialFocus === undefined ? {} : { initial_focus: initialFocus }),
      },
    },
    style: spec.style,
  };
  if (spec.focusable) host.focusable = true;
  if (!spec.visible) return null;
  if (spec.accessibilityLabel !== undefined)
    host.accessibilityLabel = spec.accessibilityLabel;
  if (onRequestClose) host.onRequestClose = onRequestClose;
  // Each component has its own host type, so errors inside the layer name it.
  return portal(
    createElement(
      component === "Menu" ? "Popover" : "PopoverLayer",
      host,
      spec.children,
    ),
  );
}

/**
 * Present inside a menu; `close` is the menu's `onRequestClose`, `dark` whether it
 * draws its Dark look and `highlight` the focused item's fill, one object for every
 * item. The menu reads the appearance once for all of its items.
 */
const MenuContext = createContext<{
  close: (() => void) | undefined;
  dark: boolean;
  highlight: ViewStyle;
} | null>(null);

// Dark values (docs/gpui/components/menu.md, "Appearance"): desk-1 measured a real
// NSPopUpButton menu on screen in Dark over the 30 window (macOS 26.5, 2x): panel 25,
// separators 57, a 1 pt inner rim of 87 inside a 1 px outer line of 4 (Dekto draws the
// inner rim only). The highlight is desk-2's hovered item, read through the capture's
// display profile into sRGB: (20,85,185). Separator and rim are opaque, so they read the
// same on the darker panel. Text and marks are NSColor.labelColor (white at
// 216/255). The ink is explicit, not the native unset label ink, so a flip repaints the
// panel and its text in the same batch.
const styles = StyleSheet.create({
  menu: {
    backgroundColor: "#ffffff",
    borderWidth: 1,
    borderColor: AppKitColor.SEPARATOR_LIGHT,
    borderRadius: 6,
    padding: 4,
    minWidth: 160,
  },
  darkMenu: {
    backgroundColor: AppKitColor.POPUP_PANEL_DARK,
    borderColor: AppKitColor.POPUP_RIM_DARK,
  },
  item: {
    flexDirection: "row",
    alignItems: "center",
    paddingVertical: 3,
    paddingRight: 12,
    borderRadius: 4,
  },
  // Text colour does not inherit from a View and cannot change with native focus, so
  // each highlight is a fill the resting ink reads on: dark text on a pale accent in
  // Light, the label ink on the selection accent in Dark.
  highlight: { backgroundColor: "#d5e3fb" },
  darkHighlight: { backgroundColor: "#1455b9" },
  // The Light panel keeps the black that was the Text default before v51.
  ink: { color: "#000000" },
  darkInk: { color: AppKitColor.LABEL_DARK },
  disabled: { opacity: AppKitOpacity.DISABLED },
  mark: { width: 20, alignItems: "center" },
  separator: {
    height: 1,
    marginVertical: 4,
    backgroundColor: AppKitColor.SEPARATOR_LIGHT,
  },
  darkSeparator: { backgroundColor: "#393939" },
});

/**
 * Internal: a menu whose anchor is a token or a point. `Menu` renders this, and so can
 * another package component whose own host element carries the token.
 */
export function AnchoredMenu(props: AnchoredMenuProps): ReactNode {
  const { onRequestClose, highlightColor } = props;
  const dark = useColorScheme() === "dark";
  // Registered once per colour, so a long list normalises the overlay once, not per row.
  const highlight = useMemo(
    () =>
      highlightColor === undefined
        ? dark
          ? styles.darkHighlight
          : styles.highlight
        : StyleSheet.create({
            app: {
              backgroundColor: plainColor(
                highlightColor,
                "Menu",
                "highlightColor",
              ),
            },
          }).app,
    [dark, highlightColor],
  );
  return usePopoverLayer({
    component: "Menu",
    anchor: props.anchor,
    placement: props.placement,
    offset: props.offset,
    matchAnchorWidth: props.matchAnchorWidth,
    navigation: "menu",
    initialFocus: props.initialFocus,
    style: [styles.menu, dark && styles.darkMenu, props.style],
    // Native focuses the menu itself on a pointer open, so no item is highlighted.
    focusable: true,
    visible: props.visible,
    accessibilityLabel: props.accessibilityLabel,
    onRequestClose,
    children: createElement(
      MenuContext.Provider,
      { value: { close: onRequestClose, dark, highlight } },
      props.children,
    ),
  });
}

/**
 * A dropdown or context menu in a native popover layer above the window. Opening and
 * closing are one commit each; placement, dismissal and keyboard navigation are native.
 */
export function Menu(props: MenuProps): ReactNode {
  const token = useAnchorToken();
  const { anchor, ...options } = props;
  return withAnchor(token, anchor, (resolved) =>
    createElement(AnchoredMenu, { ...options, anchor: resolved }),
  );
}

// The mark column is decoration: the checked state is declared on the row.
const markProps = {
  style: styles.mark,
  accessibilityElementsHidden: true,
} satisfies ViewProps;
/** The mark column of every item that shows no mark. */
const unchecked = /* @__PURE__ */ createElement("View", markProps);

/** One choice of a menu: a focusable row highlighted by native focus. */
function MenuItem(props: MenuItemProps): ReactNode {
  const menu = useContext(MenuContext);
  if (!menu) throw new TypeError("Menu.Item must be rendered inside a Menu");
  const { checked, onPress } = props;
  const ink = menu.dark ? styles.darkInk : styles.ink;
  const disabled = props.disabled === true;
  const radio = props.role === "menuitemradio";
  const state: AccessibilityState = { disabled };
  if (checked !== undefined || radio) state.checked = checked === true;
  const row: PressableProps = {
    style: [styles.item, props.style, disabled && styles.disabled],
    focusable: !disabled,
    accessibilityRole: radio
      ? "menuitemradio"
      : checked === undefined
        ? "menuitem"
        : "menuitemcheckbox",
    accessibilityState: state,
  };
  if (!disabled) {
    const { close } = menu;
    row.onPress = () => {
      onPress?.();
      close?.();
    };
    row.focusStyle = menu.highlight;
  }
  if (props.accessibilityLabel !== undefined)
    row.accessibilityLabel = props.accessibilityLabel;
  // An open menu may hold hundreds of items, so each renders host elements directly:
  // Pressable, View and Text would add a fiber apiece and `row` already has their props.
  return createElement(
    "View",
    row,
    checked
      ? createElement(
          "View",
          markProps,
          createElement("Text", { style: ink }, "✓"),
        )
      : unchecked,
    props.children ??
      createElement("Text", { style: [ink, props.titleStyle] }, props.title),
  );
}

/** A non-focusable line between groups of items. */
function MenuSeparator(props: MenuSeparatorProps): ReactNode {
  const dark = useContext(MenuContext)?.dark === true;
  return createElement(View, {
    style: [styles.separator, dark && styles.darkSeparator, props.style],
    accessibilityRole: "none",
  });
}

Menu.Item = MenuItem;
Menu.Separator = MenuSeparator;
