import {
  createContext,
  createElement,
  type ReactNode,
  useContext,
  useLayoutEffect,
  useReducer,
  useState,
} from "react";
import { useColorScheme } from "./appearance.js";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import {
  Image,
  type ImageProps,
  Pressable,
  type PressableProps,
  Text,
  View,
} from "./components.js";
import { AnchoredMenu, anchorProps, Menu, useAnchorToken } from "./menu.js";
import type { Chevron, Toolbar as ToolbarRole } from "./protocol.js";
import type { HostProps } from "./shadow-tree.js";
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
  /**
   * When the bar is too narrow, native layout hides whole items, as NSToolbar does, and
   * a trailing » button lists them in a menu; defaults to true. `false` keeps every item
   * in the bar, squeezed to its 30 or 36 point minimum with its label cut.
   */
  overflow?: boolean;
  /** The » button's name for assistive technology; defaults to AppKit's "more toolbar items". */
  overflowLabel?: string;
}

/** Which items leave a crowded toolbar first: low, then standard, then high. */
export type ToolbarVisibilityPriority = "low" | "standard" | "high";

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
  /**
   * When the toolbar overflows, items leave priority first (`"low"`, then `"standard"`,
   * the default, then `"high"`) and trailing first within a priority, as NSToolbar's
   * `visibilityPriority` orders them. Any other value throws a TypeError at render.
   */
  visibilityPriority?: ToolbarVisibilityPriority;
}

/** Spacing inside a toolbar. */
export interface ToolbarSpacerProps {
  /** Grows to fill unused space; otherwise reserves eight points. */
  flexible?: boolean;
}

/**
 * Internal: one ToolbarItem as the bar's » menu reads it. Stable for the item's life;
 * `props` and `mounted` are written at commit (layout effects), so a menu row reads what
 * the item last committed.
 */
export interface ToolbarItemHandle {
  props: ToolbarItemProps;
  mounted: boolean;
  /** The overflowing bar the item last committed inside, if any. */
  bar: OverflowBar | null;
}

/** Internal: an overflowing Toolbar's menu state, shared with its items and spacers. */
interface OverflowBar {
  /** The rows of the open » menu (dead ones included); null while it is closed. */
  open: readonly ToolbarItemHandle[] | null;
  /** Opens the menu on `toolbar_overflow`'s items. */
  show: (items: readonly ToolbarItemHandle[]) => void;
  /** Closes the menu. */
  close: () => void;
  /** Re-renders the open menu after a row's item changed or unmounted. */
  refresh: () => void;
}

const Unified = /* @__PURE__ */ createContext(false);

/** The overflowing bar around an item or spacer; null without one or with `overflow={false}`. */
const Overflow = /* @__PURE__ */ createContext<OverflowBar | null>(null);

const BAR: ToolbarRole = { bar: {} };
const SPACE: ToolbarRole = { space: {} };
const OVERFLOW: ToolbarRole = { overflow: {} };

/** The `toolbar` declaration of an item with `priority`; throws for anything else. */
function itemRole(priority: unknown): ToolbarRole {
  if (priority === undefined || priority === "standard") return { item: {} };
  if (priority === "low" || priority === "high") return { item: { priority } };
  throw new TypeError(
    `visibilityPriority must be "low", "standard" or "high": ${String(priority)}`,
  );
}

/** Whether `next` changes what an item's » menu row shows. */
function rowChanged(previous: ToolbarItemProps, next: ToolbarItemProps) {
  return (
    previous.label !== next.label ||
    previous.accessibilityLabel !== next.accessibilityLabel ||
    previous.icon !== next.icon ||
    previous.disabled !== next.disabled
  );
}

const increment = (count: number) => count + 1;

/** An item's and the » button's native hover, pressed and focus looks. */
function interaction(dark: boolean) {
  return {
    hoverStyle: { backgroundColor: dark ? "#303033" : "#e5e5ea" },
    pressedStyle: { backgroundColor: dark ? "#555558" : "#c6c6c8" },
    focusStyle: { borderColor: AppKitColor.FOCUS_RING },
  };
}

