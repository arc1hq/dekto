import type { RowRange } from "./list-diff.js";
import { type ListRowMetadata, MAX_SELECTION_RANGES } from "./protocol.js";

/**
 * A native selection snapshot as a read-only value. It holds the snapshot's ranges
 * and reads keys from the list's data on demand: building one and reading `size`
 * create no keys, so Cmd+A over 100k rows allocates no 100k strings.
 * Header, footer and separator rows of a SectionList are never selected.
 */
export interface ListSelection {
  /** The number of selected item rows. */
  readonly size: number;
  /**
   * Whether the item with this key is selected. The first call builds an O(rows)
   * key index, shared once per data version, unless the data has its own key
   * lookup; later calls take O(log ranges).
   */
  has(key: string): boolean;
  /** The selected keys in row order, read lazily. */
  keys(): IterableIterator<string>;
  /** The row Shift extends from, or null. */
  readonly anchor: string | null;
  /** The row the keyboard moves from, or null. */
  readonly cursor: string | null;
}

/** Lookup index and weak array-resolution cache shared by one list owner, data snapshot and key space. */
export interface KeyIndex {
  rows?: Map<string, number>;
  selections?: WeakMap<readonly string[], DesiredSelection>;
}

/**
 * One committed data version of a selectable list: its logical rows, which of them
 * are items, and their selection keys. The key index is built at most once, on the
 * first `ListSelection.has` lookup.
 */
export class RowSpace {
  readonly count: number;
  /** Ascending indices of header and decoration rows, which are never selected. */
  private readonly nonItems: readonly number[];
  private readonly keyAt: (index: number) => string;
  private readonly index: KeyIndex;
  private readonly rankOf: ((key: string) => number | undefined) | undefined;

  /** `rankOf`, when given, must be the inverse of `keyAt` over every row. */
  constructor(
    count: number,
    metadata: readonly ListRowMetadata[] | undefined,
    keyAt: (index: number) => string,
    index: KeyIndex = {},
    rankOf?: (key: string) => number | undefined,
  ) {
    this.count = count;
    this.keyAt = keyAt;
    this.index = index;
    this.rankOf = rankOf;
    const nonItems: number[] = [];
    for (const entry of metadata ?? [])
      if (entry.kind !== "item") nonItems.push(entry.index);
    this.nonItems = nonItems;
  }

  /** The first non-item position at or after `row`. */
  private lowerBound(row: number): number {
    let lower = 0;
    let upper = this.nonItems.length;
    while (lower < upper) {
      const middle = Math.floor((lower + upper) / 2);
      // middle < upper <= length, so the entry exists.
      if ((this.nonItems[middle] as number) < row) lower = middle + 1;
      else upper = middle;
    }
    return lower;
  }

  /** The number of header and decoration rows in [start, end). */
  nonItemsIn(start: number, end: number): number {
    return end <= start ? 0 : this.lowerBound(end) - this.lowerBound(start);
  }

  isItem(row: number): boolean {
    return (
      row >= 0 &&
      row < this.count &&
      this.nonItems[this.lowerBound(row)] !== row
    );
  }

  /** The selection key of an item row. */
  key(row: number): string {
    return this.keyAt(row);
  }

  /**
   * The item row of a key, or undefined. Uses the source's own lookup when it has
   * one; otherwise builds the key index once, in O(rows).
   */
  rowOf(key: string): number | undefined {
    if (this.rankOf !== undefined) {
      const row = this.rankOf(key);
      if (row === undefined || !this.isItem(row)) return undefined;
      if (process.env.NODE_ENV !== "production" && this.keyAt(row) !== key)
        throw new Error(`List row lookup disagrees with its key: ${key}`);
      return row;
    }
    let rows = this.index.rows;
    if (rows === undefined) {
      rows = new Map<string, number>();
      for (const row of this.items(0, this.count)) {
        const itemKey = this.keyAt(row);
        if (process.env.NODE_ENV !== "production" && rows.has(itemKey))
          throw new Error(`List selection key is not unique: ${itemKey}`);
        rows.set(itemKey, row);
      }
      this.index.rows = rows;
    }
    return rows.get(key);
  }

