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
  type ListSplice,
  type ListWindow,
  mapFilledWindow,
  type RowSource,
  remapRanges,
  remapRow,
} from "./list-diff.js";
import {
  type DesiredSelection,
  inRanges,
  type KeyIndex,
  type ListSelection,
  RangeSelection,
  RowSpace,
  resolveSelection,
  sameSelection,
} from "./list-selection.js";
import type {
  Disclosure,
  KeyEvent,
  ListConfig,
  ListRowMetadata,
  ListRun,
  SelectionChange,
  SelectionConfig,
} from "./protocol.js";
import { MAX_LIST_COUNT, MAX_SELECTION_RANGES } from "./protocol.js";
import type {
  AnchorToken,
  HostProps,
  ListRangeRequest,
  ListRows,
  ListScrollMailbox,
  ListScrollRequest,
  ListSelectionRequest,
} from "./shadow-tree.js";
import {
  MAX_LAYOUT_POINTS,
  type StyleInput,
  StyleSheet,
  type ViewStyle,
} from "./style.js";

/**
 * Native row selection, shared by List and SectionList. Native owns it: clicks and
 * keys change and paint it at once, also while JS is busy, and JS hears one
 * coalesced `onSelectionChange` per change. `selection` overrides it, as `value` does
 * for TextInput: after each commit and each native change, a differing `selection`
 * is sent back to native. Keys are the rows' `keyExtractor` keys.
 */
export interface ListSelectionProps<Info> {
  /** Makes rows selectable and the list a Tab stop. A change starts a new selection. */
  selectionMode?: "single" | "multiple";
  /** Controlled selection: the value `onSelectionChange` gave, or keys. */
  selection?: ListSelection | readonly string[];
  /** Initial keys of an uncontrolled selection; sent once. Not with `selection`. */
  defaultSelection?: readonly string[];
  /** Called after each native selection change, never for JS's own requests. */
  onSelectionChange?: (selection: ListSelection) => void;
  /** Whether clicks may clear the selection; defaults to true. */
  allowsEmptySelection?: boolean;
  /** `"none"` keeps the selection but paints no native row highlight. */
  selectionHighlight?: "native" | "none";
  /**
   * Called on a double-click on a selectable row, after its selection change, and on
   * Enter for the row the keyboard is at while the list itself has focus. Rows whose
   * content is a Pressable act on press instead.
   */
  onRowAction?: (info: Info) => void;
}

/** What `renderItem` receives; `selected` mirrors native, at most one commit late. */
export interface ListRenderItemInfo<T> {
  item: T;
  index: number;
  readonly selected: boolean;
}

/** FlatList-shaped API with opt-in bounded React mounting. */
interface ListCommonProps<T>
  extends ListSelectionProps<{ item: T; index: number }> {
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
  renderItem: (info: ListRenderItemInfo<T>) => ReactNode;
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
  /**
   * Keeps the list at its end, as a ScrollView's `stickToEnd` does. It opens there, unless
   * `initialScrollIndex` names a row, and in windowed mode mounts its last rows first.
   */
  stickToEnd?: boolean;
  /** As a ScrollView's `onAtEndChange`: once per crossing, with or without `stickToEnd`. */
  onAtEndChange?: (atEnd: boolean) => void;
  /** Accessible name of the native list container. */
  accessibilityLabel?: string;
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
    /** The selection key of an item row; defaults to the source's row key. */
    selectionKeyAt?: (source: RowSource<T>, index: number) => string;
    /** Declares `list.outline`; OutlineList only. */
    outline?: true;
    /** Internal declarations of each mounted wrapper; OutlineList only. */
    getRowProps?: (item: T, index: number) => Pick<HostProps, "outlineRow">;
    /** Called for a native `disclosure` naming the committed row space, only. */
    onDisclosure?: (event: Disclosure) => void;
    /** A selection one native intent asks for; requested in the commit that carries it. */
    selectionIntent?: SelectionIntent | undefined;
    /** Internal: ComboBox's popup list. See `PopupList`. */
    popup?: PopupList | undefined;
  };

/**
 * A selectable list that an input's keys drive while focus stays in the input: the
 * list is no Tab stop, `token` names its View for the input's `combobox.list` link,
 * and `reveal` scrolls an item to the top in the first commit that carries this
 * object; a new object reveals again.
 */
export interface PopupList {
  token: AnchorToken;
  reveal: number | undefined;
}

