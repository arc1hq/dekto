import type { RowReader, RowSource } from "./list-diff.js";

/** Immutable application topology; each object and key occurs exactly once. */
export interface OutlineItem<T> {
  readonly key: string;
  readonly value: T;
  readonly children?: readonly OutlineItem<T>[];
}

/** A validated full-tree entry; positions are independent of visible ranks. */
export interface OutlineEntry<T> {
  readonly key: string;
  readonly value: T;
  readonly parent: string | null;
  readonly level: number;
  readonly position: number;
  readonly subtreeSize: number;
  readonly expandable: boolean;
}

/** A visible row carries native disclosure declarations. */
export interface OutlineRow<T> extends OutlineEntry<T> {
  readonly expanded: boolean;
}

const MAX_ITEMS = 2 ** 24;
const MAX_DEPTH = 4096;
const indexes = new WeakMap<object, OutlineIndex<unknown>>();

/** Validates once per immutable items identity, without recursive input traversal. */
export class OutlineIndex<T> {
  private readonly entries: readonly OutlineEntry<T>[];
  private readonly keys: ReadonlyMap<string, OutlineEntry<T>>;

  private constructor(items: readonly OutlineItem<T>[]) {
    if (!Array.isArray(items))
      throw new TypeError("Outline items must be an array");
    const entries: OutlineEntry<T>[] = [];
    const keys = new Map<string, OutlineEntry<T>>();
    const seen = new WeakSet<object>();
    let declaredCount = items.length;
    if (declaredCount > MAX_ITEMS)
      throw new RangeError("Outline count exceeds 2^24");
    const stack: {
      items: readonly OutlineItem<T>[];
      next: number;
      parent: OutlineEntry<T> | null;
    }[] = [{ items, next: 0, parent: null }];
    while (stack.length > 0) {
      const frame = stack[stack.length - 1] as (typeof stack)[number];
      if (frame.next === frame.items.length) {
        if (frame.parent !== null) {
          // This entry is private until validation finishes; freeze after its boundary is known.
          Object.assign(frame.parent, {
            subtreeSize: entries.length - frame.parent.position,
          });
          Object.freeze(frame.parent);
        }
        stack.pop();
        continue;
      }
      const item = frame.items[frame.next++];
      if (typeof item !== "object" || item === null)
        throw new TypeError("Outline item must be an object");
      if (seen.has(item))
        throw new TypeError("Outline cycle or shared-node alias");
      seen.add(item);
      if (typeof item.key !== "string" || item.key.length === 0)
        throw new TypeError("Outline key must be a nonempty string");
      if (keys.has(item.key))
        throw new TypeError(`Duplicate outline key: ${item.key}`);
      const children = item.children;
      if (children !== undefined && !Array.isArray(children))
        throw new TypeError("Outline children must be an array");
      const level = stack.length;
      if (level > MAX_DEPTH) throw new RangeError("Outline depth exceeds 4096");
      if (children !== undefined && children.length > 0) {
        if (level === MAX_DEPTH)
          throw new RangeError("Outline depth exceeds 4096");
        declaredCount += children.length;
        if (declaredCount > MAX_ITEMS)
          throw new RangeError("Outline count exceeds 2^24");
      }
      const entry: OutlineEntry<T> = {
        key: item.key,
        value: item.value,
        parent: frame.parent?.key ?? null,
        level,
        position: entries.length,
        subtreeSize: 1,
        expandable: children !== undefined && children.length > 0,
      };
      entries.push(entry);
      keys.set(entry.key, entry);
      if (children !== undefined && children.length > 0)
        stack.push({ items: children, next: 0, parent: entry });
      else Object.freeze(entry);
    }
    this.entries = Object.freeze(entries);
    this.keys = keys;
    Object.freeze(this);
  }

  /** Reuses validation for the same immutable input identity. */
  static from<T>(items: readonly OutlineItem<T>[]): OutlineIndex<T> {
    const cached = indexes.get(items);
    if (cached !== undefined) return cached as OutlineIndex<T>;
    const index = new OutlineIndex(items);
    indexes.set(items, index as OutlineIndex<unknown>);
    return index;
  }

  /** Number of full-tree items, including hidden descendants. */
  get count(): number {
    return this.entries.length;
  }

  /** Looks up immutable topology by globally unique key. */
  get(key: string): OutlineEntry<T> | undefined {
    return this.keys.get(key);
  }

