import {
  type ReactNode,
  useInsertionEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  IndexedList,
  type ListSelectionProps,
  type SelectionIntent,
} from "./list.js";
import {
  OutlineIndex,
  type OutlineItem,
  type OutlineRow,
  OutlineSource,
} from "./outline-source.js";
import type { Disclosure } from "./protocol.js";
import type { StyleInput, ViewStyle } from "./style.js";

/** What `renderItem` receives for one visible row. */
interface OutlineRenderItemInfo<T> {
  item: T;
  key: string;
  /** One-based depth: roots are level 1. */
  level: number;
  /** Whether the item has children. */
  expandable: boolean;
  expanded: boolean;
  /** Mirrors native, at most one commit late; reading it subscribes the row. */
  readonly selected: boolean;
}

/** What one expansion change reports. */
interface OutlineExpansionChange {
  key: string;
  expanded: boolean;
  /** A recursive change opened or cleared the item's whole subtree. */
  recursive: boolean;
}

/**
 * A vertical, selectable, windowed outline over immutable nested items. Disclosure
 * intents come from native (Left, Right, Option-Left/Right, triangles, accessibility)
 * and are applied here, so expansion waits for JS; scrolling and selection do not.
 */
export interface OutlineListProps<T>
  extends ListSelectionProps<{ item: T; key: string }> {
  /**
   * Immutable topology. Keys are globally unique and stable; absent or empty
   * `children` means a leaf. A new array costs one O(items) validation.
   */
  items: readonly OutlineItem<T>[];
  /**
   * Controlled expansion: keys of expanded items. A key naming a deleted or
   * childless item is ignored (development builds warn once per key) and expands
   * the item again if it later has children. Pass back the set
   * `onExpandedKeysChange` gave to keep a toggle O(log rows + changed rows); any
   * other set rebuilds the rows in O(items). Its presence on mount fixes the mode.
   */
  expandedKeys?: ReadonlySet<string>;
  /**
   * Initial expansion of an uncontrolled list, copied once at mount, so any
   * iterable works. Keys naming no item with children are ignored as in
   * `expandedKeys`; later expansion changes forget them.
   */
  defaultExpandedKeys?: Iterable<string>;
  /**
   * Called once per native disclosure intent that changes expansion, never per
   * descendant. A controlled list changes only when the owner passes `keys` back.
   */
  onExpandedKeysChange?: (
    keys: ReadonlySet<string>,
    change: OutlineExpansionChange,
  ) => void;
  /** Renders the content of one visible row; native draws indentation and triangles. */
  renderItem: (info: OutlineRenderItemInfo<T>) => ReactNode;
  /** Fixed row height in points. */
  itemExtent: number;
  /** Mount only the requested reservoir of rows; defaults to true. Fixed at mount. */
  windowed?: boolean;
  /** Initial mounted row count in windowed mode; defaults to 10. */
  initialNumToRender?: number;
  /** Style of the native list container. */
  style?: StyleInput<ViewStyle>;
  /** Hides the list and its descendants without unmounting them. */
  hidden?: boolean;
  /** Accessible name of the native outline; required. */
  accessibilityLabel: string;
}

/**
 * The expansion of one source, read lazily from its persistent trie, never copied
 * into a Set. A set given back as `expandedKeys` is recognized by identity and
 * reuses its source, so the List diff takes the toggle's recorded splice.
 */
class ExpandedKeys implements ReadonlySet<string> {
  private counted: number | undefined;

  constructor(
    readonly source: OutlineSource<unknown>,
    /** Selects the collapsed item if the collapse removed the native cursor. */
    readonly intent: SelectionIntent | undefined,
  ) {}

  has(key: string): boolean {
    return this.source.isExpanded(key);
  }

  /** O(expanded keys) on first read, then cached. */
  get size(): number {
    if (this.counted === undefined) {
      let total = 0;
      for (const _ of this.source.expandedKeys()) total++;
      this.counted = total;
    }
    return this.counted;
  }

  *keys(): SetIterator<string> {
    yield* this.source.expandedKeys();
  }

  *values(): SetIterator<string> {
    yield* this.source.expandedKeys();
  }

  *entries(): SetIterator<[string, string]> {
    for (const key of this.source.expandedKeys()) yield [key, key];
  }

  forEach(
    callback: (value: string, key: string, set: ReadonlySet<string>) => void,
    thisArg?: unknown,
  ): void {
    for (const key of this.source.expandedKeys())
      callback.call(thisArg, key, key, this);
  }