/**
 * A row that one native disclosure intent selects, anchors and focuses. Without
 * `whenCursorRemoved` each render carrying it requests it, so the caller passes it
 * in exactly one committed render; with it, it applies only in the render whose
 * own splices removed the cursor. The reply that acknowledges the request reaches
 * `onSelectionChange`: the change answers user input, not an application request.
 */
export interface SelectionIntent {
  /** An item row in the row space of the render that carries this intent. */
  row: number;
  /**
   * Only when this render's splices removed the observed cursor; surviving
   * selected rows then stay selected in multiple mode.
   */
  whenCursorRemoved: boolean;
}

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

/**
 * The sticky item rows of `stickyHeaderIndices`. Development refuses indices that
 * are not sorted, unique integers inside the data. Production, where native would
 * refuse the whole list, keeps the ones inside the data, sorted and unique; indices
 * that are already valid are used as given.
 */
function stickyRows(
  indices: readonly number[],
  count: number,
): ListRowMetadata[] {
  const inside = (index: number) =>
    Number.isInteger(index) && index >= 0 && index < count;
  let rows = indices;
  if (
    !indices.every(
      (index, position) =>
        inside(index) &&
        (position === 0 || index > (indices[position - 1] as number)),
    )
  ) {
    if (process.env.NODE_ENV !== "production")
      throw new TypeError(
        "stickyHeaderIndices must be sorted, unique and in range",
      );
    rows = [...new Set(indices)].filter(inside).sort((a, b) => a - b);
  }
  return rows.map((index) => ({ index, kind: "item", sticky: true }));
}

/** Declares rows and native list scrolling, optionally mounting only a reservoir. */
export function List<T>(props: ListProps<T>): ReactNode {
  const rowMetadata =
    props.stickyHeaderIndices &&
    stickyRows(props.stickyHeaderIndices, props.data.length);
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
  validateSelection(props);
  return createElement(ScrollableList<T>, props);
}

function validateSelection(props: ListSelectionProps<never>): void {
  const mode = props.selectionMode;
  if (mode !== undefined && mode !== "single" && mode !== "multiple")
    throw new TypeError('selectionMode must be "single" or "multiple"');
  if (props.selection !== undefined && props.defaultSelection !== undefined)
    throw new TypeError(
      "List takes selection or defaultSelection, not both; use selection with onSelectionChange",
    );
  if (
    mode === undefined &&
    (props.selection !== undefined || props.defaultSelection !== undefined)
  )
    throw new TypeError("List selection requires selectionMode");
  const highlight = props.selectionHighlight;
  if (highlight !== undefined && highlight !== "native" && highlight !== "none")
    throw new TypeError('selectionHighlight must be "native" or "none"');
  if (
    props.allowsEmptySelection !== undefined &&
    typeof props.allowsEmptySelection !== "boolean"
  )
    throw new TypeError("allowsEmptySelection must be boolean");
}

/** Internal pure declaration renderer; callers must validate through IndexedList first. */
export function renderIndexedList<T>(
  props: IndexedListProps<T>,
  mailbox?: ListScrollMailbox,
  plain?: PlainRowSpace,
): ReactNode {
  if (props.windowed) {
    // The component boundary makes a mode switch a fresh native list and reservoir.
    return createElement(WindowedList<T>, { ...props, scrollMailbox: mailbox });
  }
  return renderList(props, {
    windowed: false,
    rows: plain?.rows,
    selection: plain?.selection,
    scrollMailbox: mailbox,
    onListDisclosure: plain?.disclosure,
  });
}

/** What one list render sends besides its rows. */
interface ListDeclaration {
  windowed: boolean;
  rows?: ListRows | undefined;
  onListRange?: HostProps["onListRange"];
  scrollMailbox?: ListScrollMailbox | undefined;
  selection?: SelectionBinding | undefined;
  onListDisclosure?: HostProps["onListDisclosure"] | undefined;
}

/**
 * Forwards a native disclosure intent only when it names the committed row space:
 * an intent computed before a structural commit is stale and must not be
 * reinterpreted against the rows now at its index.
 */
function disclosureReceiver(
  committed: {
    current: { source: { count: number }; revision: number } | null;
  },
  receive: ((event: Disclosure) => void) | undefined,
): HostProps["onListDisclosure"] | undefined {
  if (receive === undefined) return undefined;
  return (event) => {
    const current = committed.current;
    if (
      current !== null &&
      event.rows_revision === current.revision &&
      event.index < current.source.count
    )
      receive(event);
  };
}

