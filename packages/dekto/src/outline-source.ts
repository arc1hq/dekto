import {
  type ListSplice,
  type RowReader,
  type RowSource,
  recordKnownEdit,
} from "./list-diff.js";
import { MAX_LIST_SPLICES } from "./protocol.js";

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

// A literal, not `2 ** 24`: bundlers keep exponentiation, which defeats tree-shaking.
const MAX_ITEMS = 16_777_216;
const MAX_DEPTH = 4096;
const indexes = new WeakMap<object, OutlineIndex<unknown>>();

/** Validates once per immutable items identity, without recursive input traversal. */
export class OutlineIndex<T> {
  private readonly values: T[] = [];
  private readonly keys: string[] = [];
  private readonly positions = new Map<string, number>();
  private readonly columns: {
    parents: Int32Array;
    levels: Uint16Array;
    sizes: Uint32Array;
  }[] = [];

  private constructor(items: readonly OutlineItem<T>[]) {
    if (!Array.isArray(items))
      throw new TypeError("Outline items must be an array");
    const seen = new WeakSet<object>();
    let declaredCount = items.length;
    if (declaredCount > MAX_ITEMS)
      throw new RangeError("Outline count exceeds 2^24");
    const stack: {
      items: readonly OutlineItem<T>[];
      next: number;
      parent: number;
    }[] = [{ items, next: 0, parent: -1 }];
    while (stack.length > 0) {
      const frame = stack[stack.length - 1] as (typeof stack)[number];
      if (frame.next === frame.items.length) {
        if (frame.parent >= 0)
          this.column(frame.parent).sizes[frame.parent % 4096] =
            this.count - frame.parent;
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
      if (this.positions.has(item.key))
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
      const position = this.count;
      if (position % 4096 === 0)
        this.columns.push({
          parents: new Int32Array(4096),
          levels: new Uint16Array(4096),
          sizes: new Uint32Array(4096),
        });
      this.values.push(item.value);
      this.keys.push(item.key);
      this.positions.set(item.key, position);
      const column = this.column(position);
      column.parents[position % 4096] = frame.parent;
      column.levels[position % 4096] = level;
      column.sizes[position % 4096] = 1;
      if (children !== undefined && children.length > 0)
        stack.push({ items: children, next: 0, parent: position });
    }
    Object.freeze(this.values);
    Object.freeze(this.keys);
    Object.freeze(this.columns);
    Object.freeze(this);
  }

  private column(position: number): (typeof this.columns)[number] {
    // Only validated preorder positions reach this private storage accessor.
    return this.columns[
      Math.floor(position / 4096)
    ] as (typeof this.columns)[number];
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
    return this.keys.length;
  }

  /** Finds a full preorder coordinate without materializing an entry. */
  positionOf(key: string): number | undefined {
    return this.positions.get(key);
  }

  /** Reads a validated preorder subtree boundary without allocating a row. */
  subtreeSizeAt(position: number): number {
    this.check(position);
    return this.column(position).sizes[position % 4096] as number;
  }

  /** Reads a key without allocating a row. */
  keyAt(position: number): string {
    this.check(position);
    return this.keys[position] as string;
  }

  private check(position: number): void {
    if (!Number.isInteger(position) || position < 0 || position >= this.count)
      throw new RangeError("Invalid outline position");
  }

  /** Looks up immutable topology by globally unique key, materialized on demand. */
  get(key: string): OutlineEntry<T> | undefined {
    const position = this.positionOf(key);
    return position === undefined ? undefined : this.at(position);
  }

  /** Materializes one full-tree entry; the packed index retains no entry objects. */
  at(position: number): OutlineEntry<T> {
    this.check(position);
    const column = this.column(position);
    const parent = column.parents[position % 4096] as number;
    const subtreeSize = column.sizes[position % 4096] as number;
    return Object.freeze({
      key: this.keys[position] as string,
      value: this.values[position] as T,
      parent: parent < 0 ? null : (this.keys[parent] as string),
      level: column.levels[position % 4096] as number,
      position,
      subtreeSize,
      expandable: subtreeSize > 1,
    });
  }
}

// Fixed 24-bit positions bound expansion lookup and path copying independently of
// retained hidden expansion keys. No toggle copies an expansion Set.
interface Bits {
  readonly zero: Bits | null;
  readonly one: Bits | null;
}
const PRESENT: Bits = /* @__PURE__ */ Object.freeze({ zero: null, one: null });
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
  if (child === (zero ? (root?.zero ?? null) : (root?.one ?? null)))
    return root;
  const result = {
    zero: zero ? child : (root?.zero ?? null),
    one: zero ? (root?.one ?? null) : child,
  };
  return result.zero === null && result.one === null
    ? null
    : Object.freeze(result);
}

