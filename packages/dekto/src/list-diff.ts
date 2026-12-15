import { MAX_REQUEST_ROWS, MAX_SELECTION_RANGES } from "./protocol.js";

/** A nonempty edit in ascending final coordinates; inserted rows come from next. */
export interface ListSplice {
  readonly at: number;
  readonly remove: number;
  readonly insert: number;
}

/** A half-open reservoir with focus and drag pins; an omitted drag pin means none. */
export interface ListWindow {
  readonly start: number;
  readonly end: number;
  readonly focus: number | null;
  readonly drag?: number | null;
}

/** Private row access; cursors support monotonic walks without per-row allocation. */
export interface RowReader {
  keyAt(index: number): string;
  identityAt(index: number): unknown;
  /** Optional namespace prevents raw identities in different sections from aliasing. */
  identityScopeAt?(index: number): unknown;
}

/** Internal immutable snapshot, never exported from the package entry point. */
export interface RowSource<T> extends RowReader {
  readonly count: number;
  /** Equal tokens guarantee the same order, allowing range-only renders to skip diffing. */
  readonly snapshot: unknown;
  itemAt(index: number): T;
  /** Array List preserves its legacy use of the current extractor on both snapshots. */
  withKeyExtractor?(keyOf: (item: T, index: number) => string): RowSource<T>;
  /** Starts an independent monotonic reader; an empty walk never reads its start. */
  cursor(start: number): RowReader;
  /** Indexed sources map a row key to its rank without an O(rows) key map. */
  rankOf?(key: string): number | undefined;
}

// Exact edits recorded by trusted private sources (only outline-source.ts) and keyed
// by snapshot. An edit names its parent by a token, never the parent itself, so a
// chain of edits retains no history. Nothing on the package entry point writes here.
const tokens = new WeakMap<object, object>();
const knownEdits = new WeakMap<
  object,
  { from: object; splices: readonly ListSplice[] }
>();

function tokenOf(snapshot: unknown): object | undefined {
  return typeof snapshot === "object" && snapshot !== null
    ? tokens.get(snapshot)
    : undefined;
}

/** Records that `next` is exactly `previous` after valid ascending `splices`. */
export function recordKnownEdit(
  previous: object,
  next: object,
  splices: readonly ListSplice[],
): void {
  let token = tokens.get(previous);
  if (token === undefined) {
    token = {};
    tokens.set(previous, token);
  }
  knownEdits.set(next, { from: token, splices });
}

/**
 * The recorded splices when `next` was derived directly from `previous`. Any other
 * pair, including an edit chain whose intermediate snapshot was never diffed,
 * falls back to the general diff, as does a count that the splices do not explain.
 */
function knownSplices(
  previous: RowSource<unknown>,
  next: RowSource<unknown>,
): ListSplice[] | undefined {
  const { snapshot } = next;
  const edit =
    typeof snapshot === "object" && snapshot !== null
      ? knownEdits.get(snapshot)
      : undefined;
  if (edit === undefined || edit.from !== tokenOf(previous.snapshot))
    return undefined;
  let count = previous.count;
  for (const { remove, insert } of edit.splices) count += insert - remove;
  return count === next.count ? [...edit.splices] : undefined;
}

/** Adapts immutable dense arrays without retaining per-item metadata. */
export function arrayRowSource<T>(
  items: readonly T[],
  keyOf: (item: T, index: number) => string,
): RowSource<T> {
  return {
    count: items.length,
    snapshot: items,
    itemAt: (index) => indexed(items, index),
    identityAt: (index) => indexed(items, index),
    keyAt: (index) => keyOf(indexed(items, index), index),
    cursor() {
      return this;
    },
    withKeyExtractor: (currentKeyOf) => arrayRowSource(items, currentKeyOf),
  };
}

interface Survivor {
  previousIndex: number;
  nextIndex: number;
  predecessor: Survivor | undefined;
}

// Every caller establishes an in-bounds index; T itself may include undefined.
function indexed<T>(items: readonly T[], index: number): T {
  return items[index] as T;
}

function checkKeys(
  source: RowSource<unknown>,
  start: number,
  end: number,
): void {
  const keys = new Set<string>();
  if (start === end) return;
  const reader = source.cursor(start);
  for (let index = start; index < end; index++) {
    const key = reader.keyAt(index);
    if (keys.has(key))
      throw new Error(`List keyExtractor returned duplicate key: ${key}`);
    keys.add(key);
  }
}