  /** Reads a full-tree preorder position, rejecting invalid positions. */
  at(position: number): OutlineEntry<T> {
    const entry = this.entries[position];
    if (entry === undefined) throw new RangeError("Invalid outline position");
    return entry;
  }
}

// Fixed 24-bit positions bound expansion lookup and path copying independently of
// retained hidden expansion keys. No toggle copies an expansion Set.
interface Bits {
  readonly zero: Bits | null;
  readonly one: Bits | null;
}
const PRESENT: Bits = Object.freeze({ zero: null, one: null });
function hasBit(
  root: Bits | null,
  position: number,
  work?: OutlineWork,
): boolean {
  let node = root;
  for (let bit = 23; bit >= 0 && node !== null; bit--) {
    if (work) work.expansionNodes++;
    node = (position & (1 << bit)) === 0 ? node.zero : node.one;
  }
  return node !== null;
}
function setBit(
  root: Bits | null,
  position: number,
  present: boolean,
  bit = 23,
  work?: OutlineWork,
): Bits | null {
  if (work) work.expansionNodes++;
  if (bit < 0) return present ? PRESENT : null;
  const zero = (position & (1 << bit)) === 0;
  const child = setBit(
    zero ? (root?.zero ?? null) : (root?.one ?? null),
    position,
    present,
    bit - 1,
    work,
  );
  const result = {
    zero: zero ? child : (root?.zero ?? null),
    one: zero ? (root?.one ?? null) : child,
  };
  return result.zero === null && result.one === null
    ? null
    : Object.freeze(result);
}

interface Branch<T> {
  readonly row: OutlineRow<T>;
  readonly left: Branch<T> | null;
  readonly right: Branch<T> | null;
  readonly height: number;
  readonly count: number;
}
/**
 * Optional deterministic work instrumentation, never retained in snapshots.
 * Sequence charges are search/split/join/cursor visits plus exposed row materializations;
 * expansion charges count actual trie steps (including update terminals).
 */
export interface OutlineWork {
  sequenceNodes: number;
  expansionNodes: number;
}
type Tree<T> = Branch<T> | null;
function height<T>(tree: Tree<T>): number {
  return tree?.height ?? 0;
}
function count<T>(tree: Tree<T>): number {
  return tree?.count ?? 0;
}
function touch(work?: OutlineWork): void {
  if (work) work.sequenceNodes++;
}
function branch<T>(
  left: Tree<T>,
  row: OutlineRow<T>,
  right: Tree<T>,
): Branch<T> {
  return Object.freeze({
    left,
    row,
    right,
    height: 1 + Math.max(height(left), height(right)),
    count: 1 + count(left) + count(right),
  });
}
function balance<T>(
  left: Tree<T>,
  row: OutlineRow<T>,
  right: Tree<T>,
): Branch<T> {
  if (left !== null && height(left) > height(right) + 1) {
    if (height(left.left) >= height(left.right))
      return branch(left.left, left.row, branch(left.right, row, right));
    const pivot = left.right as Branch<T>;
    return branch(
      branch(left.left, left.row, pivot.left),
      pivot.row,
      branch(pivot.right, row, right),
    );
  }
  if (right !== null && height(right) > height(left) + 1) {
    if (height(right.right) >= height(right.left))
      return branch(branch(left, row, right.left), right.row, right.right);
    const pivot = right.left as Branch<T>;
    return branch(
      branch(left, row, pivot.left),
      pivot.row,
      branch(pivot.right, right.row, right.right),
    );
  }
  return branch(left, row, right);
}
function join<T>(
  left: Tree<T>,
  row: OutlineRow<T>,
  right: Tree<T>,
  work?: OutlineWork,
): Branch<T> {
  touch(work);
  if (left !== null && height(left) > height(right) + 1)
    return balance(left.left, left.row, join(left.right, row, right, work));
  if (right !== null && height(right) > height(left) + 1)
    return balance(join(left, row, right.left, work), right.row, right.right);
  return branch(left, row, right);
}
function split<T>(
  tree: Tree<T>,
  position: number,
  work?: OutlineWork,
): { before: Tree<T>; after: Tree<T> } {
  if (tree === null) return { before: null, after: null };
  touch(work);
  if (position <= tree.row.position) {
    const parts = split(tree.left, position, work);
    return {
      before: parts.before,
      after: join(parts.after, tree.row, tree.right, work),
    };
  }
  const parts = split(tree.right, position, work);
  return {
    before: join(tree.left, tree.row, parts.before, work),
    after: parts.after,
  };
}
function build<T>(
  rows: readonly OutlineRow<T>[],
  start = 0,
  end = rows.length,
): Tree<T> {
  if (start === end) return null;
  const middle = Math.floor((start + end) / 2);
  return branch(
    build(rows, start, middle),
    rows[middle] as OutlineRow<T>,
    build(rows, middle + 1, end),
  );
}
function exposed<T>(
  index: OutlineIndex<T>,
  start: number,
  end: number,
  bits: Bits | null,
  work?: OutlineWork,
): OutlineRow<T>[] {
  const rows: OutlineRow<T>[] = [];
  for (let position = start; position < end; ) {
    const entry = index.at(position);
    const expanded = entry.expandable && hasBit(bits, position, work);
    rows.push(Object.freeze({ ...entry, expanded }));
    touch(work);
    position += expanded ? 1 : entry.subtreeSize;
  }
  return rows;
}