/**
 * The splices from the committed snapshot to this render's: every row inserted on a
 * first declaration, none for the same snapshot, otherwise a key diff.
 */
function rowSplices<T>(
  previous: { source: RowSource<T> } | null,
  props: IndexedListProps<T>,
): readonly ListSplice[] {
  if (previous === null)
    return props.source.count === 0
      ? []
      : [{ at: 0, remove: 0, insert: props.source.count }];
  if (previous.source.snapshot === props.source.snapshot) return [];
  return diffRows(
    props.arrayKeyExtractor && previous.source.withKeyExtractor
      ? previous.source.withKeyExtractor(props.arrayKeyExtractor)
      : previous.source,
    props.source,
  );
}

/** The row space and selection of a selectable list that mounts every row. */
interface PlainRowSpace {
  rows: ListRows | undefined;
  selection: SelectionBinding | undefined;
  disclosure: HostProps["onListDisclosure"] | undefined;
}

/**
 * A list that mounts every row has no row space unless it is selectable. Then it
 * declares one, so native and JS agree what each selection index means: one
 * `list_rows` with this render's splices in the same batch as the child edits.
 * Inactive (and reset) while the list is windowed, which owns its own.
 */
function usePlainRowSpace<T>(props: IndexedListProps<T>): PlainRowSpace {
  const committed = useRef<{ source: RowSource<T>; revision: number } | null>(
    null,
  );
  const active = !props.windowed && props.selectionMode !== undefined;
  // Leaving selection drops native's row space; returning restarts it at revision 1.
  const previous = active ? committed.current : null;
  const splices = active ? rowSplices(previous, props) : [];
  const revision = (previous?.revision ?? 0) + (splices.length > 0 ? 1 : 0);
  const selection = useListSelection(props, active, revision, splices);
  // An insertion effect, as in WindowedList, so a hidden Activity keeps the baseline.
  useInsertionEffect(() => {
    committed.current = active ? { source: props.source, revision } : null;
  });
  const count = props.source.count;
  return {
    rows: active
      ? {
          count,
          revision,
          runs: count === 0 ? [] : [{ start: 0, count }],
          splices,
        }
      : undefined,
    selection,
    disclosure: active
      ? disclosureReceiver(committed, props.onDisclosure)
      : undefined,
  };
}

/**
 * A React key for the row at `index` whose own key is already in `keys`: unused
 * there, and added to it. An app key may itself contain NUL, so it lengthens
 * until unused.
 */
function uniqueKey(keys: Set<string>, key: string, index: number): string {
  let unique = `${key}\0${index}`;
  while (keys.has(unique)) unique += "\0";
  keys.add(unique);
  return unique;
}

function renderList<T>(
  props: IndexedListProps<T>,
  declaration: ListDeclaration,
): ReactNode {
  const {
    rows: rowsState,
    onListRange,
    scrollMailbox,
    selection,
    onListDisclosure,
  } = declaration;
  const list: ListConfig = {
    axis: props.horizontal ? "horizontal" : "vertical",
    ...("itemExtent" in props
      ? { item_extent: props.itemExtent }
      : { estimated_item_extent: props.estimatedItemExtent }),
  };
  if (props.onReorder) list.reorder = true;
  if (props.rowMetadata?.length) list.row_metadata = props.rowMetadata;
  if (props.overscan !== undefined) list.overscan = props.overscan;
  if (props.outline) list.outline = true;
  if (props.stickToEnd) list.stick_to_end = true;
  // The React keys of this render's mounted rows. A repeated key makes React keep or
  // drop the wrong children, so native's children and mounted runs disagree and
  // native refuses the batch. Development refuses a repeat; production makes it
  // unique, for one Set insertion per row when every key is unique.
  const keys = new Set<string>();
  if (declaration.windowed) list.windowed = true;
  if (selection) list.selection = selection.config;
  const rowProps = props.horizontal ? { style: rowStyles.horizontal } : {};
  const renderRow = (item: T, index: number): ReactNode => {
    let key = props.source.keyAt(index);
    const size = keys.size;
    keys.add(key);
    if (keys.size === size) {
      if (process.env.NODE_ENV !== "production")
        throw new Error(`List keyExtractor returned duplicate key: ${key}`);
      key = uniqueKey(keys, key, index);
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
        ...(props.onRowAction ? { rowIndex: index } : {}),
        ...props.getItemAccessibility?.(item, index),
        ...props.getRowProps?.(item, index),
        key,
      },
      props.renderItem({
        item,
        index,
        get selected() {
          return selection?.selected(index) ?? false;
        },
      }),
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
      onAtEndChange: props.onAtEndChange,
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
      accessibilityLabel: props.accessibilityLabel,
      scroll: "none",
      style: props.style,
      hidden: props.hidden,
      ...(rowsState ? { rows: rowsState } : {}),
      ...(onListRange ? { onListRange } : {}),
      ...(onListDisclosure ? { onListDisclosure } : {}),
      ...(selection
        ? {
            ...(props.popup
              ? { anchor: props.popup.token }
              : { focusable: true }),
            onListSelectionChange: selection.receive,
            ...(selection.request
              ? { listSelectionRequest: selection.request }
              : {}),
            // A popup's list never has the focus, so no key comes to it.
            ...(props.onRowAction
              ? {
                  onListRowAction: selection.action,
                  onKeyDown: selection.keyDown,
                }
              : {}),
          }
        : {}),
    },
    // React gives each new row of a mounted parent its own placement; unpatched, each
    // placement walks every later new row (n²/2 steps for n rows, RECONCILER-PATCH).
    // Rows that arrive in a new keyed Fragment are placed together, in one walk. The
    // Fragment is present exactly when there are rows, so only a list with no rows
    // mounts it.
    rows.length === 0 ? null : createElement(Fragment, { key: "rows" }, rows),
  );
}