  *[Symbol.iterator](): SetIterator<string> {
    yield* this.source.expandedKeys();
  }
}

/** A disclosure intent's effect on the committed source. */
type Plan =
  | { kind: "none" }
  | { kind: "select"; key: string }
  | { kind: "toggle"; key: string; expanded: boolean };

/**
 * Resolves one intent against the committed rows (protocol v36): directional
 * commands use the row's structure; explicit ones are idempotent desired states;
 * recursive commands change the subtree and never navigate.
 */
function plan<T>(
  source: OutlineSource<T>,
  index: number,
  event: Disclosure,
): Plan {
  const row = source.itemAt(index);
  switch (event.action) {
    case "expand":
      return { kind: "toggle", key: row.key, expanded: true };
    case "collapse":
      return { kind: "toggle", key: row.key, expanded: false };
    case "right":
      if (!row.expandable) return { kind: "none" };
      if (event.recursive || !row.expanded)
        return { kind: "toggle", key: row.key, expanded: true };
      // An expanded branch's first child is the next visible row.
      return { kind: "select", key: source.keyAt(index + 1) };
    case "left":
      if (event.recursive || (row.expandable && row.expanded))
        return { kind: "toggle", key: row.key, expanded: false };
      return row.parent === null
        ? { kind: "none" }
        : { kind: "select", key: row.parent };
  }
}

/**
 * Builds rows for a set the source does not already hold, in O(items + keys).
 * Keys naming no item with children are left collapsed and passed to `ignored`.
 */
function sourceFor<T>(
  items: readonly OutlineItem<T>[],
  keys: Iterable<string>,
  ignored: ((key: string) => void) | undefined,
): OutlineSource<T> {
  if (
    keys instanceof ExpandedKeys &&
    keys.source.index === OutlineIndex.from(items)
  )
    // The same validated index is the same items array, so the same item type.
    return keys.source as OutlineSource<T>;
  return OutlineSource.from(items, keys, ignored ?? ignore);
}

function ignore(): void {}

/** Development builds report at most this many distinct ignored keys per list. */
const MAX_IGNORED_WARNINGS = 32;

/**
 * Default keys copied at first read, keyed by the iterable: React discards an
 * abandoned mount's state, so a retried mount must find the keys a one-shot
 * iterable already gave, and later changes to the caller's collection are not seen.
 */
const copiedDefaults = /* @__PURE__ */ new WeakMap<object, readonly string[]>();

function defaultKeys(keys: Iterable<string> | undefined): Iterable<string> {
  if (keys === undefined) return NO_KEYS;
  if (typeof keys !== "object" || keys === null)
    throw new TypeError(
      "OutlineList defaultExpandedKeys must be an iterable object such as a Set or array",
    );
  let copy = copiedDefaults.get(keys);
  if (copy === undefined) {
    copy = Array.from(keys);
    copiedDefaults.set(keys, copy);
  }
  return copy;
}

interface CommittedOutline<T> {
  source: OutlineSource<T>;
  navigation: Navigation | null;
}

/** A selection move one intent asked for; a new object is a new request. */
interface Navigation {
  key: string;
}

const NO_KEYS: readonly string[] = [];