/**
 * Horizontal manual focus group with native dragging. Place first in the root
 * column; add title text as a Text child. Items dim natively while the window is not
 * key; title text the app owns dims only with its own `inactiveStyle`. With `overflow`
 * (the default), items that do not fit leave the bar whole and a trailing » button
 * opens a menu of them; native layout decides, with no commit and no JS.
 */
export function Toolbar({
  windowDrag = true,
  overflow = true,
  overflowLabel = "more toolbar items",
  style,
  children,
  ...labels
}: ToolbarProps): ReactNode {
  const titlebar = useTitlebar();
  const dark = useColorScheme() === "dark";
  const unified = titlebar.height >= 52;
  const token = useAnchorToken();
  const [rows, setRows] = useState<readonly ToolbarItemHandle[] | null>(null);
  const [, refresh] = useReducer(increment, 0);
  const [bar] = useState(() => {
    const state: OverflowBar = {
      open: null,
      show: (items) => {
        state.open = items;
        setRows(items);
      },
      close: () => {
        state.open = null;
        setRows(null);
      },
      refresh,
    };
    return state;
  });
  // The » that anchored an open menu is gone: closed now, so turning overflow back on
  // does not reopen it.
  if (!overflow && rows) bar.close();
  const shown = rows?.filter((handle) => handle.mounted) ?? [];
  const open = shown.length > 0;
  const button: PressableProps &
    Pick<HostProps, "toolbar" | "onToolbarOverflow" | "chevron"> = {
    accessibilityLabel: overflowLabel,
    accessibilityState: { expanded: open },
    // As the items it stands for.
    focusable: "keyboard",
    toolbar: OVERFLOW,
    onToolbarOverflow: bar.show,
    // NSToolbar's two stroked chevrons, about 15.5 x 14 pt of grey ink: 111 in Light
    // and 141 in Dark, as desk-15 read them on screen, dimming to 181 and 98 while the
    // window is not key (desk-16), as its bordered items do.
    chevron: {
      direction: "double_right",
      color: dark ? [141, 141, 141, 255] : [111, 111, 111, 255],
      inactive_color: dark ? [98, 98, 98, 255] : [181, 181, 181, 255],
    } satisfies Chevron,
    ...interaction(dark),
    style: {
      // NSToolbar's round 38 pt button where the 52 pt strip holds it; in the compact
      // 40 pt bar, the icon-only item size, so it does not dwarf the 24 pt items.
      width: unified ? 38 : 30,
      height: unified ? 38 : 24,
      borderRadius: unified ? 19 : 12,
      borderWidth: 2,
      borderColor: "transparent",
      backgroundColor: "transparent",
      flexShrink: 0,
      // AppKit's » sits at the bar's trailing edge with the slack before it: while it
      // shows, native keeps the bar's flexible spaces at their minimum, so this margin
      // takes the width the hidden items freed and the shown items keep their places.
      marginLeft: "auto",
    },
  };
  return createElement(
    Overflow.Provider,
    { value: overflow ? bar : null },
    createElement(
      Unified.Provider,
      { value: unified },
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
          ...(overflow ? { toolbar: BAR } : {}),
          style: [
            {
              flexDirection: "row",
              alignItems: "center",
              gap: 8,
              paddingRight: 8,
              minHeight:
                titlebar.style === "transparent" ? titlebar.height : 40,
              paddingLeft: Math.max(titlebar.leading, 8),
              // The bar's width never derives from its items, which do not shrink.
              ...(overflow ? { minWidth: 0 } : {}),
            },
            style,
          ],
        },
        children,
        overflow && createElement(Pressable, anchorProps(button, token)),
      ),
      overflow &&
        createElement(
          AnchoredMenu,
          {
            anchor: token,
            visible: open,
            accessibilityLabel: overflowLabel,
            onRequestClose: bar.close,
          },
          rows?.map(
            (handle, index) =>
              handle.mounted &&
              createElement(OverflowRow, { key: index, handle, dark }),
          ),
        ),
    ),
  );
}

