import { type Creation, createdViews } from "./batch-styles.test-helper.js";
import type { Batch, Props } from "./protocol.js";

/**
 * Readers of the layer Views (modal, sheet, popover, menu) a batch creates, for the
 * overlay components' tests. Dev-only: nothing in the package entry reaches this file.
 */

/**
 * The one View `batch` creates with a layer declaration. Throws "expected exactly one
 * layer" when it creates none or several. Text cannot declare a layer, so Views are
 * every candidate.
 */
export function onlyLayer(batch: Batch | undefined): Creation {
  const [layer, ...rest] = createdViews([batch]).filter(
    (node) => node.props.layer,
  );
  if (!layer || rest.length) throw new Error("expected exactly one layer");
  return layer;
}

/** The node ID a popover layer declaration anchors to. */
export function anchorNode(props: Props | undefined): number {
  const layer = props?.layer;
  if (!layer || !("popover" in layer) || !("node" in layer.popover.anchor))
    throw new Error("expected a node-anchored popover");
  return layer.popover.anchor.node;
}