/** Renders keyed nested items as one native outline list; exported from the package. */
export function OutlineList<T>(props: OutlineListProps<T>): ReactNode {
  if (typeof props.accessibilityLabel !== "string")
    throw new TypeError("OutlineList requires accessibilityLabel");
  if (
    props.expandedKeys !== undefined &&
    props.defaultExpandedKeys !== undefined
  )
    throw new TypeError(
      "OutlineList takes expandedKeys or defaultExpandedKeys, not both; use expandedKeys with onExpandedKeysChange",
    );
  const [controlled] = useState(props.expandedKeys !== undefined);
  if (controlled !== (props.expandedKeys !== undefined))
    throw new TypeError("OutlineList expansion mode is fixed at mount");
  const [windowed] = useState(props.windowed ?? true);
  if (windowed !== (props.windowed ?? true))
    throw new TypeError("OutlineList windowed is fixed at mount");
  const [own, setOwn] = useState<Iterable<string>>(() =>
    defaultKeys(props.defaultExpandedKeys),
  );
  const [navigation, setNavigation] = useState<Navigation | null>(null);
  const committed = useRef<CommittedOutline<T> | null>(null);
  const warned = useRef<Set<string> | null>(null);
  const keys = props.expandedKeys ?? own;
  // Keys the app named are reported: controlled ones, and defaults at mount. Later
  // uncontrolled keys go stale only because items were deleted, which is not a bug.
  const report =
    process.env.NODE_ENV !== "production" &&
    (controlled || committed.current === null)
      ? (key: unknown) => {
          warned.current ??= new Set();
          const seen = warned.current;
          const text = String(key);
          if (seen.has(text) || seen.size === MAX_IGNORED_WARNINGS) return;
          seen.add(text);
          console.warn(
            `OutlineList: expanded key "${text}" names no item with children and is ignored${seen.size === MAX_IGNORED_WARNINGS ? "; further ignored keys are not reported" : ""}`,
          );
        }
      : undefined;
  // biome-ignore lint/correctness/useExhaustiveDependencies: report only changes whether ignored keys are logged, which needs no rebuild.
  const source = useMemo(
    () => sourceFor(props.items, keys, report),
    [props.items, keys],
  );
  // A navigation is requested in exactly one committed render. A collapse intent
  // may repeat: List applies it only in the render whose splices removed the cursor.
  const pendingNavigation =
    navigation !== null && navigation !== committed.current?.navigation
      ? navigation
      : null;
  const navigationRow =
    pendingNavigation === null
      ? undefined
      : source.rankOf(pendingNavigation.key);
  const selectionIntent: SelectionIntent | undefined =
    navigationRow !== undefined
      ? { row: navigationRow, whenCursorRemoved: false }
      : keys instanceof ExpandedKeys && keys.source === source
        ? keys.intent
        : undefined;
  useInsertionEffect(() => {
    committed.current = { source, navigation };
  });
  const onDisclosure = (event: Disclosure) => {
    const current = committed.current;
    if (current === null) return;
    const action = plan(current.source, event.index, event);
    if (action.kind === "none") return;
    if (action.kind === "select") {
      setNavigation({ key: action.key });
      return;
    }
    const edit = action.expanded
      ? current.source.expand(action.key, { recursive: event.recursive })
      : current.source.collapse(action.key, { recursive: event.recursive });
    if (edit.splice === null) return;
    const rank = action.expanded ? undefined : edit.source.rankOf(action.key);
    const next = new ExpandedKeys(
      edit.source,
      rank === undefined ? undefined : { row: rank, whenCursorRemoved: true },
    );
    if (!controlled) setOwn(next);
    props.onExpandedKeysChange?.(next, {
      key: action.key,
      expanded: action.expanded,
      recursive: event.recursive,
    });
  };
  const { renderItem, onRowAction } = props;
  return IndexedList<OutlineRow<T>>({
    source,
    windowed,
    outline: true,
    itemExtent: props.itemExtent,
    accessibilityLabel: props.accessibilityLabel,
    selectionMode: props.selectionMode ?? "single",
    ...(props.selection === undefined ? {} : { selection: props.selection }),
    ...(props.defaultSelection === undefined
      ? {}
      : { defaultSelection: props.defaultSelection }),
    ...(props.onSelectionChange === undefined
      ? {}
      : { onSelectionChange: props.onSelectionChange }),
    ...(props.allowsEmptySelection === undefined
      ? {}
      : { allowsEmptySelection: props.allowsEmptySelection }),
    ...(props.selectionHighlight === undefined
      ? {}
      : { selectionHighlight: props.selectionHighlight }),
    ...(onRowAction === undefined
      ? {}
      : {
          onRowAction: ({ item }: { item: OutlineRow<T> }) =>
            onRowAction({ item: item.value, key: item.key }),
        }),
    ...(props.initialNumToRender === undefined
      ? {}
      : { initialNumToRender: props.initialNumToRender }),
    ...(props.style === undefined ? {} : { style: props.style }),
    ...(props.hidden === undefined ? {} : { hidden: props.hidden }),
    getRowProps: (row: OutlineRow<T>) => ({
      outlineRow: {
        level: row.level,
        expandable: row.expandable,
        expanded: row.expanded,
      },
    }),
    onDisclosure,
    selectionIntent,
    renderItem: (info) =>
      renderItem({
        item: info.item.value,
        key: info.item.key,
        level: info.item.level,
        expandable: info.item.expandable,
        expanded: info.item.expanded,
        // Forwarded lazily: only rows that read it re-render on selection.
        get selected() {
          return info.selected;
        },
      }),
  });
}