// A subtree is one contiguous preorder interval. Prune covered trie branches
// directly, so retained expansion elsewhere is never enumerated or copied.
function clearRange(
  root: Bits | null,
  start: number,
  end: number,
  base = 0,
  width = MAX_ITEMS,
  work?: OutlineWork,
): Bits | null {
  if (work) work.expansionNodes++;
  if (root === null || end <= base || start >= base + width) return root;
  if (start <= base && base + width <= end) return null;
  const half = width / 2;
  const zero = clearRange(root.zero, start, end, base, half, work);
  const one = clearRange(root.one, start, end, base + half, half, work);
  if (zero === root.zero && one === root.one) return root;
  return zero === null && one === null ? null : Object.freeze({ zero, one });
}

/** Recursive operations update the whole subtree in one source edit. */
export interface OutlineToggleOptions {
  readonly recursive: boolean;
}

interface Branch {
  readonly positions: Uint32Array;
  readonly left: Branch | null;
  readonly right: Branch | null;
  readonly height: number;
  readonly count: number;
}
/**
 * Optional deterministic work instrumentation, never retained in snapshots.
 * Sequence charges are search/split/join/cursor visits, chunk binary comparisons,
 * and exposed preorder positions; fixed-size chunk copies are not charged;
 * expansion charges count actual trie steps (including update terminals).
 */
export interface OutlineWork {
  sequenceNodes: number;
  expansionNodes: number;
}
type Tree = Branch | null;
function height(tree: Tree): number {
  return tree?.height ?? 0;
}
function count(tree: Tree): number {
  return tree?.count ?? 0;
}
function touch(work?: OutlineWork): void {
  if (work) work.sequenceNodes++;
}
function branch(left: Tree, positions: Uint32Array, right: Tree): Branch {
  return Object.freeze({
    left,
    positions,
    right,
    height: 1 + Math.max(height(left), height(right)),
    count: positions.length + count(left) + count(right),
  });
}
function balance(left: Tree, positions: Uint32Array, right: Tree): Branch {
  if (left !== null && height(left) > height(right) + 1) {
    if (height(left.left) >= height(left.right))
      return branch(
        left.left,
        left.positions,
        branch(left.right, positions, right),
      );
    const pivot = left.right as Branch;
    return branch(
      branch(left.left, left.positions, pivot.left),
      pivot.positions,
      branch(pivot.right, positions, right),
    );
  }
  if (right !== null && height(right) > height(left) + 1) {
    if (height(right.right) >= height(right.left))
      return branch(
        branch(left, positions, right.left),
        right.positions,
        right.right,
      );
    const pivot = right.left as Branch;
    return branch(
      branch(left, positions, pivot.left),
      pivot.positions,
      branch(pivot.right, right.positions, right.right),
    );
  }
  return branch(left, positions, right);
}
function join(
  left: Tree,
  positions: Uint32Array,
  right: Tree,
  work?: OutlineWork,
): Branch {
  touch(work);
  if (left !== null && height(left) > height(right) + 1)
    return balance(
      left.left,
      left.positions,
      join(left.right, positions, right, work),
    );
  if (right !== null && height(right) > height(left) + 1)
    return balance(
      join(left, positions, right.left, work),
      right.positions,
      right.right,
    );
  return branch(left, positions, right);
}
function split(
  tree: Tree,
  position: number,
  work?: OutlineWork,
): { before: Tree; after: Tree } {
  if (tree === null) return { before: null, after: null };
  touch(work);
  const first = tree.positions[0] as number;
  const last = tree.positions[tree.positions.length - 1] as number;
  if (position <= first) {
    const parts = split(tree.left, position, work);
    return {
      before: parts.before,
      after: join(parts.after, tree.positions, tree.right, work),
    };
  }
  if (position > last) {
    const parts = split(tree.right, position, work);
    return {
      before: join(tree.left, tree.positions, parts.before, work),
      after: parts.after,
    };
  }
  let low = 0;
  let high = tree.positions.length;
  while (low < high) {
    touch(work);
    const middle = (low + high) >>> 1;
    if ((tree.positions[middle] as number) < position) low = middle + 1;
    else high = middle;
  }
  return {
    before: join(tree.left, tree.positions.slice(0, low), null, work),
    after: join(null, tree.positions.slice(low), tree.right, work),
  };
}

