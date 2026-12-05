import type { Batch, Props } from "./protocol.js";

/**
 * Readers of the Views and Texts a sequence of batches creates and the style each holds
 * after them, for tests that check which nodes a component creates and which colours
 * it draws. Dev-only: nothing
 * in the package entry reaches this file.
 */

/** A created View or Text and the props it was created with. */
export type Creation = { id: number; props: Props };

/** Every created View or Text of `batches`, in creation order, with its props. */
export function created(batches: (Batch | undefined)[]): Creation[] {
  const found: Creation[] = [];
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "create") continue;
      const props =
        "view" in op.kind
          ? op.kind.view
          : "text" in op.kind
            ? op.kind.text
            : undefined;
      if (props) found.push({ id: op.id, props });
    }
  return found;
}

/** Every created View of `batches`, in creation order, with its props. */
export function createdViews(batches: (Batch | undefined)[]): Creation[] {
  const found: Creation[] = [];
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if (op.op === "create" && "view" in op.kind)
        found.push({ id: op.id, props: op.kind.view });
  return found;
}

/** A node's declared style. */
export type Style = Props["style"];

/** Every node's style after `batches`: its create style, then each patch's. */
export function currentStyles(
  batches: (Batch | undefined)[],
): Map<number, Style> {
  const found = new Map<number, Style>();
  for (const node of created(batches)) found.set(node.id, node.props.style);
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "patch" || op.props.style === undefined) continue;
      const change = op.props.style;
      if (change === "reset") found.set(op.id, undefined);
      else if (change !== "keep") found.set(op.id, change.set);
    }
  return found;
}

/** Created Views and Texts of `batches` whose accessibility role is `role`, in creation order. */
export function withRole(
  batches: (Batch | undefined)[],
  role: string,
): Creation[] {
  return created(batches).filter(
    (node) => node.props.accessibility?.role === role,
  );
}
