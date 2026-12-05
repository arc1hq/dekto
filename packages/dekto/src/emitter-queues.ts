import type { Op } from "./protocol.js";
import type {
  ElementNode,
  HostProps,
  ListRows,
  ListSelectionRequest,
  SplitPaneCommand,
} from "./shadow-tree.js";
import { nativeId } from "./shadow-tree.js";

// The flush steps of queues the emitter fills during a commit: each drains its queue
// into the batch it is given. The emitter owns the maps, so its per-node create, update
// and remove code reads and writes them directly.

/** The IDs of the parents whose children `ops` edits. */
function editedParents(ops: readonly Op[]): Set<number> {
  const parents = new Set<number>();
  for (const op of ops)
    if (op.op === "append" || op.op === "insert" || op.op === "remove")
      parents.add(op.parent);
  return parents;
}

/** The rows of a list's attached children, replacing every row `previous` had. */
function childRows(
  instance: ElementNode,
  previous: ListRows | undefined,
): ListRows {
  let count = 0;
  for (let child = instance.first; child; child = child.next)
    if (child.attached) count++;
  // Without a commit since its row space started, native holds revision 0 and no rows.
  const from = previous ?? { revision: 0, count: 0 };
  return {
    revision: from.revision + 1,
    count,
    runs: count === 0 ? [] : [{ start: 0, count }],
    splices: [{ at: 0, remove: from.count, insert: count }],
  };
}

/** Appends `instance`'s rows unless native already holds them. */
function sendRows(
  ops: Op[],
  committedRows: Map<ElementNode, ListRows>,
  instance: ElementNode,
  rows: ListRows,
): void {
  const previous = committedRows.get(instance);
  if (
    previous &&
    previous.revision === rows.revision &&
    previous.count === rows.count &&
    previous.runs.length === rows.runs.length &&
    previous.runs.every((run, index) => {
      const next = rows.runs[index];
      return next?.start === run.start && next.count === run.count;
    })
  )
    return;
  ops.push({
    op: "list_rows",
    id: nativeId(instance),
    revision: rows.revision,
    count: rows.count,
    mounted: rows.runs,
    ...((previous?.revision ?? 0) !== rows.revision && rows.splices.length > 0
      ? { splices: [...rows.splices] }
      : {}),
  });
  committedRows.set(instance, rows);
}

/**
 * After a refused update that edited the children: the metadata native holds past
 * the rows the list now has (the logical count of a windowed list, after this
 * batch's rows, else its attached children) is dropped, as core requires. Nothing
 * records the smaller table: React unmounts a list whose update threw in its next
 * commit (a class boundary that catches deletes its children; else the root goes).
 */
function dropMetadataPastRows(
  ops: Op[],
  committedRows: Map<ElementNode, ListRows>,
  instance: ElementNode,
): void {
  const list = instance.props.list;
  if (!list?.row_metadata) return;
  const { row_metadata: held, ...rest } = list;
  let count = 0;
  if (list.windowed) count = committedRows.get(instance)?.count ?? 0;
  else
    for (let child = instance.first; child; child = child.next)
      if (child.attached) count++;
  // Native's table is strictly increasing, so only its last entry can be past.
  if ((held.at(-1)?.index ?? -1) < count) return;
  const kept = held.filter((entry) => entry.index < count);
  const repaired = kept.length > 0 ? { ...rest, row_metadata: kept } : rest;
  ops.push({
    op: "patch",
    id: nativeId(instance),
    props: { list: { set: repaired } },
  });
}

/**
 * Appends the rows and metadata repairs of the lists in `pendingLists`, then clears
 * it. Called once every child mutation and list-mode patch of the batch is in `ops`:
 * core validates run totals only after applying the complete atomic batch.
 */
export function emitRows(
  ops: Op[],
  pendingLists: Map<ElementNode, HostProps>,
  committedRows: Map<ElementNode, ListRows>,
): void {
  // The parents of this batch's child edits, found once and only for a refused update.
  let edited: Set<number> | null = null;
  for (const [instance, declared] of pendingLists) {
    // The list native holds: the previous one when this commit's update was refused.
    const list = instance.props.list;
    const ownsRows = list?.windowed || list?.selection;
    if (instance.props === declared) {
      if (ownsRows && declared.rows)
        sendRows(ops, committedRows, instance, declared.rows);
      continue;
    }
    // A refused update left native the list it had, which needs new rows, and may
    // hold metadata past them, only when its children changed.
    if (!(ownsRows || list?.row_metadata)) continue;
    edited ??= editedParents(ops);
    if (!edited.has(nativeId(instance))) continue;
    if (ownsRows)
      sendRows(
        ops,
        committedRows,
        instance,
        declared.rows ?? childRows(instance, committedRows.get(instance)),
      );
    dropMetadataPastRows(ops, committedRows, instance);
  }
  pendingLists.clear();
}

/** Appends the selection requests in `pendingSelections`, then clears it. */
export function emitSelections(
  ops: Op[],
  pendingSelections: Map<ElementNode, ListSelectionRequest>,
): void {
  for (const [instance, request] of pendingSelections)
    ops.push({
      op: "set_list_selection",
      id: nativeId(instance),
      expected_revision: request.expected_revision,
      ranges: request.ranges.map(({ start, count }) => ({ start, count })),
      ...(request.anchor === undefined ? {} : { anchor: request.anchor }),
      ...(request.cursor === undefined ? {} : { cursor: request.cursor }),
    });
  pendingSelections.clear();
}

/** Points the pane's handle, if it has one, at `pendingSplitPanes`, merging commands. */
export function bindSplitPane(
  instance: ElementNode,
  pendingSplitPanes: Map<ElementNode, SplitPaneCommand>,
): void {
  const handle = instance.props.splitPaneHandle;
  if (handle)
    handle.binding = {
      queue: (command) =>
        pendingSplitPanes.set(instance, {
          ...pendingSplitPanes.get(instance),
          ...command,
        }),
    };
}

/** Appends one `set_split_pane` per pane in `pendingSplitPanes`, then clears it. */
export function emitSplitPanes(
  ops: Op[],
  pendingSplitPanes: Map<ElementNode, SplitPaneCommand>,
  live: { has(id: number): boolean },
): void {
  for (const [instance, { size, collapsed }] of pendingSplitPanes) {
    // Bindings exist only after create, and destroy drops the entry and binding.
    if (instance.id === null || !live.has(instance.id))
      throw new Error(
        "Dekto internal invariant: split pane command for a destroyed pane",
      );
    const id = nativeId(instance);
    if (size !== undefined)
      ops.push({
        op: "set_split_pane",
        id,
        size,
        ...(collapsed === undefined ? {} : { collapsed }),
      });
    else if (collapsed !== undefined)
      ops.push({ op: "set_split_pane", id, collapsed });
    else throw new Error("Dekto internal invariant: empty split pane command");
  }
  pendingSplitPanes.clear();
}