// Coalesce boundary chunks after every splice. Without this, repeated single-row
// edits would eventually recreate the singleton-node memory cost.
function concat(left: Tree, right: Tree, work?: OutlineWork): Tree {
  if (left === null) return right;
  if (right === null) return left;
  let maximum = left;
  while (maximum.right !== null) {
    touch(work);
    maximum = maximum.right;
  }
  const prefix = split(left, maximum.positions[0] as number, work).before;
  let minimum = right;
  while (minimum.left !== null) {
    touch(work);
    minimum = minimum.left;
  }
  if (maximum.positions.length + minimum.positions.length <= CHUNK_SIZE) {
    const suffix = split(
      right,
      (minimum.positions[minimum.positions.length - 1] as number) + 1,
      work,
    ).after;
    const merged = new Uint32Array(
      maximum.positions.length + minimum.positions.length,
    );
    merged.set(maximum.positions);
    merged.set(minimum.positions, maximum.positions.length);
    return join(prefix, merged, suffix, work);
  }
  return join(prefix, maximum.positions, right, work);
}

const CHUNK_SIZE = 64;
function build(
  rows: readonly number[],
  start = 0,
  end = Math.ceil(rows.length / CHUNK_SIZE),
): Tree {
  if (start === end) return null;
  const middle = Math.floor((start + end) / 2);
  return branch(
    build(rows, start, middle),
    new Uint32Array(rows.slice(middle * CHUNK_SIZE, (middle + 1) * CHUNK_SIZE)),
    build(rows, middle + 1, end),
  );
}
function exposed<T>(
  index: OutlineIndex<T>,
  start: number,
  end: number,
  bits: Bits | null,
  work?: OutlineWork,
): number[] {
  const rows: number[] = [];
  for (let position = start; position < end; ) {
    const size = index.subtreeSizeAt(position);
    const expanded = size > 1 && hasBit(bits, position, work);
    rows.push(position);
    touch(work);
    position += expanded ? 1 : size;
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

/** Persistent AVL packed position chunks, sorted by full preorder, with visible subtree counts. */
export class OutlineSource<T> implements RowSource<OutlineRow<T>> {
  private constructor(
    readonly index: OutlineIndex<T>,
    private readonly root: Tree,
    private readonly expanded: Bits | null,
  ) {
    Object.freeze(this);
  }

  /**
   * New external expansion snapshots may take O(N); toggles never revalidate items.
   * A key naming no item with children is a TypeError, unless `ignored` is given:
   * then it is passed there and left collapsed.
   */
  static from<T>(
    items: readonly OutlineItem<T>[],
    expandedKeys: Iterable<string> = [],
    ignored?: (key: string) => void,
  ): OutlineSource<T> {
    const index = OutlineIndex.from(items);
    let bits: Bits | null = null;
    for (const key of expandedKeys) {
      const entry = index.get(key);
      if (entry === undefined || !entry.expandable) {
        if (ignored === undefined)
          throw new TypeError(`Invalid expanded outline key: ${key}`);
        ignored(key);
        continue;
      }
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
    const position = this.index.positionOf(key);
    if (position === undefined) return undefined;
    let tree = this.root;
    let rank = 0;
    while (tree !== null) {
      touch(work);
      const first = tree.positions[0] as number;
      const last = tree.positions[tree.positions.length - 1] as number;
      if (position >= first && position <= last) {
        let low = 0;
        let high = tree.positions.length;
        while (low < high) {
          touch(work);
          const middle = (low + high) >>> 1;
          if ((tree.positions[middle] as number) < position) low = middle + 1;
          else high = middle;
        }
        return tree.positions[low] === position
          ? rank + count(tree.left) + low
          : undefined;
      }
      if (position < first) tree = tree.left;
      else {
        rank += count(tree.left) + tree.positions.length;
        tree = tree.right;
      }
    }
    return undefined;
  }

  private positionAt(index: number): number {
    if (!Number.isInteger(index) || index < 0 || index >= this.count)
      throw new RangeError("Invalid outline row");
    let tree = this.root;
    let remaining = index;
    while (tree !== null) {
      const left = count(tree.left);
      if (remaining >= left && remaining < left + tree.positions.length)
        return tree.positions[remaining - left] as number;
      if (remaining < left) tree = tree.left;
      else {
        remaining -= left + tree.positions.length;
        tree = tree.right;
      }
    }
    throw new Error("Outline sequence invariant");
  }
  private rowAt(position: number): OutlineRow<T> {
    const entry = this.index.at(position);
    return Object.freeze({
      ...entry,
      expanded: entry.expandable && hasBit(this.expanded, position),
    });
  }

  itemAt(index: number): OutlineRow<T> {
    return this.rowAt(this.positionAt(index));
  }

  keyAt(index: number): string {
    return this.index.keyAt(this.positionAt(index));
  }

  identityAt(index: number): unknown {
    return this.identity(this.positionAt(index));
  }

  /** Identity coordinates are meaningful only inside this immutable topology. */
  identityScopeAt(_index: number): unknown {
    return this.index;
  }

  private identity(position: number): unknown {
    // Keys are stable within the immutable index; distinct primitive types encode disclosure.
    return hasBit(this.expanded, position)
      ? position
      : this.index.keyAt(position);
  }

  /** Independent bidirectional reader: O(log V + W), with no retained row objects. */
  cursor(start: number, work?: OutlineWork): RowReader {
    const stack: Branch[] = [];
    let current = -1;
    let offset = 0;
    const seek = (rank: number): void => {
      stack.length = 0;
      let tree = this.root;
      while (tree !== null) {
        touch(work);
        stack.push(tree);
        const left = count(tree.left);
        if (rank >= left && rank < left + tree.positions.length) {
          offset = rank - left;
          return;
        }
        if (rank < left) tree = tree.left;
        else {
          rank -= left + tree.positions.length;
          tree = tree.right;
        }
      }
    };
    const read = (rank: number): number => {
      if (!Number.isInteger(rank) || rank < 0 || rank >= this.count)
        throw new RangeError("Invalid outline row");
      if (rank !== current) {
        const node = stack[stack.length - 1];
        const forward = rank === current + 1;
        if (node !== undefined && (forward || rank === current - 1)) {
          touch(work);
          const nextOffset = offset + (forward ? 1 : -1);
          if (nextOffset >= 0 && nextOffset < node.positions.length)
            offset = nextOffset;
          else {
            stack.pop();
            let next = forward ? node.right : node.left;
            if (next !== null) {
              stack.push(node);
              while (next !== null) {
                touch(work);
                stack.push(next);
                next = forward ? next.left : next.right;
              }
            } else {
              let child = node;
              while (stack.length > 0) {
                const parent = stack[stack.length - 1] as Branch;
                if ((forward ? parent.right : parent.left) !== child) break;
                touch(work);
                child = stack.pop() as Branch;
              }
            }
            const found = stack[stack.length - 1] as Branch;
            offset = forward ? 0 : found.positions.length - 1;
          }
        } else seek(rank);
        current = rank;
      }
      return (stack[stack.length - 1] as Branch).positions[offset] as number;
    };
    void start;
    return {
      keyAt: (rank) => this.index.keyAt(read(rank)),
      identityAt: (rank) => this.identity(read(rank)),
      identityScopeAt: () => this.index,
    };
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
  expand(
    key: string,
    options?: OutlineToggleOptions | OutlineWork,
    work?: OutlineWork,
  ): OutlineEdit<T> {
    return this.toggle(
      key,
      true,
      options !== undefined && "recursive" in options && options.recursive,
      options !== undefined && "sequenceNodes" in options ? options : work,
    );
  }
  /** Hides descendants but retains their expansion state for a later reopening. */
  collapse(
    key: string,
    options?: OutlineToggleOptions | OutlineWork,
    work?: OutlineWork,
  ): OutlineEdit<T> {
    return this.toggle(
      key,
      false,
      options !== undefined && "recursive" in options && options.recursive,
      options !== undefined && "sequenceNodes" in options ? options : work,
    );
  }

  private toggle(
    key: string,
    expanded: boolean,
    recursive: boolean,
    work?: OutlineWork,
  ): OutlineEdit<T> {
    const rank = this.rankOf(key, work);
    if (rank === undefined) return { source: this, splice: null };
    const entry = this.index.get(key) as OutlineEntry<T>;
    if (!entry.expandable) return { source: this, splice: null };
    let bits = this.expanded;
    if (recursive) {
      const end = entry.position + entry.subtreeSize;
      if (expanded) {
        for (let position = entry.position; position < end; position++) {
          touch(work);
          if (this.index.subtreeSizeAt(position) > 1)
            bits = setBit(bits, position, true, 23, work);
        }
      } else bits = clearRange(bits, entry.position, end, 0, MAX_ITEMS, work);
    } else {
      if (hasBit(bits, entry.position, work) === expanded)
        return { source: this, splice: null };
      bits = setBit(bits, entry.position, expanded, 23, work);
    }
    if (bits === this.expanded) return { source: this, splice: null };
    const first = split(this.root, entry.position + 1, work);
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
    const root = concat(concat(first.before, middle, work), last.after, work);
    const source = new OutlineSource(this.index, root, bits);
    const splice = {
      index: rank + 1,
      removed: count(last.before),
      inserted: rows.length,
    };
    recordKnownEdit(this, source, listSplices(splice, last.before, rows, work));
    return { source, splice };
  }
}

/**
 * The List form of one toggle. Only a recursive expansion of an open branch both
 * removes and inserts; it only opens branches, so every row visible before stays
 * visible and the edit is insertion runs around retained rows, as the general diff
 * would keep them. Past the protocol's splice bound, one replacement is exact.
 */
function listSplices(
  splice: { index: number; removed: number; inserted: number },
  previous: Tree,
  rows: readonly number[],
  work?: OutlineWork,
): ListSplice[] {
  const { index, removed, inserted } = splice;
  if (removed === 0 && inserted === 0) return [];
  const replacement = [{ at: index, remove: removed, insert: inserted }];
  if (removed === 0 || inserted === 0) return replacement;
  const runs: { at: number; remove: number; insert: number }[] = [];
  const retained = inOrder(previous, work);
  let next = retained.next();
  for (const [offset, position] of rows.entries()) {
    touch(work);
    if (!next.done && next.value === position) {
      next = retained.next();
      continue;
    }
    const last = runs.at(-1);
    if (last !== undefined && last.at + last.insert === index + offset)
      last.insert++;
    else if (runs.length === MAX_LIST_SPLICES) return replacement;
    else runs.push({ at: index + offset, remove: 0, insert: 1 });
  }
  if (!next.done) throw new Error("Outline recursive expansion invariant");
  return runs;
}

/** Preorder positions of a sequence, left to right, with an explicit AVL-height stack. */
function* inOrder(tree: Tree, work?: OutlineWork): Generator<number> {
  const stack: Branch[] = [];
  let node = tree;
  while (node !== null || stack.length > 0) {
    while (node !== null) {
      touch(work);
      stack.push(node);
      node = node.left;
    }
    const top = stack.pop() as Branch;
    yield* top.positions;
    node = top.right;
  }
}
