import type { Batch, Op } from "./protocol.js";

/**
 * Readers of the ops a realm's batches hold, for tests that look for one kind of op.
 * Dev-only: nothing in the package entry reaches this file.
 */

/** Every op of `batches`, in commit order. */
export function ops(batches: readonly Batch[]): Op[] {
  return batches.flatMap((batch) => batch.ops);
}

/** The ops of `batch` whose `op` is `kind`, in batch order; none for no batch. */
export function opsOf<K extends Op["op"]>(
  batch: Batch | undefined,
  kind: K,
): Extract<Op, { op: K }>[] {
  return (batch?.ops ?? []).filter(
    (op): op is Extract<Op, { op: K }> => op.op === kind,
  );
}

/** The raw texts `batch` creates, in creation order. */
export function texts(batch: Batch | undefined): string[] {
  return opsOf(batch, "create").flatMap((op) =>
    "raw" in op.kind ? [op.kind.raw] : [],
  );
}

/**
 * The parent `child` was first attached to (appended or inserted) in `batches`.
 * Throws "node <child> was never attached" when no batch attaches it.
 */
export function parentOf(
  batches: (Batch | undefined)[],
  child: number,
): number {
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if ((op.op === "append" || op.op === "insert") && op.child === child)
        return op.parent;
  throw new Error(`node ${child} was never attached`);
}

/**
 * The parent `child` was last attached to in `batches`, for a node that moves.
 * Throws "node <child> was never attached" when no batch attaches it.
 */
export function lastParentOf(
  batches: (Batch | undefined)[],
  child: number,
): number {
  let parent: number | undefined;
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if ((op.op === "append" || op.op === "insert") && op.child === child)
        parent = op.parent;
  if (parent === undefined) throw new Error(`node ${child} was never attached`);
  return parent;
}
