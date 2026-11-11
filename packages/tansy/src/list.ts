import { createElement, type ReactNode } from "react";
import type { AccessibilityProps } from "./accessibility.js";
import type { ListConfig } from "./protocol.js";
import { MAX_LAYOUT_POINTS, type StyleInput, type ViewStyle } from "./style.js";

/** FlatList-shaped API; all rows mount in this protocol stage. */
interface ListCommonProps<T> {
  /** Items retained by React in source order. */
  data: readonly T[];
  /** Renders the content of one row. */
  renderItem: (info: { item: T; index: number }) => ReactNode;
  /** Returns a stable, unique key for each item. */
  keyExtractor: (item: T, index: number) => string;
  /** Accessibility declaration applied to each wrapper row, outside renderItem content. */
  getItemAccessibility?: (item: T, index: number) => AccessibilityProps;
  /** Scrolls horizontally when true; defaults to vertical. */
  horizontal?: boolean;
  /** Extra layout distance on either side, in points; defaults to one viewport. */
  overscan?: number;
  /** Style of the native list container. */
  style?: StyleInput<ViewStyle>;
  /** Hides the list and its descendants without unmounting them. */
  hidden?: boolean;
}

/** Declares exactly one fixed size or native measurement hint. */
export type ListProps<T> = ListCommonProps<T> &
  (
    | { itemExtent: number; estimatedItemExtent?: never }
    | { estimatedItemExtent: number; itemExtent?: never }
  );

function measurement(value: number, name: string, positive: boolean): void {
  if (
    !Number.isFinite(value) ||
    value > MAX_LAYOUT_POINTS ||
    (positive ? value <= 0 : value < 0)
  )
    throw new TypeError(
      `${name} must be finite, ${positive ? "greater than" : "at least"} 0 and at most ${MAX_LAYOUT_POINTS}`,
    );
}

/** Declares rows and native list scrolling; all React rows mount. */
export function List<T>(props: ListProps<T>): ReactNode {
  if ("itemExtent" in props === "estimatedItemExtent" in props)
    throw new TypeError(
      "List requires exactly one of itemExtent and estimatedItemExtent",
    );
  if ("itemExtent" in props) measurement(props.itemExtent, "itemExtent", true);
  else measurement(props.estimatedItemExtent, "estimatedItemExtent", true);
  if (props.overscan !== undefined)
    measurement(props.overscan, "overscan", false);
  const list: ListConfig = {
    axis: props.horizontal ? "horizontal" : "vertical",
    ...("itemExtent" in props
      ? { item_extent: props.itemExtent }
      : { estimated_item_extent: props.estimatedItemExtent }),
  };
  if (props.overscan !== undefined) list.overscan = props.overscan;
  const keys =
    process.env.NODE_ENV !== "production" ? new Set<string>() : undefined;
  const rows = props.data.map((item, index) => {
    const key = props.keyExtractor(item, index);
    if (process.env.NODE_ENV !== "production" && keys) {
      if (keys.has(key))
        throw new Error(`List keyExtractor returned duplicate key: ${key}`);
      keys.add(key);
    }
    return createElement(
      "View",
      { ...props.getItemAccessibility?.(item, index), key },
      props.renderItem({ item, index }),
    );
  });
  return createElement(
    "View",
    { list, scroll: "none", style: props.style, hidden: props.hidden },
    rows,
  );
}