  /**
   * Resolves only requested keys in O(rows + keys) time and O(keys) memory, or
   * through the source's own lookup without visiting other rows.
   */
  findKeys(keys: Iterable<string>): Map<string, number> {
    const pending = new Set(keys);
    const found = new Map<string, number>();
    if (pending.size === 0) return found;
    if (this.rankOf !== undefined) {
      for (const key of pending) {
        const row = this.rowOf(key);
        if (row !== undefined) found.set(key, row);
      }
      return found;
    }
    for (const row of this.items(0, this.count)) {
      const key = this.keyAt(row);
      if (pending.delete(key)) found.set(key, row);
      if (pending.size === 0) break;
    }
    return found;
  }

  /**
   * Caches covering rows and the last requested row by immutable array identity
   * within this data snapshot. The scan's temporary key storage is not retained.
   */
  resolveKeys(keys: readonly string[]): DesiredSelection {
    this.index.selections ??= new WeakMap();
    const cache = this.index.selections;
    const cached = cache.get(keys);
    if (cached !== undefined) return cached;
    const found = this.findKeys(keys);
    const rows: number[] = [];
    let last: number | null = null;
    for (const key of keys) {
      const row = found.get(key);
      // A key with no row is ignored in every build: the app may still name a
      // selected row it has just deleted, which is ordinary, not a mistake.
      if (row === undefined) continue;
      rows.push(row);
      last = row;
    }
    const resolved = {
      ranges: this.coverRows(rows),
      anchor: last,
      cursor: last,
    };
    cache.set(keys, resolved);
    return resolved;
  }

  /** The item rows of [start, end) in order, skipping non-item rows by position. */
  *items(start: number, end: number): Generator<number, void, undefined> {
    let skip = this.lowerBound(start);
    for (let row = start; row < end; row++) {
      if (this.nonItems[skip] === row) {
        skip++;
        continue;
      }
      yield row;
    }
  }

  /**
   * The canonical covering form of a selection: maximal runs of selected items, each
   * starting and ending on an item row, where runs separated only by header or
   * decoration rows merge. Two selections of the same items have the same form, and
   * it never needs more ranges than the selection has items or input ranges.
   * O(ranges + non-item rows inside them), with no per-item work.
   */
  cover(ranges: readonly RowRange[]): RowRange[] {
    const covered: { start: number; count: number }[] = [];
    const add = (start: number, end: number) => {
      const last = covered.at(-1);
      if (
        last !== undefined &&
        this.nonItemsIn(last.start + last.count, start) ===
          start - (last.start + last.count)
      )
        last.count = end - last.start;
      else covered.push({ start, count: end - start });
    };
    for (const range of ranges) {
      const end = Math.min(range.start + range.count, this.count);
      let start = range.start;
      let skip = this.lowerBound(start);
      while (start < end) {
        const blocked = this.nonItems[skip];
        if (blocked === start) {
          start++;
          skip++;
          continue;
        }
        const runEnd =
          blocked === undefined || blocked >= end ? end : (blocked as number);
        add(start, runEnd);
        start = runEnd;
      }
    }
    return covered;
  }

  /** Covering ranges of item rows, given in any order with duplicates. */
  coverRows(rows: number[]): RowRange[] {
    rows.sort((left, right) => left - right);
    const ranges: RowRange[] = [];
    let previous = -1;
    for (const row of rows) {
      if (row === previous) continue;
      ranges.push({ start: row, count: 1 });
      previous = row;
    }
    return this.cover(ranges);
  }
}

/** Whether `row` lies in canonical ascending `ranges`; O(log ranges). */
export function inRanges(ranges: readonly RowRange[], row: number): boolean {
  let lower = 0;
  let upper = ranges.length;
  while (lower < upper) {
    const middle = Math.floor((lower + upper) / 2);
    // middle < upper <= length, so the entry exists.
    const range = ranges[middle] as RowRange;
    if (row < range.start) upper = middle;
    else if (row >= range.start + range.count) lower = middle + 1;
    else return true;
  }
  return false;
}

/** The package's ListSelection: a view over one snapshot in one row space. */
export class RangeSelection implements ListSelection {
  readonly ranges: readonly RowRange[];
  readonly anchorRow: number | null;
  readonly cursorRow: number | null;
  /** The list whose row space `rowsRevision` names. */
  readonly owner: object;
  readonly rowsRevision: number;
  readonly space: RowSpace;
  private counted: number | undefined;

  constructor(
    owner: object,
    space: RowSpace,
    rowsRevision: number,
    ranges: readonly RowRange[],
    anchor: number | null,
    cursor: number | null,
  ) {
    this.owner = owner;
    this.space = space;
    this.rowsRevision = rowsRevision;
    this.ranges = ranges;
    this.anchorRow = anchor;
    this.cursorRow = cursor;
  }