/** One exact edit, in visible coordinates; unchanged operations return null. */
export interface OutlineEdit<T> {
  readonly source: OutlineSource<T>;
  readonly splice: {
    readonly index: number;
    readonly removed: number;
    readonly inserted: number;
  } | null;
}

/** Persistent AVL singleton chunks, sorted by full preorder, with visible subtree counts. */
export class OutlineSource<T> implements RowSource<OutlineRow<T>> {
  private constructor(
    readonly index: OutlineIndex<T>,
    private readonly root: Tree<T>,
    private readonly expanded: Bits | null,
  ) {
    Object.freeze(this);
  }

  /** New external expansion snapshots may take O(N); toggles never revalidate items. */
  static from<T>(
    items: readonly OutlineItem<T>[],
    expandedKeys: Iterable<string> = [],
  ): OutlineSource<T> {
    const index = OutlineIndex.from(items);
    let bits: Bits | null = null;
    for (const key of expandedKeys) {
      const entry = index.get(key);
      if (entry === undefined || !entry.expandable)
        throw new TypeError(`Invalid expanded outline key: ${key}`);
      bits = setBit(bits, entry.position, true);
    }
    return new OutlineSource(
      index,
      build(exposed(index, 0, index.count, bits)),
      bits,
    );
  }

  get count(): number {
    return count(this.root);
  }
  get snapshot(): unknown {
    return this;
  }

  /** O(log V) key-to-visible-rank lookup; hidden and unknown keys return undefined. */
  rankOf(key: string, work?: OutlineWork): number | undefined {
    const entry = this.index.get(key);
    if (entry === undefined) return undefined;
    let tree = this.root;
    let rank = 0;
    while (tree !== null) {
      touch(work);
      if (entry.position === tree.row.position) return rank + count(tree.left);
      if (entry.position < tree.row.position) tree = tree.left;
      else {
        rank += count(tree.left) + 1;
        tree = tree.right;
      }
    }
    return undefined;
  }

  itemAt(index: number): OutlineRow<T> {
    if (!Number.isInteger(index) || index < 0 || index >= this.count)
      throw new RangeError("Invalid outline row");
    let tree = this.root;
    let remaining = index;
    while (tree !== null) {
      const left = count(tree.left);
      if (remaining === left) return tree.row;
      if (remaining < left) tree = tree.left;
      else {
        remaining -= left + 1;
        tree = tree.right;
      }
    }
    throw new Error("Outline sequence invariant");
  }
  keyAt(index: number): string {
    return this.itemAt(index).key;
  }
  identityAt(index: number): unknown {
    return this.itemAt(index);
  }

