import {
  createElement,
  type ReactNode,
  useInsertionEffect,
  useRef,
  useState,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { diff, type ListWindow, mapWindow } from "./list-diff.js";
import { type ListConfig, type ListRun, MAX_LIST_COUNT } from "./protocol.js";
import type { HostProps, ListRangeRequest, ListRows } from "./shadow-tree.js";
import { MAX_LAYOUT_POINTS, type StyleInput, type ViewStyle } from "./style.js";

/** FlatList-shaped API with opt-in bounded React mounting. */
interface ListCommonProps<T> {
  /** Mount only the requested reservoir of rows. Changing mode remounts the list. */
  windowed?: boolean;
  /**
   * Initial mounted row count in windowed mode; defaults to 10. Honoured as given,
   * even above the 512-row native request cap; mounting that many rows in one
   * commit is the app's choice.
   */
  initialNumToRender?: number;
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

/** Rows a windowed List mounts before native asks for any, as in React Native. */
const DEFAULT_INITIAL_NUM_TO_RENDER = 10;

/** Declares rows and native list scrolling, optionally mounting only a reservoir. */
export function List<T>(props: ListProps<T>): ReactNode {
  if ("itemExtent" in props === "estimatedItemExtent" in props)
    throw new TypeError(
      "List requires exactly one of itemExtent and estimatedItemExtent",
    );
  if ("itemExtent" in props) measurement(props.itemExtent, "itemExtent", true);
  else measurement(props.estimatedItemExtent, "estimatedItemExtent", true);
  if (props.overscan !== undefined)
    measurement(props.overscan, "overscan", false);
  // Untyped callers can pass null; it must fail validation, not mean the default.
  const initial =
    props.initialNumToRender === undefined
      ? DEFAULT_INITIAL_NUM_TO_RENDER
      : props.initialNumToRender;
  if (!Number.isInteger(initial) || initial < 0)
    throw new TypeError("initialNumToRender must be an integer at least 0");
  if (props.windowed) {
    if (props.data.length > MAX_LIST_COUNT)
      throw new TypeError(
        `windowed List data must contain at most ${MAX_LIST_COUNT} rows`,
      );
    // The component boundary makes a mode switch a fresh native list and reservoir.
    return createElement(WindowedList<T>, props);
  }
  return renderList(props);
}

function renderList<T>(
  props: ListProps<T>,
  rowsState?: ListRows,
  onListRange?: HostProps["onListRange"],
): ReactNode {
  const list: ListConfig = {
    axis: props.horizontal ? "horizontal" : "vertical",
    ...("itemExtent" in props
      ? { item_extent: props.itemExtent }
      : { estimated_item_extent: props.estimatedItemExtent }),
  };
  if (props.overscan !== undefined) list.overscan = props.overscan;
  const keys =
    process.env.NODE_ENV !== "production" ? new Set<string>() : undefined;
  if (rowsState) list.windowed = true;
  const renderRow = (item: T, index: number): ReactNode => {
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
  };
  const rows = rowsState ? [] : props.data.map(renderRow);
  if (rowsState)
    for (const run of rowsState.runs)
      for (let index = run.start; index < run.start + run.count; index++) {
        // Runs are constructed within data bounds; T may itself include undefined.
        rows.push(renderRow(props.data[index] as T, index));
      }
  return createElement(
    "View",
    {
      list,
      scroll: "none",
      style: props.style,
      hidden: props.hidden,
      ...(rowsState ? { rows: rowsState, onListRange } : {}),
    },
    rows,
  );
}

/**
 * Rejects requests against another committed order and avoids redundant updates.
 * A request whose range ends past the committed count or whose focus is not a row
 * of it is ignored, not clamped: it was computed against another declaration (for
 * example a reused revision after the list left and re-entered windowed mode), and
 * native requests again against the current one.
 */
export function requestedListWindow(
  request: ListRangeRequest,
  committed: { revision: number; count: number; window: ListWindow },
): ListWindow | undefined {
  if (request.revision !== committed.revision) return undefined;
  if (
    request.end > committed.count ||
    (request.focus !== null && request.focus >= committed.count)
  )
    return undefined;
  const previous = committed.window;
  if (
    request.start === previous.start &&
    request.end === previous.end &&
    request.focus === previous.focus
  )
    return undefined;
  return { start: request.start, end: request.end, focus: request.focus };
}

/** Produces ordered, nonempty runs with at most one extra pinned row. */
export function listWindowRuns(window: ListWindow): ListRun[] {
  const runs: ListRun[] = [];
  if (window.end > window.start)
    runs.push({ start: window.start, count: window.end - window.start });
  if (
    window.focus !== null &&
    (window.focus < window.start || window.focus >= window.end)
  ) {
    const pin = { start: window.focus, count: 1 };
    if (window.focus < window.start) runs.unshift(pin);
    else runs.push(pin);
  }
  return runs;
}

interface CommittedList<T> {
  data: readonly T[];
  revision: number;
  window: ListWindow;
}

function WindowedList<T>(props: ListProps<T>): ReactNode {
  const committed = useRef<CommittedList<T> | null>(null);
  const initialNumToRender =
    props.initialNumToRender ?? DEFAULT_INITIAL_NUM_TO_RENDER;
  // Only this initial reservoir (first mount, or data arriving into an empty list)
  // may exceed MAX_REQUEST_ROWS, as the app asked. After that, mapWindow never lets an
  // edit grow the window past the larger of its current length and that cap.
  const initialWindow = (count: number): ListWindow => ({
    start: 0,
    end: Math.min(count, initialNumToRender),
    focus: null,
  });
  const [requested, setRequested] = useState(() => ({
    revision: 0,
    window: initialWindow(props.data.length),
  }));
  const previous = committed.current;
  const splices =
    previous === null
      ? props.data.length === 0
        ? []
        : [{ at: 0, remove: 0, insert: props.data.length }]
      : previous.data === props.data
        ? []
        : diff(previous.data, props.data, props.keyExtractor);
  // Requests name a committed revision. After an order edit, use the mapped
  // committed window until another request replaces it, without a second commit.
  const baseline =
    previous !== null && requested.revision !== previous.revision
      ? previous.window
      : requested.window;
  // A list that held no rows has no window to map: data that arrives later (the usual
  // load-then-show pattern) mounts the initial reservoir, as on a first mount, instead
  // of nothing until native's first request.
  const window =
    previous === null
      ? baseline
      : previous.data.length === 0
        ? initialWindow(props.data.length)
        : mapWindow(baseline, splices);
  const revision = (previous?.revision ?? 0) + (splices.length > 0 ? 1 : 0);
  // Not a layout effect: under a hidden Activity, React still commits this List's
  // host ops but disconnects layout effects, so the baseline would lag what native
  // was sent (a later edit would diff against old data and repeat a revision).
  // Insertion effects run on every commit of a hidden subtree too.
  useInsertionEffect(() => {
    committed.current = { data: props.data, revision, window };
  });
  return renderList(
    props,
    {
      count: props.data.length,
      revision,
      runs: listWindowRuns(window),
      splices,
    },
    (request) => {
      const current = committed.current;
      if (current === null) return;
      if (request.revision !== current.revision) return;
      setRequested((previousRequest) => {
        const latest = committed.current;
        if (latest === null || request.revision !== latest.revision)
          return previousRequest;
        const next = requestedListWindow(request, {
          revision: latest.revision,
          count: latest.data.length,
          window:
            previousRequest.revision === latest.revision
              ? previousRequest.window
              : latest.window,
        });
        return next
          ? { revision: latest.revision, window: next }
          : previousRequest;
      });
    },
  );
}
