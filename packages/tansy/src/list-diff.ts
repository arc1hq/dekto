import { MAX_REQUEST_ROWS } from "./protocol.js";

/** A nonempty edit in ascending final coordinates; inserted rows come from next. */
export interface ListSplice {
  readonly at: number;
  readonly remove: number;
  readonly insert: number;
}

/** A half-open mounted reservoir and an optional logical row pinned for focus. */
export interface ListWindow {
  readonly start: number;
  readonly end: number;
  readonly focus: number | null;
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

function checkKeys<T>(
  items: readonly T[],
  start: number,
  end: number,
  keyOf: (item: T, index: number) => string,
): void {
  const keys = new Set<string>();
  for (let index = start; index < end; index++) {
    const key = keyOf(indexed(items, index), index);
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
  let start = 0;
  let previousEnd = previous.length;
  let nextEnd = next.length;
  while (
    start < previousEnd &&
    start < nextEnd &&
    previous[start] === next[start]
  )
    start++;
  while (
    previousEnd > start &&
    nextEnd > start &&
    previous[previousEnd - 1] === next[nextEnd - 1]
  ) {
    previousEnd--;
    nextEnd--;
  }

  if (process.env.NODE_ENV !== "production") {
    checkKeys(previous, start, previousEnd, keyOf);
    checkKeys(next, start, nextEnd, keyOf);
  }
  while (
    start < previousEnd &&
    start < nextEnd &&
    keyOf(indexed(previous, start), start) ===
      keyOf(indexed(next, start), start)
  )
    start++;
  while (
    previousEnd > start &&
    nextEnd > start &&
    keyOf(indexed(previous, previousEnd - 1), previousEnd - 1) ===
      keyOf(indexed(next, nextEnd - 1), nextEnd - 1)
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
    previousIndices.set(keyOf(indexed(previous, index), index), index);

  // The smallest old-index tail for each length leaves maximum room to extend it.
  const tails: Survivor[] = [];
  for (let nextIndex = start; nextIndex < nextEnd; nextIndex++) {
    const previousIndex = previousIndices.get(
      keyOf(indexed(next, nextIndex), nextIndex),
    );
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
 * Focus follows its surviving row, or becomes null on removal (including a move).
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
  const bound = Math.max(end - start, MAX_REQUEST_ROWS);
  for (const { at, remove, insert } of splices) {
    const removedEnd = at + remove;
    const delta = insert - remove;
    // The start has right affinity and the end left affinity at a pure insertion.
    start =
      start >= removedEnd ? start + delta : start >= at ? at + insert : start;
    end = end > at ? (end >= removedEnd ? end + delta : at) : end;
    end = Math.max(start, end);
    if (focus !== null && focus >= at)
      focus = focus < removedEnd ? null : focus + delta;
  }
  return { start, end: Math.min(end, start + bound), focus };
}
