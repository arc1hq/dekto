import { createElement, type ReactNode, useState } from "react";
import { View } from "./components.js";
import { SegmentedControl } from "./segmented-control.js";
import type { StyleInput, ViewStyle } from "./style.js";

/** A stable tab identity, visible title and panel content. */
export interface TabsItem {
  key: string;
  title: string;
  children?: ReactNode;
}

/** A segmented tab bar and its labelled panels. */
export interface TabsProps {
  /** Nonempty array with unique string keys; titles also name the panels. */
  items: readonly TabsItem[];
  /** Controlled selection; must name an item. Cannot accompany defaultSelectedKey. */
  selectedKey?: string;
  /** Initial uncontrolled selection; defaults to the first item. */
  defaultSelectedKey?: string;
  /** Called on activation of a different tab, including native arrow navigation. */
  onSelectionChange?: (key: string) => void;
  /** Mounts only the active panel, discarding state on exit. Defaults to false. */
  unmountInactive?: boolean;
  /** Accessible name of the tab bar. */
  accessibilityLabel?: string;
  /** Outer container style, over `maxWidth: "100%"` and `minWidth: 0`. */
  style?: StyleInput<ViewStyle>;
  /** Segmented tab bar style, over the track's `maxWidth: "100%"` and `minWidth: 0`. */
  tabListStyle?: StyleInput<ViewStyle>;
  /** Style shared by panel wrappers. */
  panelStyle?: StyleInput<ViewStyle>;
}

// A one-line label's min-content width is its whole width, so with no bound a Tabs is
// as wide as its titles even in a narrower row or centring column, past its parent
// (tz-1). The maximum fits it to such a parent and the zero minimum lets a row shrink it
// for margins and siblings; the app's style comes after both, so its keys replace them.
const bounded: ViewStyle = { maxWidth: "100%", minWidth: 0 };

/**
 * Selection follows native horizontal focus-group navigation. Inactive panels stay
 * mounted and hidden unless unmountInactive is true. Removing the uncontrolled
 * selection falls back to the first item; stable keys preserve retained panel state.
 */
export function Tabs(props: TabsProps): ReactNode {
  if (props.selectedKey !== undefined && props.defaultSelectedKey !== undefined)
    throw new TypeError(
      "Tabs cannot combine selectedKey and defaultSelectedKey",
    );
  if (!Array.isArray(props.items) || props.items.length === 0)
    throw new TypeError("Tabs items must be a nonempty array");
  const items: readonly TabsItem[] = props.items;
  const keys = new Set<string>();
  for (const item of items) {
    if (
      item === null ||
      typeof item !== "object" ||
      typeof item.key !== "string" ||
      typeof item.title !== "string" ||
      keys.has(item.key)
    )
      throw new TypeError(
        "Tabs items need unique string keys and string titles",
      );
    keys.add(item.key);
  }
  for (const name of ["selectedKey", "defaultSelectedKey"] as const)
    if (props[name] !== undefined && typeof props[name] !== "string")
      throw new TypeError(`Tabs ${name} must name an item`);
  if (
    props.unmountInactive !== undefined &&
    typeof props.unmountInactive !== "boolean"
  )
    throw new TypeError("Tabs unmountInactive must be boolean");
  if (props.selectedKey !== undefined && !keys.has(props.selectedKey))
    throw new TypeError("Tabs selectedKey must name an item");
  const [localKey, setLocalKey] = useState(() => {
    const initialKey = props.defaultSelectedKey ?? items[0]?.key;
    if (initialKey !== undefined && !keys.has(initialKey))
      throw new TypeError("Tabs defaultSelectedKey must name an item");
    return initialKey;
  });
  const requestedKey = props.selectedKey ?? localKey;
  const selectedIndex = Math.max(
    0,
    items.findIndex((item) => item.key === requestedKey),
  );
  return createElement(
    View,
    { style: [bounded, props.style] },
    // The bar's segments size from their labels, so a long title is cut inside its
    // segment only where the Tabs box is narrower than its titles.
    createElement(SegmentedControl, {
      values: items.map((item) => item.title),
      selectedIndex,
      accessibilityRole: "tablist",
      ...(props.accessibilityLabel === undefined
        ? {}
        : { accessibilityLabel: props.accessibilityLabel }),
      selectionFollowsFocus: true,
      style: props.tabListStyle,
      onValueChange: (_title, index) => {
        const item = items[index];
        if (item === undefined)
          throw new Error("Tabs received an invalid segment index");
        if (props.selectedKey === undefined) setLocalKey(item.key);
        props.onSelectionChange?.(item.key);
      },
    }),
    items.map((item, index) => {
      const active = index === selectedIndex;
      if (props.unmountInactive && !active) return null;
      return createElement(
        View,
        {
          key: item.key,
          accessibilityRole: "tabpanel",
          accessibilityLabel: item.title,
          hidden: !active,
          style: props.panelStyle,
        },
        item.children,
      );
    }),
  );
}