/**
 * One concealed item in the » menu: its label (and icon), disabled as the item is, with
 * no checkmark for a toggle's state (NSToolbar draws none). A press calls the item's
 * `onPress` as last committed.
 */
function OverflowRow({
  handle,
  dark,
}: {
  handle: ToolbarItemHandle;
  dark: boolean;
}): ReactNode {
  const item = handle.props;
  return createElement(
    Menu.Item,
    {
      title: item.label,
      accessibilityLabel: item.accessibilityLabel ?? item.label,
      disabled: item.disabled === true,
      onPress: () => handle.props.onPress?.(),
    },
    item.icon && [
      createElement(Image, {
        key: "icon",
        source: item.icon,
        accessibilityElementsHidden: true,
        style: { width: 16, height: 16, marginRight: 6 },
      }),
      // Menu.Item's own title ink, which a custom row restates.
      createElement(
        Text,
        {
          key: "title",
          style: { color: dark ? AppKitColor.LABEL_DARK : "#000000" },
        },
        item.label,
      ),
    ],
  );
}

/** Native interaction styles; icon-only defaults are 36×36 unified or 30×24 compact. */
export function ToolbarItem(props: ToolbarItemProps): ReactNode {
  // Native decodes a checked state strictly; refused here, the error names this prop.
  if (props.selected != null && typeof props.selected !== "boolean")
    throw new TypeError("selected must be a boolean");
  const role = itemRole(props.visibilityPriority);
  const unified = useContext(Unified);
  const bar = useContext(Overflow);
  const [handle] = useState<ToolbarItemHandle>(() => ({
    props,
    mounted: true,
    bar: null,
  }));
  // Commit-time only, so a discarded render never reaches the menu; an open menu that
  // shows this item re-renders when its row changes.
  useLayoutEffect(() => {
    const previous = handle.props;
    handle.props = props;
    handle.bar = bar;
    if (bar?.open?.includes(handle) && rowChanged(previous, props))
      bar.refresh();
  });
  // React also runs this cleanup without unmounting (a hidden Activity, a boundary that
  // suspends again) and the setup when the item shows again.
  useLayoutEffect(() => {
    handle.mounted = true;
    return () => {
      handle.mounted = false;
      if (handle.bar?.open?.includes(handle)) handle.bar.refresh();
    };
  }, [handle]);
  const dark = useColorScheme() === "dark";
  const background = dark ? "#303033" : "#e5e5ea";
  const disabled = props.disabled === true;
  const showsLabel = !props.icon || props.showsLabel;
  const item: PressableProps &
    Pick<HostProps, "toolbar" | "toolbarItemHandle"> = {
    accessibilityRole: "button",
    accessibilityLabel: props.accessibilityLabel ?? props.label,
    // Only a toggle item (one that passes `selected`) is checkable; a checked
    // state on a plain item would publish it as a checkbox.
    accessibilityState:
      props.selected === undefined
        ? { disabled }
        : { checked: props.selected, disabled },
    focusable: !disabled && "keyboard",
    ...(!disabled && props.onPress ? { onPress: props.onPress } : {}),
    ...(!disabled && interaction(dark)),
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
      // An overflowing bar hides an item whole instead of squeezing it.
      ...(bar ? { flexShrink: 0 } : {}),
    },
    ...(bar ? { toolbar: role, toolbarItemHandle: handle } : {}),
  };
  return createElement(
    Pressable,
    item,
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

/**
 * Non-interactive space that preserves the toolbar's native drag region. In an
 * overflowing bar a flexible space keeps 8 points and leaves in its own turn, as a
 * standard item does, with no menu row (NSToolbar's, desk-15); a fixed one stays.
 */
export function ToolbarSpacer({ flexible }: ToolbarSpacerProps): ReactNode {
  const overflow = useContext(Overflow) !== null;
  // One host type in every branch, so a spacer that changes is patched, not remounted.
  return createElement(
    "View",
    (flexible && overflow
      ? { toolbar: SPACE, style: { flexGrow: 1, minWidth: 8 } }
      : {
          style: flexible ? { flexGrow: 1 } : { width: 8 },
        }) satisfies HostProps,
  );
}