/**
 * Diffs dense arrays with stable unique string keys (using each array's own indices).
 * Identity edges never call keyOf; equal-key replacements preserve native identity.
 * The middle keeps a longest increasing subsequence, treating moves as remove/insert.
 * Returns at most 256 nonempty ascending final-coordinate splices. Above 8192
 * middle rows or 256 hunks, one coarse middle replacement is returned.
 * Cost is O(N) edge work plus O(m log m) bounded middle work, with no dependencies.
 * Production scratch is bounded by the middle cap. Development additionally uses
 * linear key sets to check duplicates in each identity-trimmed middle, not the edges.
 */
export function diff<T>(
  previous: readonly T[],
  next: readonly T[],
  keyOf: (item: T, index: number) => string,
): ListSplice[] {
  return diffRows(arrayRowSource(previous, keyOf), arrayRowSource(next, keyOf));
}

/**
 * Diffs indexed snapshots with streaming edges and the same bounded LIS middle. A
 * snapshot a trusted source derived directly from `previous` returns its recorded
 * splices in O(splices), reading no rows.
 */
export function diffRows(
  previous: RowSource<unknown>,
  next: RowSource<unknown>,
): ListSplice[] {
  const known = knownSplices(previous, next);
  if (known !== undefined) return known;
  let start = 0;
  let previousEnd = previous.count;
  let nextEnd = next.count;
  let previousReader = previous.cursor(start);
  let nextReader = next.cursor(start);
  while (
    start < previousEnd &&
    start < nextEnd &&
    previousReader.identityScopeAt?.(start) ===
      nextReader.identityScopeAt?.(start) &&
    previousReader.identityAt(start) === nextReader.identityAt(start)
  )
    start++;
  previousReader = previous.cursor(previousEnd - 1);
  nextReader = next.cursor(nextEnd - 1);
  while (
    previousEnd > start &&
    nextEnd > start &&
    previousReader.identityScopeAt?.(previousEnd - 1) ===
      nextReader.identityScopeAt?.(nextEnd - 1) &&
    previousReader.identityAt(previousEnd - 1) ===
      nextReader.identityAt(nextEnd - 1)
  ) {
    previousEnd--;
    nextEnd--;
  }

  if (process.env.NODE_ENV !== "production") {
    checkKeys(previous, start, previousEnd);
    checkKeys(next, start, nextEnd);
  }
  previousReader = previous.cursor(start);
  nextReader = next.cursor(start);
  while (
    start < previousEnd &&
    start < nextEnd &&
    previousReader.keyAt(start) === nextReader.keyAt(start)
  )
    start++;
  previousReader = previous.cursor(previousEnd - 1);
  nextReader = next.cursor(nextEnd - 1);
  while (
    previousEnd > start &&
    nextEnd > start &&
    previousReader.keyAt(previousEnd - 1) === nextReader.keyAt(nextEnd - 1)
  ) {
    previousEnd--;
    nextEnd--;
  }
  if (start === previousEnd && start === nextEnd) return [];
  const coarse = (): ListSplice[] => [
    { at: start, remove: previousEnd - start, insert: nextEnd - start },
  ];
  if (previousEnd + nextEnd - 2 * start > 8192) return coarse();

  const previousIndices = new Map<string, number>();
  for (let index = start; index < previousEnd; index++)
    previousIndices.set(previous.keyAt(index), index);

  // The smallest old-index tail for each length leaves maximum room to extend it.
  const tails: Survivor[] = [];
  for (let nextIndex = start; nextIndex < nextEnd; nextIndex++) {
    const previousIndex = previousIndices.get(next.keyAt(nextIndex));
    if (previousIndex === undefined) continue;
    let lower = 0;
    let upper = tails.length;
    while (lower < upper) {
      const middle = Math.floor((lower + upper) / 2);
      if (indexed(tails, middle).previousIndex < previousIndex)
        lower = middle + 1;
      else upper = middle;
    }
    tails[lower] = {
      previousIndex,
      nextIndex,
      predecessor: lower === 0 ? undefined : indexed(tails, lower - 1),
    };
  }
  const kept: Survivor[] = [];
  let survivor = tails.at(-1);
  while (survivor !== undefined) {
    kept.push(survivor);
    survivor = survivor.predecessor;
  }
  kept.reverse();

  const splices: ListSplice[] = [];
  let previousCursor = start;
  let nextCursor = start;
  // A sentinel closes the trailing hunk without a separate coordinate rule.
  kept.push({
    previousIndex: previousEnd,
    nextIndex: nextEnd,
    predecessor: undefined,
  });
  for (const anchor of kept) {
    const remove = anchor.previousIndex - previousCursor;
    const insert = anchor.nextIndex - nextCursor;
    if (remove > 0 || insert > 0)
      splices.push({ at: nextCursor, remove, insert });
    if (splices.length > 256) return coarse();
    previousCursor = anchor.previousIndex + 1;
    nextCursor = anchor.nextIndex + 1;
  }
  return splices;
}