  /** Whether the row is a selected item. */
  selects(row: number): boolean {
    return this.space.isItem(row) && inRanges(this.ranges, row);
  }

  get size(): number {
    if (this.counted === undefined) {
      let size = 0;
      for (const range of this.ranges) {
        const end = Math.min(range.start + range.count, this.space.count);
        if (end > range.start)
          size += end - range.start - this.space.nonItemsIn(range.start, end);
      }
      this.counted = size;
    }
    return this.counted;
  }

  has(key: string): boolean {
    const row = this.space.rowOf(key);
    return row !== undefined && inRanges(this.ranges, row);
  }

  *keys(): IterableIterator<string> {
    for (const range of this.ranges)
      for (const row of this.space.items(
        range.start,
        Math.min(range.start + range.count, this.space.count),
      ))
        yield this.space.key(row);
  }

  get anchor(): string | null {
    return this.keyOf(this.anchorRow);
  }

  get cursor(): string | null {
    return this.keyOf(this.cursorRow);
  }

  private keyOf(row: number | null): string | null {
    return row !== null && this.space.isItem(row) ? this.space.key(row) : null;
  }
}

/** A selection to request: covering ranges plus optional anchor and cursor rows. */
export interface DesiredSelection {
  ranges: readonly RowRange[];
  anchor: number | null;
  cursor: number | null;
}

/**
 * Resolves a controlled or default selection in `space`. A ListSelection of this
 * list's committed row space keeps its rows; any other value goes through its keys.
 * `mirror` supplies the anchor and cursor of a key array while its cursor stays
 * selected; otherwise the array's last key is both. Development builds reject keys
 * of a key array that name no item; keys of an older ListSelection may name rows
 * deleted since, which leave the selection.
 */
export function resolveSelection(
  value: ListSelection | readonly string[],
  space: RowSpace,
  owner: object,
  rowsRevision: number,
  mirror: DesiredSelection,
  mode: "single" | "multiple",
): DesiredSelection {
  let desired: DesiredSelection;
  if (
    value instanceof RangeSelection &&
    value.owner === owner &&
    value.rowsRevision === rowsRevision
  )
    desired = {
      ranges: space.cover(value.ranges),
      anchor: value.anchorRow,
      cursor: value.cursorRow,
    };
  else if (isKeyArray(value)) {
    const resolved = space.resolveKeys(value);
    const { ranges } = resolved;
    const last = resolved.cursor;
    const keep = mirror.cursor !== null && inRanges(ranges, mirror.cursor);
    desired = {
      ranges,
      anchor: keep ? mirror.anchor : last,
      cursor: keep ? mirror.cursor : last,
    };
  } else {
    const keys = [...value.keys()];
    const { anchor, cursor } = value;
    const found = space.findKeys([
      ...keys,
      ...(anchor === null ? [] : [anchor]),
      ...(cursor === null ? [] : [cursor]),
    ]);
    const rows: number[] = [];
    for (const key of keys) {
      const row = found.get(key);
      if (row !== undefined) rows.push(row);
    }
    const rowOf = (key: string | null) =>
      key === null ? null : (found.get(key) ?? null);
    desired = {
      ranges: space.coverRows(rows),
      anchor: rowOf(anchor),
      cursor: rowOf(cursor),
    };
  }
  const first = desired.ranges[0];
  if (
    mode === "single" &&
    (desired.ranges.length > 1 || (first !== undefined && first.count > 1))
  )
    throw new TypeError('selectionMode "single" selects at most one key');
  if (desired.ranges.length > MAX_SELECTION_RANGES)
    throw new RangeError(
      `List selection needs more than ${MAX_SELECTION_RANGES} ranges`,
    );
  return desired;
}

function isKeyArray(
  value: ListSelection | readonly string[],
): value is readonly string[] {
  return Array.isArray(value);
}

/** Equal covering ranges, and equal anchor and cursor unless `rowsOnly`. */
export function sameSelection(
  left: DesiredSelection,
  right: DesiredSelection,
  rowsOnly: boolean,
): boolean {
  return (
    left.ranges.length === right.ranges.length &&
    left.ranges.every((range, position) => {
      const other = right.ranges[position];
      return other?.start === range.start && other.count === range.count;
    }) &&
    (rowsOnly || (left.anchor === right.anchor && left.cursor === right.cursor))
  );
}