/** What a selectable list adds to its declaration in one render. */
interface SelectionBinding {
  config: SelectionConfig;
  /** This commit's `set_list_selection`, if JS owes native one. */
  request: ListSelectionRequest | undefined;
  /** Whether a row is selected in this render's mirror; reading it subscribes. */
  selected(index: number): boolean;
  receive(event: SelectionChange): void;
  action(index: number): void;
  /** Enter on the list itself acts on the cursor's row. */
  keyDown(event: KeyEvent): void;
}

/** The latest native snapshot JS observed, in the committed row space. */
interface SelectionMirror {
  value: RangeSelection;
  revision: number;
}

interface CommittedSelection {
  mode: "single" | "multiple";
  rowsRevision: number;
  space: RowSpace;
  /** Selection revision of the last request sent this epoch, or null. */
  requested: number | null;
  /** Selection revision of the last request a native intent asked for, or null. */
  intended: number | null;
}

/** Moves a mirror into a later row space as native remaps it; revision unchanged. */
function advanceMirror(
  mirror: SelectionMirror,
  owner: object,
  space: RowSpace,
  revision: number,
  splices: readonly ListSplice[],
): SelectionMirror {
  const value = mirror.value;
  if (value.rowsRevision === revision) return mirror;
  return {
    revision: mirror.revision,
    value: new RangeSelection(
      owner,
      space,
      revision,
      // Native alone knows aggregate pressure; its next rows-revision snapshot
      // corrects any extra extension beyond this deterministic per-list remap.
      remapRanges(value.ranges, splices, MAX_SELECTION_RANGES),
      remapRow(value.anchorRow, splices),
      remapRow(value.cursorRow, splices),
    ),
  };
}

const renewSelection = (_: object) => ({});

/**
 * Native-owned selection with a controlled override. JS keeps the latest snapshot it
 * observed (never a predicted one), moved through each of its own row edits exactly
 * as native remaps it. A controlled `selection` that differs is requested once per
 * observed revision; `defaultSelection` once, against revision 0, when a selection
 * epoch (mount or mode change) starts. Snapshots of another row space are skipped:
 * native follows every row edit with one in the new space.
 */