/**
 * Maps a valid half-open window through valid ascending final-coordinate splices.
 * Insertions at start shift the window; insertions strictly inside expand it, while
 * insertions at end stay outside. Removed starts collapse after inserted rows;
 * removed ends collapse before them. A completely removed window becomes empty.
 * Focus and drag pins follow surviving rows, or become null on removal (including a move).
 * The result is never longer than the larger of the input's length and
 * `MAX_REQUEST_ROWS`; otherwise one large insertion strictly inside would mount
 * every inserted row in a single commit. The bound applies once, after all splices,
 * by cutting the end and keeping the start, so a mapping that already fits it is
 * returned exactly. A focus row cut out of the range stays pinned as its own run.
 * Runs in O(splices), without mutating either input or visiting mounted rows.
 */
export function mapWindow(
  window: ListWindow,
  splices: readonly ListSplice[],
): ListWindow {
  let { start, end, focus } = window;
  let drag = window.drag ?? null;
  const bound = Math.max(end - start, MAX_REQUEST_ROWS);
  for (const { at, remove, insert } of splices) {
    const removedEnd = at + remove;
    const delta = insert - remove;
    // The start has right affinity and the end left affinity at a pure insertion.
    start =
      start >= removedEnd ? start + delta : start >= at ? at + insert : start;
    end = end > at ? (end >= removedEnd ? end + delta : at) : end;
    end = Math.max(start, end);
    if (drag !== null && drag >= at)
      drag = drag < removedEnd ? null : drag + delta;
    if (focus !== null && focus >= at)
      focus = focus < removedEnd ? null : focus + delta;
  }
  return {
    start,
    end: Math.min(end, start + bound),
    focus,
    ...(window.drag === undefined ? {} : { drag }),
  };
}

/** Row counts on each side of an order edit, and how native restores its anchor. */
export interface WindowCounts {
  readonly previous: number;
  readonly next: number;
  /** Native restores an outline's removed anchor to the surviving row before it. */
  readonly outline: boolean;
  /**
   * Set for a list that stays at its end: how many rows more than it holds its window
   * may grow by when it ended at the old last row and the edit puts rows after it.
   */
  readonly atEnd?: number | undefined;
}

/**
 * Maps a window as `mapWindow` does, unless that mapping holds fewer rows than
 * `min(length, MAX_REQUEST_ROWS, next count)`: rows the window mounted were removed
 * or moved out of it (a sort, a reload with new keys, a filter). Then the window
 * keeps that length and moves to where native's anchor restore puts the viewport
 * (see `restoreTop`), clamped into the new count, so the edit's commit mounts the
 * rows native shows next instead of leaving placeholders for a later request.
 * A window starting at row 0 stays there, as an unscrolled native list does. Pins
 * map as in `mapWindow`. Runs in O(splices), visiting no rows.
 *
 * With `counts.atEnd`, a window that held the last row ends at the new last row, so
 * an appended row is mounted by the commit that brings it. It keeps the rows it held
 * unless more than `atEnd` rows came at once; then its first rows go. That is right
 * for a list that is following its end. One whose reader is a little above it shows
 * placeholders until native asks again, as JS cannot tell the two apart.
 */
export function mapFilledWindow(
  window: ListWindow,
  splices: readonly ListSplice[],
  counts: WindowCounts,
): ListWindow {
  const mapped = mapWindow(window, splices);
  const length = Math.min(
    window.end - window.start,
    MAX_REQUEST_ROWS,
    counts.next,
  );
  if (splices.length === 0) return mapped;
  if (counts.atEnd !== undefined && window.end === counts.previous) {
    const held = window.end - window.start;
    const most = Math.max(
      held,
      Math.min(held + counts.atEnd, MAX_REQUEST_ROWS),
    );
    const start = Math.min(mapped.start, counts.next - length);
    return {
      ...mapped,
      start: Math.max(0, start, counts.next - most),
      end: counts.next,
    };
  }
  if (mapped.end - mapped.start >= length) return mapped;
  const top = window.start === 0 ? 0 : restoreTop(window, splices, counts);
  const start = Math.min(Math.max(0, top), counts.next - length);
  return { ...mapped, start, end: start + length };
}

/**
 * The lowest new index native's keyed anchor restore can put at the leading edge
 * when that edge held any old row of `window`. A surviving row keeps its place. A
 * removed (or moved) row falls back as native does: to the nearest survivor after
 * the removed run, keeping that survivor's screen start, else to the one before it
 * (an outline tries the one before first and pins it to the edge); with no
 * survivor at all the list keeps its offset, clamped by the caller. Fixed extents
 * are assumed, so an estimated list may land a few rows off, which native's next
 * request corrects.
 */
