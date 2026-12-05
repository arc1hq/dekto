import type { Batch } from "./protocol.js";

/**
 * Untyped reads of the props each node of a batch is created with, whatever its kind,
 * for tests that pick nodes out by a prop. Dev-only: nothing in the package entry
 * reaches this file.
 */

/** A created node's props, read without its kind's type. */
export type NodeProps = Record<string, unknown>;

/** The props of every node `batch` creates, by id; a raw text node's are empty. */
export function createdProps(batch: Batch | undefined): Map<number, NodeProps> {
  const nodes = new Map<number, NodeProps>();
  for (const op of batch?.ops ?? [])
    if (op.op === "create") {
      const kind = Object.values(op.kind)[0];
      nodes.set(op.id, typeof kind === "object" ? kind : {});
    }
  return nodes;
}

/**
 * The id of the one node `batch` creates whose props satisfy `match`. Throws "expected
 * one match" when none or several do.
 */
export function findCreated(
  batch: Batch | undefined,
  match: (props: NodeProps) => boolean,
): number {
  const ids = [...createdProps(batch)].filter(([, props]) => match(props));
  if (ids.length !== 1) throw new Error(`expected one match, got ${ids}`);
  const [entry] = ids;
  if (!entry) throw new Error("no match");
  return entry[0];
}

/** A `findCreated` predicate: the node declares accessibility role `name`. */
export const hasRole = (name: string) => (props: NodeProps) =>
  (props.accessibility as { role?: string } | undefined)?.role === name;