  /** Independent bidirectional monotonic reader: O(log V + W) for a contiguous walk. */
  cursor(start: number, work?: OutlineWork): RowReader {
    const stack: Branch<T>[] = [];
    let current = -1;
    const read = (index: number): OutlineRow<T> => {
      if (!Number.isInteger(index) || index < 0 || index >= this.count)
        throw new RangeError("Invalid outline row");
      if (index !== current) {
        if (index === current + 1 && stack.length > 0) {
          touch(work);
          const previous = stack.pop() as Branch<T>;
          let next = previous.right;
          if (next !== null) {
            stack.push(previous);
            while (next !== null) {
              touch(work);
              stack.push(next);
              next = next.left;
            }
          } else {
            let child = previous;
            while (
              stack.length > 0 &&
              (stack[stack.length - 1] as Branch<T>).right === child
            ) {
              touch(work);
              child = stack.pop() as Branch<T>;
            }
          }
        } else if (index === current - 1 && stack.length > 0) {
          touch(work);
          const previous = stack.pop() as Branch<T>;
          let next = previous.left;
          if (next !== null) {
            stack.push(previous);
            while (next !== null) {
              touch(work);
              stack.push(next);
              next = next.right;
            }
          } else {
            let child = previous;
            while (
              stack.length > 0 &&
              (stack[stack.length - 1] as Branch<T>).left === child
            ) {
              touch(work);
              child = stack.pop() as Branch<T>;
            }
          }
        } else {
          stack.length = 0;
          let tree = this.root;
          let remaining = index;
          while (tree !== null) {
            touch(work);
            stack.push(tree);
            const left = count(tree.left);
            if (remaining === left) break;
            if (remaining < left) tree = tree.left;
            else {
              remaining -= left + 1;
              tree = tree.right;
            }
          }
        }
        current = index;
      }
      return (stack[stack.length - 1] as Branch<T>).row;
    };
    // RowReader allows an empty walk with an invalid start; initialize on first read.
    void start;
    return { keyAt: (index) => read(index).key, identityAt: read };
  }

  /** Reads retained expansion in constant bounded work, including hidden branches. */
  isExpanded(key: string): boolean {
    const entry = this.index.get(key);
    return entry !== undefined && hasBit(this.expanded, entry.position);
  }

  /** Lazily enumerates retained expansion without scanning unrelated topology. */
  *expandedKeys(): IterableIterator<string> {
    const stack: { node: Bits; bit: number; position: number }[] = [];
    if (this.expanded !== null)
      stack.push({ node: this.expanded, bit: 23, position: 0 });
    while (stack.length > 0) {
      const frame = stack.pop() as (typeof stack)[number];
      if (frame.bit < 0) yield this.index.at(frame.position).key;
      else {
        if (frame.node.one !== null)
          stack.push({
            node: frame.node.one,
            bit: frame.bit - 1,
            position: frame.position + 2 ** frame.bit,
          });
        if (frame.node.zero !== null)
          stack.push({
            node: frame.node.zero,
            bit: frame.bit - 1,
            position: frame.position,
          });
      }
    }
  }

  /** Opens one visible branch, respecting retained descendant expansion state. */
  expand(key: string, work?: OutlineWork): OutlineEdit<T> {
    return this.toggle(key, true, work);
  }
  /** Hides descendants but retains their expansion state for a later reopening. */
  collapse(key: string, work?: OutlineWork): OutlineEdit<T> {
    return this.toggle(key, false, work);
  }

  private toggle(
    key: string,
    expanded: boolean,
    work?: OutlineWork,
  ): OutlineEdit<T> {
    const rank = this.rankOf(key, work);
    if (rank === undefined) return { source: this, splice: null };
    const entry = this.index.get(key) as OutlineEntry<T>;
    if (
      !entry.expandable ||
      hasBit(this.expanded, entry.position, work) === expanded
    )
      return { source: this, splice: null };
    const bits = setBit(this.expanded, entry.position, expanded, 23, work);
    const first = split(this.root, entry.position, work);
    const last = split(first.after, entry.position + entry.subtreeSize, work);
    const rows = expanded
      ? exposed(
          this.index,
          entry.position + 1,
          entry.position + entry.subtreeSize,
          bits,
          work,
        )
      : [];
    const middle = build(rows);
    // Join around the changed row, then append the untouched suffix via its minimum.
    let root = join(
      first.before,
      Object.freeze({ ...entry, expanded }),
      middle,
      work,
    );
    if (last.after !== null) {
      let minimum = last.after;
      while (minimum.left !== null) {
        touch(work);
        minimum = minimum.left;
      }
      const suffix = split(last.after, minimum.row.position + 1, work);
      root = join(root, minimum.row, suffix.after, work);
    }
    return {
      source: new OutlineSource(this.index, root, bits),
      splice: {
        index: rank + 1,
        removed: count(last.before) - 1,
        inserted: rows.length,
      },
    };
  }
}