function restoreTop(
  window: ListWindow,
  splices: readonly ListSplice[],
  counts: WindowCounts,
): number {
  let lowest = Number.POSITIVE_INFINITY;
  // Survivors from `row` on shift by `shift` until the next removed run.
  let row = window.start;
  let shift = 0;
  const regions = removedRegions(splices);
  let index = 0;
  while (index < regions.length) {
    const first = indexed(regions, index);
    const shiftBefore = shift;
    // Touching regions remove one contiguous run of old rows.
    let last = first;
    while (index + 1 < regions.length && regions[index + 1]?.start === last.end)
      last = indexed(regions, ++index);
    index++;
    shift = last.shift;
    if (last.end <= window.start) continue;
    if (first.start >= window.end) break;
    if (row < first.start) lowest = Math.min(lowest, row + shiftBefore);
    const removed = Math.max(first.start, row);
    if (removed < last.end) {
      const before = first.start > 0;
      const after = last.end < counts.previous;
      let top = window.start;
      if (before && counts.outline) top = first.start - 1 + shiftBefore;
      else if (after) top = removed + shift;
      else if (before) top = removed + shiftBefore;
      lowest = Math.min(lowest, top);
    }
    row = Math.max(row, last.end);
  }
  if (row < window.end) lowest = Math.min(lowest, row + shift);
  return lowest;
}

/** A nonempty half-open run of logical rows, as the selection wire carries it. */
export interface RowRange {
  readonly start: number;
  readonly count: number;
}

/**
 * The original-coordinate rows each splice removes, and the shift of every row after
 * them. Splices are ascending and disjoint in final coordinates, so these regions are
 * ascending in original coordinates too.
 */
function removedRegions(
  splices: readonly ListSplice[],
): { start: number; end: number; shift: number }[] {
  let shift = 0;
  return splices.map(({ at, remove, insert }) => {
    const start = at - shift;
    shift += insert - remove;
    return { start, end: start + remove, shift };
  });
}

/**
 * Maps canonical ranges through valid ascending splices exactly as native remaps a
 * live selection: removed rows leave it, inserted rows are unselected (an insertion
 * inside a range splits it) and ranges a removal makes adjacent merge. The result is
 * canonical. If splitting exceeds the available range budget, bridge rightmost
 * insertion gaps within an original range, preserving every selected survivor.
 * Runs in O(ranges + splices); the budget must accommodate the original ranges.
 */
export function remapRanges(
  ranges: readonly RowRange[],
  splices: readonly ListSplice[],
  rangeBudget = MAX_SELECTION_RANGES,
): RowRange[] {
  const regions = removedRegions(splices);
  const mapped: { start: number; count: number }[] = [];
  const bridges: boolean[] = [];
  let previousSource: RowRange | undefined;
  let next = 0;
  for (const range of ranges) {
    let position = range.start;
    const end = range.start + range.count;
    while (position < end) {
      // A region ending at or before the row has already shifted it.
      while (next < regions.length && (regions[next]?.end ?? 0) <= position)
        next++;
      const region = regions[next];
      if (region !== undefined && region.start <= position) {
        position = Math.min(end, region.end);
        continue;
      }
      const shift = next === 0 ? 0 : (regions[next - 1]?.shift ?? 0);
      const segmentEnd =
        region === undefined ? end : Math.min(end, region.start);
      const last = mapped.at(-1);
      if (last !== undefined && last.start + last.count === position + shift)
        last.count += segmentEnd - position;
      else {
        bridges.push(previousSource === range);
        mapped.push({ start: position + shift, count: segmentEnd - position });
      }
      previousSource = range;
      position = segmentEnd;
    }
  }
  let excess = Math.max(0, mapped.length - rangeBudget);
  for (let index = bridges.length - 1; index >= 0; index--) {
    if (bridges[index] && excess > 0) excess--;
    else bridges[index] = false;
  }
  const bounded: { start: number; count: number }[] = [];
  for (const [index, range] of mapped.entries()) {
    const previous = bounded.at(-1);
    if (previous !== undefined && bridges[index])
      previous.count = range.start + range.count - previous.start;
    else bounded.push(range);
  }
  return bounded;
}

/** Maps one row through splices as `remapRanges` does; a removed row maps to null. */
export function remapRow(
  row: number | null,
  splices: readonly ListSplice[],
): number | null {
  if (row === null) return null;
  let shift = 0;
  for (const region of removedRegions(splices)) {
    if (region.end <= row) shift = region.shift;
    else return region.start <= row ? null : row + shift;
  }
  return row + shift;
}
