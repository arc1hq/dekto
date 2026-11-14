import {
  createElement,
  Fragment,
  type ReactNode,
  type Ref,
  useImperativeHandle,
  useInsertionEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import {
  arrayRowSource,
  diffRows,
  type ListWindow,
  mapWindow,
  type RowSource,
} from "./list-diff.js";
import {
  type ListConfig,
  type ListRowMetadata,
  type ListRun,
  MAX_LIST_COUNT,
} from "./protocol.js";
import type {
  HostProps,
  ListRangeRequest,
  ListRows,
  ListScrollMailbox,
  ListScrollRequest,
} from "./shadow-tree.js";
import {
  MAX_LAYOUT_POINTS,
  type StyleInput,
  StyleSheet,
  type ViewStyle,
} from "./style.js";

/** FlatList-shaped API with opt-in bounded React mounting. */
interface ListCommonProps<T> {
  /** Imperative native scroll methods; do not call them during render. */
  ref?: Ref<ListHandle>;
  /** Initial logical row; consumed at the first commit with rows, once per mount. */
  initialScrollIndex?: number | undefined;
  /** Mount only the requested reservoir of rows. Changing mode remounts the list. */
  windowed?: boolean;
  /**
   * Initial mounted row count in windowed mode; defaults to 10. Honoured as given,
   * even above the 512-row native request cap; mounting that many rows in one
   * commit is the app's choice.
   */
  initialNumToRender?: number;
  /** Sorted unique logical item indices that stick at the leading edge. */
  stickyHeaderIndices?: readonly number[];
  /** Items retained by React in source order. */
  data: readonly T[];
  /** Renders the content of one row. */
  renderItem: (info: { item: T; index: number }) => ReactNode;
  /** Returns a stable, unique key for each item. */
  keyExtractor: (item: T, index: number) => string;
  /** Accessibility declaration applied to each wrapper row, outside renderItem content. */
  getItemAccessibility?: (item: T, index: number) => AccessibilityProps;
  /** Requests a move; the app commits its own reordered data. Needs focusable content for keyboard input. */
  onReorder?: (info: {
    from: number;
    to: number;
    item: T;
    input: "pointer" | "keyboard";
  }) => void;
  /** Spoken after a keyboard move commits; defaults to the destination and row count. */
  getReorderAnnouncement?: (item: T, to: number, count: number) => string;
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
export type ListSizing =
  | { itemExtent: number; estimatedItemExtent?: never }
  | { estimatedItemExtent: number; itemExtent?: never };

/** Declares exactly one fixed size or native measurement hint. */
export type ListProps<T> = ListCommonProps<T> & ListSizing;

type IndexedListProps<T> = Omit<
  ListCommonProps<T>,
  "data" | "keyExtractor" | "stickyHeaderIndices"
> &
  ListSizing & {
    locationToIndex?: (location: ScrollLocation) => number;
    source: RowSource<T>;
    rowMetadata?: ListRowMetadata[];
    arrayKeyExtractor?: (item: T, index: number) => string;
  };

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

// A row wrapper lays its children out along the list's axis, as React Native's
// horizontal cells do, so a SectionList item separator sharing its item's wrapper
// sits beside the item. Vertical wrappers keep the default column and no style, so
// their ops are unchanged. One registered object normalizes once for every row.
const rowStyles = StyleSheet.create({ horizontal: { flexDirection: "row" } });

/** Rows a windowed List mounts before native asks for any, as in React Native. */
const DEFAULT_INITIAL_NUM_TO_RENDER = 10;

/** Declares rows and native list scrolling, optionally mounting only a reservoir. */
export function List<T>(props: ListProps<T>): ReactNode {
  const rowMetadata = props.stickyHeaderIndices?.map(
    (index, position, indices) => {
      if (
        process.env.NODE_ENV !== "production" &&
        (!Number.isInteger(index) ||
          index < 0 ||
          index >= props.data.length ||
          (position > 0 && index <= (indices[position - 1] as number)))
      )
        throw new TypeError(
          "stickyHeaderIndices must be sorted, unique and in range",
        );
      return { index, kind: "item" as const, sticky: true as const };
    },
  );
  return IndexedList({
    ...props,
    ...(rowMetadata ? { rowMetadata } : {}),
    source: arrayRowSource(props.data, props.keyExtractor),
    arrayKeyExtractor: props.keyExtractor,
  });
}

/** Internal source-backed List; shares validation, rendering and reservoir state. */
export function IndexedList<T>(props: IndexedListProps<T>): ReactNode {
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
  if (props.windowed && props.source.count > MAX_LIST_COUNT)
    throw new TypeError(
      `windowed List data must contain at most ${MAX_LIST_COUNT} rows`,
    );
  return createElement(ScrollableList<T>, props);
}

/** Internal pure declaration renderer; callers must validate through IndexedList first. */
export function renderIndexedList<T>(
  props: IndexedListProps<T>,
  mailbox?: ListScrollMailbox,
): ReactNode {
  if (props.windowed) {
    // The component boundary makes a mode switch a fresh native list and reservoir.
    return createElement(WindowedList<T>, { ...props, scrollMailbox: mailbox });
  }
  return renderList(props, undefined, undefined, mailbox);
}

function renderList<T>(
  props: IndexedListProps<T>,
  rowsState?: ListRows,
  onListRange?: HostProps["onListRange"],
  scrollMailbox?: ListScrollMailbox,
): ReactNode {
  const list: ListConfig = {
    axis: props.horizontal ? "horizontal" : "vertical",
    ...("itemExtent" in props
      ? { item_extent: props.itemExtent }
      : { estimated_item_extent: props.estimatedItemExtent }),
  };
  if (props.onReorder) list.reorder = true;
  if (props.rowMetadata?.length) list.row_metadata = props.rowMetadata;
  if (props.overscan !== undefined) list.overscan = props.overscan;
  const keys =
    process.env.NODE_ENV !== "production" ? new Set<string>() : undefined;
  if (rowsState) list.windowed = true;
  const rowProps = props.horizontal ? { style: rowStyles.horizontal } : {};
  const renderRow = (item: T, index: number): ReactNode => {
    const key = props.source.keyAt(index);
    if (process.env.NODE_ENV !== "production" && keys) {
      if (keys.has(key))
        throw new Error(`List keyExtractor returned duplicate key: ${key}`);
      keys.add(key);
    }
    return createElement(
      "View",
      {
        ...rowProps,
        ...(props.onReorder
          ? {
              reorderIndex: index,
              accessibilityHint: props.horizontal
                ? "Option-Left or Option-Right to move"
                : "Option-Up or Option-Down to move",
            }
          : {}),
        ...props.getItemAccessibility?.(item, index),
        key,
      },
      props.renderItem({ item, index }),
    );
  };
  const rows: ReactNode[] = [];
  const runs = rowsState?.runs ?? [{ start: 0, count: props.source.count }];
  for (const run of runs)
    for (let index = run.start; index < run.start + run.count; index++)
      rows.push(renderRow(props.source.itemAt(index), index));
  return createElement(
    "View",
    {
      list,
      scrollMailbox,
      ...(props.onReorder
        ? {
            onReorder: (event: {
              from: number;
              to: number;
              input: "pointer" | "keyboard";
            }) => {
              if (
                event.from >= props.source.count ||
                event.to >= props.source.count
              )
                return;
              props.onReorder?.({
                ...event,
                item: props.source.itemAt(event.from),
              });
            },
          }
        : {}),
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
    (request.focus !== null && request.focus >= committed.count) ||
    (request.drag != null && request.drag >= committed.count)
  )
    return undefined;
  const previous = committed.window;
  if (
    request.start === previous.start &&
    request.end === previous.end &&
    request.focus === previous.focus &&
    (request.drag ?? null) === (previous.drag ?? null)
  )
    return undefined;
  return {
    start: request.start,
    end: request.end,
    focus: request.focus,
    ...(request.drag === undefined ? {} : { drag: request.drag }),
  };
}

/**
 * Produces at most four ascending, nonoverlapping runs: the range plus focus, sticky
 * and drag pins. Each pin adds one row unless another run already mounts it.
 */
export function listWindowRuns(
  window: ListWindow,
  stickyPin: number | null = null,
): ListRun[] {
  const runs: ListRun[] = [];
  if (window.end > window.start)
    runs.push({ start: window.start, count: window.end - window.start });
  const pins = [window.focus, stickyPin, window.drag ?? null];
  for (const [position, pin] of pins.entries())
    if (
      pin !== null &&
      !pins.slice(0, position).includes(pin) &&
      (pin < window.start || pin >= window.end)
    )
      runs.push({ start: pin, count: 1 });
  return runs.sort((left, right) => left.start - right.start);
}

/**
 * Headers and sticky entries of a metadata table, in index order: the boundaries of
 * native's sticky index. Built once per table so that each window's sticky pin is a
 * binary search, not a scan past decorations. A table that holds only boundaries
 * (a SectionList without footers or separators) is returned as is, not copied.
 */
export function stickyBoundaries(
  metadata: readonly ListRowMetadata[] | undefined,
): readonly ListRowMetadata[] {
  if (metadata === undefined) return [];
  const boundary = (entry: ListRowMetadata) =>
    entry.kind === "header" || entry.sticky === true;
  return metadata.every(boundary) ? metadata : metadata.filter(boundary);
}

/**
 * The row native pins at the leading edge when `row` is there: the last header or
 * sticky item at or before it, or null when there is none or that boundary is a
 * nonsticky header, which ends the previous section's sticky interval.
 * Reads O(log boundaries) entries.
 */
export function governingStickyRow(
  boundaries: readonly ListRowMetadata[],
  row: number,
): number | null {
  let lower = 0;
  let upper = boundaries.length;
  while (lower < upper) {
    const middle = Math.floor((lower + upper) / 2);
    // middle < upper <= length, so the entry exists.
    if ((boundaries[middle] as ListRowMetadata).index <= row)
      lower = middle + 1;
    else upper = middle;
  }
  const boundary = boundaries[lower - 1];
  return boundary?.sticky ? boundary.index : null;
}

interface CommittedList<T> {
  source: RowSource<T>;
  revision: number;
  window: ListWindow;
}

function WindowedList<T>(
  props: IndexedListProps<T> & {
    scrollMailbox?: ListScrollMailbox | undefined;
  },
): ReactNode {
  const committed = useRef<CommittedList<T> | null>(null);
  const initialNumToRender =
    props.initialNumToRender ?? DEFAULT_INITIAL_NUM_TO_RENDER;
  // Only this initial reservoir (first mount, or data arriving into an empty list)
  // may exceed MAX_REQUEST_ROWS, as the app asked. After that, mapWindow never lets an
  // edit grow the window past the larger of its current length and that cap.
  const initialWindow = (count: number): ListWindow => ({
    start: count === 0 ? 0 : (props.initialScrollIndex ?? 0),
    end: Math.min(count, (props.initialScrollIndex ?? 0) + initialNumToRender),
    focus: null,
  });
  const [requested, setRequested] = useState(() => ({
    revision: 0,
    window: initialWindow(props.source.count),
  }));
  const previous = committed.current;
  const splices =
    previous === null
      ? props.source.count === 0
        ? []
        : [{ at: 0, remove: 0, insert: props.source.count }]
      : previous.source.snapshot === props.source.snapshot
        ? []
        : diffRows(
            props.arrayKeyExtractor && previous.source.withKeyExtractor
              ? previous.source.withKeyExtractor(props.arrayKeyExtractor)
              : previous.source,
            props.source,
          );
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
      : previous.source.count === 0
        ? initialWindow(props.source.count)
        : mapWindow(baseline, splices);
  const revision = (previous?.revision ?? 0) + (splices.length > 0 ? 1 : 0);
  // The sticky pin is derived, never stored: this render's table and mapped window
  // are exactly what this commit sends, so section edits cannot leave it stale.
  const boundaries = useMemo(
    () => stickyBoundaries(props.rowMetadata),
    [props.rowMetadata],
  );
  const stickyPin =
    window.end > window.start
      ? governingStickyRow(boundaries, window.start)
      : null;
  // Not a layout effect: under a hidden Activity, React still commits this List's
  // host ops but disconnects layout effects, so the baseline would lag what native
  // was sent (a later edit would diff against old data and repeat a revision).
  // Insertion effects run on every commit of a hidden subtree too.
  useInsertionEffect(() => {
    committed.current = { source: props.source, revision, window };
  });
  return renderList(
    props,
    {
      count: props.source.count,
      revision,
      runs: listWindowRuns(window, stickyPin),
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
          count: latest.source.count,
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
    props.scrollMailbox,
  );
}

/** Native list scrolling without re-rendering rows. Calls during render are unsupported. */
export interface ListHandle {
  /** Targets a logical row, including decorations on SectionList. */
  scrollToIndex(params: {
    index: number;
    viewPosition?: number;
    viewOffset?: number;
    animated?: false;
  }): void;
  /** Targets a main-axis offset in points, clamped natively. */
  scrollToOffset(params: { offset: number; animated?: false }): void;
  /** Targets the end of this commit's content. */
  scrollToEnd(params?: { animated?: false }): void;
}

function rejectAnimation(animated: false | undefined): void {
  if ((animated as boolean | undefined) === true)
    throw new TypeError("animated scrolling is not supported");
}

/** Section-local target; itemIndex is a data index, unlike React Native's header index. */
export interface ScrollLocation {
  sectionIndex: number;
  itemIndex?: number;
  viewPosition?: number;
  viewOffset?: number;
  animated?: false;
}

/** SectionList adds section-local scrolling to the flattened List methods. */
export interface SectionListHandle extends ListHandle {
  /** Targets a data item, or the first decoration of an empty section. */
  scrollToLocation(params: ScrollLocation): void;
}

interface ScrollMailbox extends ListScrollMailbox {
  queueCommitted(command: ListScrollRequest): void;
}

function createScrollMailbox(): ScrollMailbox {
  let binding: ListScrollMailbox["binding"] = null;
  let deferred: ListScrollRequest | null = null;
  return {
    command: null,
    dispatch: null,
    get binding() {
      return binding;
    },
    set binding(next) {
      binding = next;
      // A descendant insertion effect may precede ancestor placement. The emitter
      // installs this binding during create, still before this commit's flush.
      if (next !== null && deferred !== null) {
        next.queue(deferred);
        deferred = null;
      }
    },
    queueCommitted(command) {
      if (binding === null) deferred = command;
      else binding.queue(command);
    },
  };
}

// This boundary is unconditional so ref and initial-index edits preserve native identity.
function ScrollableList<T>(props: IndexedListProps<T>): ReactNode {
  const [mailbox] = useState(createScrollMailbox);
  const pendingMove = useRef<{
    key: string;
    item: T;
    from: number;
    to: number;
    destinationKey: string;
    count: number;
    source: unknown;
  } | null>(null);
  const spoken = useRef("");
  const announcementSequence = useRef(0);
  const pending = pendingMove.current;
  const moved =
    pending !== null &&
    pending.source !== props.source.snapshot &&
    pending.count === props.source.count &&
    props.source.keyAt(pending.to) === pending.key &&
    // Removal shifts the destination neighbour even when native skips rows.
    props.source.keyAt(pending.to + (pending.to > pending.from ? -1 : 1)) ===
      pending.destinationKey;
  const announcement = moved
    ? (props.getReorderAnnouncement?.(
        pending.item,
        pending.to,
        props.source.count,
      ) ?? `Moved to position ${pending.to + 1} of ${props.source.count}`)
    : spoken.current;
  // Publish the next key during render, but consume it only when this move commits.
  const announcementKey = announcementSequence.current + (moved ? 1 : 0);
  useInsertionEffect(() => {
    announcementSequence.current = announcementKey;
    spoken.current = announcement;
    if (pending !== null && pending.source !== props.source.snapshot)
      pendingMove.current = null;
    if (!props.onReorder) {
      pendingMove.current = null;
      spoken.current = "";
    }
  });
  const initialConsumed = useRef(false);
  const location = useRef<ScrollLocation | null>(null);
  const latest = useRef(props);
  latest.current = props;
  const initialIndex = props.initialScrollIndex;
  if (
    initialIndex !== undefined &&
    (!Number.isSafeInteger(initialIndex) || initialIndex < 0)
  )
    throw new TypeError(
      "initialScrollIndex must be a non-negative safe integer",
    );
  if (
    !initialConsumed.current &&
    initialIndex !== undefined &&
    props.source.count > 0 &&
    initialIndex >= props.source.count
  )
    throw new RangeError("initialScrollIndex out of range");
  useImperativeHandle(props.ref, () => {
    const queue = (command: ListScrollRequest) => {
      location.current = null;
      mailbox.command = command;
      mailbox.dispatch?.();
    };
    const handle: SectionListHandle = {
      scrollToIndex({ index, viewPosition = 0, viewOffset = 0, animated }) {
        if (mailbox.binding === null) return;
        if (!Number.isSafeInteger(index) || index < 0)
          throw new TypeError("index must be a non-negative safe integer");
        if (index >= latest.current.source.count)
          throw new RangeError(
            `scrollToIndex out of range: requested index ${index} but maximum is ${latest.current.source.count - 1}`,
          );
        if (
          !Number.isFinite(viewPosition) ||
          viewPosition < 0 ||
          viewPosition > 1
        )
          throw new TypeError("viewPosition must be finite in [0, 1]");
        if (
          !Number.isFinite(viewOffset) ||
          Math.abs(viewOffset) > MAX_LAYOUT_POINTS
        )
          throw new TypeError("viewOffset exceeds finite layout range");
        rejectAnimation(animated);
        queue({ index, view_position: viewPosition, view_offset: viewOffset });
      },
      scrollToLocation(params) {
        if (mailbox.binding === null) return;
        const resolve = latest.current.locationToIndex;
        if (resolve === undefined)
          throw new TypeError("scrollToLocation requires SectionList");
        handle.scrollToIndex({ ...params, index: resolve(params) });
        location.current = { ...params };
      },
      scrollToOffset({ offset, animated }) {
        if (mailbox.binding === null) return;
        if (!Number.isFinite(offset) || offset < 0 || offset > 2 ** 50)
          throw new TypeError("offset must be finite in [0, 2^50]");
        rejectAnimation(animated);
        queue({ offset });
      },
      scrollToEnd({ animated } = {}) {
        if (mailbox.binding === null) return;
        rejectAnimation(animated);
        queue({ end: true });
      },
    };
    return handle;
  }, [mailbox]);
  return createElement(
    Fragment,
    null,
    renderIndexedList(
      {
        ...props,
        ...(props.onReorder
          ? {
              onReorder: (info: {
                from: number;
                to: number;
                item: T;
                input: "pointer" | "keyboard";
              }) => {
                pendingMove.current =
                  info.input === "keyboard"
                    ? {
                        key: props.source.keyAt(info.from),
                        item: info.item,
                        from: info.from,
                        to: info.to,
                        destinationKey: props.source.keyAt(info.to),
                        count: props.source.count,
                        source: props.source.snapshot,
                      }
                    : null;
                props.onReorder?.(info);
              },
            }
          : {}),
        initialScrollIndex: initialConsumed.current ? undefined : initialIndex,
      },
      mailbox,
    ),
    props.onReorder
      ? createElement("View", {
          key: announcementKey,
          accessibilityLiveRegion: "polite",
          accessibilityValue: { text: announcement },
          style: { width: 0, height: 0 },
        })
      : null,
    createElement(ScrollCommands, {
      mailbox,
      count: props.source.count,
      initial: () => {
        if (initialConsumed.current || props.source.count === 0) return null;
        initialConsumed.current = true;
        return initialIndex === undefined
          ? null
          : { index: initialIndex, view_position: 0, view_offset: 0 };
      },
      resolve: (command: ListScrollRequest) => {
        const target = location.current;
        location.current = null;
        if (target === null || !("index" in command)) return command;
        try {
          return {
            ...command,
            index: props.locationToIndex?.(target) ?? props.source.count,
          };
        } catch (error) {
          if (!(error instanceof RangeError)) throw error;
          return { ...command, index: props.source.count };
        }
      },
    }),
  );
}

function ScrollCommands({
  mailbox,
  count,
  initial,
  resolve,
}: {
  initial: () => ListScrollRequest | null;
  resolve: (command: ListScrollRequest) => ListScrollRequest;
  mailbox: ScrollMailbox;
  count: number;
}): ReactNode {
  const [, dispatch] = useReducer((value: number) => value + 1, 0);
  useInsertionEffect(() => {
    mailbox.dispatch = dispatch;
    const first = initial();
    const command = mailbox.command === null ? first : resolve(mailbox.command);
    mailbox.command = null;
    if (command !== null) {
      if ("index" in command && command.index >= count) {
        if (process.env.NODE_ENV !== "production")
          console.error(
            `scrollToIndex dropped: index ${command.index}, count ${count}`,
          );
      } else mailbox.queueCommitted(command);
    }
  });
  useInsertionEffect(
    () => () => {
      mailbox.dispatch = null;
      mailbox.command = null;
    },
    [mailbox],
  );
  return null;
}