function useListSelection<T>(
  props: IndexedListProps<T>,
  active: boolean,
  rowsRevision: number,
  splices: readonly ListSplice[],
): SelectionBinding | undefined {
  const [owner] = useState(() => ({}));
  const [, rerender] = useReducer(renewSelection, {});
  const committed = useRef<CommittedSelection | null>(null);
  const mirror = useRef<SelectionMirror | null>(null);
  const subscribed = useRef(false);
  const mode = active ? props.selectionMode : undefined;
  const { source, rowMetadata, selectionKeyAt } = props;
  // Array sources wrap the data anew each render. Cache within this list owner,
  // retaining reuse only while the data and the complete key space stay equal.
  const keyFunction = props.arrayKeyExtractor ?? source.keyAt;
  // biome-ignore lint/correctness/useExhaustiveDependencies: Empty caches must renew when any part of the key space changes.
  const keyIndex = useMemo<KeyIndex>(
    () => ({}),
    [source.snapshot, keyFunction, selectionKeyAt, rowMetadata, source.count],
  );
  // One row space per committed data version; its key index is built on demand.
  const selectable = mode !== undefined;
  const space = useMemo(
    () =>
      new RowSpace(
        source.count,
        selectable ? rowMetadata : undefined,
        (index) =>
          selectionKeyAt ? selectionKeyAt(source, index) : source.keyAt(index),
        keyIndex,
        // Only a source's own row keys are selection keys it can look up.
        selectionKeyAt || !source.rankOf
          ? undefined
          : (key) => source.rankOf?.(key),
      ),
    [selectable, source, rowMetadata, selectionKeyAt, keyIndex],
  );
  const previous = committed.current;
  const fresh = previous === null || previous.mode !== mode;
  const observed = fresh ? null : mirror.current;
  const base =
    mode === undefined
      ? undefined
      : observed === null
        ? {
            revision: 0,
            value: new RangeSelection(
              owner,
              space,
              rowsRevision,
              [],
              null,
              null,
            ),
          }
        : advanceMirror(observed, owner, space, rowsRevision, splices);
  let request: ListSelectionRequest | undefined;
  const value = props.selection ?? (fresh ? props.defaultSelection : undefined);
  // The value onSelectionChange gave, passed straight back, is the native state.
  if (
    mode !== undefined &&
    base !== undefined &&
    value !== undefined &&
    value !== base.value
  ) {
    const current: DesiredSelection = {
      ranges: space.cover(base.value.ranges),
      anchor: base.value.anchorRow,
      cursor: base.value.cursorRow,
    };
    const desired = resolveSelection(
      value,
      space,
      owner,
      rowsRevision,
      current,
      mode,
    );
    if (
      !sameSelection(desired, current, Array.isArray(value)) &&
      (fresh || previous?.requested !== base.revision)
    )
      request = {
        expected_revision: base.revision,
        ranges: desired.ranges,
        ...(desired.anchor === null ? {} : { anchor: desired.anchor }),
        ...(desired.cursor === null ? {} : { cursor: desired.cursor }),
      };
  }
  // A native intent replaces this commit's controlled request: it answers newer
  // user input, and the reply reaches onSelectionChange so a controlled owner can
  // accept it (or reassert its value after the reply).
  const intent = fresh ? undefined : props.selectionIntent;
  let intended = false;
  if (mode !== undefined && base !== undefined && intent !== undefined) {
    const removed =
      observed !== null &&
      observed.value.cursorRow !== null &&
      base.value.cursorRow === null;
    if (!intent.whenCursorRemoved || removed) {
      const row = intent.row;
      const survivors = base.value.ranges;
      const ranges =
        mode === "multiple" && intent.whenCursorRemoved
          ? inRanges(survivors, row)
            ? survivors
            : space.cover(
                [...survivors, { start: row, count: 1 }].sort(
                  (left, right) => left.start - right.start,
                ),
              )
          : [{ start: row, count: 1 }];
      const desired = { ranges, anchor: row, cursor: row };
      if (
        !sameSelection(
          desired,
          {
            ranges: space.cover(survivors),
            anchor: base.value.anchorRow,
            cursor: base.value.cursorRow,
          },
          false,
        )
      ) {
        intended = true;
        request = {
          expected_revision: base.revision,
          ranges,
          anchor: row,
          cursor: row,
        };
      }
    }
  }
  useInsertionEffect(() => {
    if (mode === undefined || base === undefined) {
      committed.current = null;
      mirror.current = null;
      return;
    }
    committed.current = {
      mode,
      rowsRevision,
      space,
      requested: request
        ? request.expected_revision
        : fresh
          ? null
          : (previous?.requested ?? null),
      intended: intended
        ? base.revision
        : request || fresh
          ? null
          : (previous?.intended ?? null),
    };
    // A snapshot received after this render was computed is newer than `base`.
    const latest = mirror.current;
    mirror.current =
      fresh || latest === null || latest === observed
        ? base
        : advanceMirror(latest, owner, space, rowsRevision, splices);
  });
  if (mode === undefined || base === undefined) return undefined;
  const controlled = props.selection !== undefined;
  const action = (index: number) => {
    if (index < props.source.count && space.isItem(index))
      props.onRowAction?.({ item: props.source.itemAt(index), index });
  };
  return {
    config: {
      mode,
      ...(props.allowsEmptySelection === false ? { allow_empty: false } : {}),
      ...(props.selectionHighlight === "none" ? { highlight: "none" } : {}),
    },
    request,
    selected(index) {
      subscribed.current = true;
      return base.value.selects(index);
    },
    receive(event) {
      const state = committed.current;
      const latest = mirror.current;
      if (
        state === null ||
        latest === null ||
        event.rows_revision !== state.rowsRevision ||
        event.revision < latest.revision
      )
        return;
      const next = new RangeSelection(
        owner,
        state.space,
        event.rows_revision,
        event.ranges,
        event.anchor,
        event.cursor,
      );
      const advanced = event.revision > latest.revision;
      const changed =
        advanced ||
        !sameSelection(
          {
            ranges: next.ranges,
            anchor: next.anchorRow,
            cursor: next.cursorRow,
          },
          {
            ranges: latest.value.ranges,
            anchor: latest.value.anchorRow,
            cursor: latest.value.cursorRow,
          },
          false,
        );
      mirror.current = { value: next, revision: event.revision };
      // The reply to an intent's request is the native answer to user input.
      const answersIntent = state.intended === latest.revision;
      try {
        if (advanced && (!event.sync || answersIntent))
          props.onSelectionChange?.(next);
      } finally {
        // A controlled list re-renders to reassert `selection` even when the
        // application rejected the change; it joins the handler's own commit.
        if (changed && (controlled || subscribed.current)) rerender();
      }
    },
    action,
    keyDown({ key, modifiers, repeat }) {
      // Every selection snapshot native posted before the key has arrived before it.
      const row = mirror.current?.value.cursorRow;
      if (
        key === "enter" &&
        !repeat &&
        typeof row === "number" &&
        !Object.values(modifiers).includes(true)
      )
        action(row);
    },
  };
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
  const initialWindow = (count: number): ListWindow => {
    const first =
      props.initialScrollIndex ??
      (props.stickToEnd ? Math.max(0, count - initialNumToRender) : 0);
    return {
      start: count === 0 ? 0 : first,
      end: Math.min(count, first + initialNumToRender),
      focus: null,
    };
  };
  const [requested, setRequested] = useState(() => ({
    revision: 0,
    window: initialWindow(props.source.count),
  }));
  const previous = committed.current;
  const splices = rowSplices(previous, props);
  // Requests name a committed revision. After an order edit, use the mapped
  // committed window until another request replaces it, without a second commit.
  const baseline =
    previous !== null && requested.revision !== previous.revision
      ? previous.window
      : requested.window;
  // A list that held no rows has no window to map: data that arrives later (the usual
  // load-then-show pattern) mounts the initial reservoir, as on a first mount, instead
  // of nothing until native's first request. An edit that empties part of the window
  // (a sort, a reload, a filter) refills it where native's viewport lands, so this
  // commit's one batch mounts the rows native draws next.
  const window =
    previous === null
      ? baseline
      : previous.source.count === 0
        ? initialWindow(props.source.count)
        : mapFilledWindow(baseline, splices, {
            previous: previous.source.count,
            next: props.source.count,
            outline: props.outline === true,
            atEnd: props.stickToEnd ? initialNumToRender : undefined,
          });
  const revision = (previous?.revision ?? 0) + (splices.length > 0 ? 1 : 0);
  const selection = useListSelection(props, true, revision, splices);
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
  return renderList(props, {
    windowed: true,
    rows: {
      count: props.source.count,
      revision,
      runs: listWindowRuns(window, stickyPin),
      splices,
    },
    selection,
    scrollMailbox: props.scrollMailbox,
    onListDisclosure: disclosureReceiver(committed, props.onDisclosure),
    onListRange: (request) => {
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
  });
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
  const plain = usePlainRowSpace(props);
  const initialConsumed = useRef(false);
  const revealed = useRef<PopupList | undefined>(undefined);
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
      plain,
    ),
    props.onReorder
      ? createElement("View", {
          key: announcementKey,
          accessibilityLiveRegion: "polite",
          accessibilityValue: { text: announcement },
          // Out of the flow: a box of no size would still take one gap of the parent's.
          style: { position: "absolute" },
        })
      : null,
    createElement(ScrollCommands, {
      mailbox,
      count: props.source.count,
      initial: () => {
        const popup = props.popup;
        // The list re-renders itself with the same declaration, which reveals once.
        if (popup?.reveal !== undefined && revealed.current !== popup) {
          revealed.current = popup;
          return { index: popup.reveal, view_position: 0, view_offset: 0 };
        }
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
