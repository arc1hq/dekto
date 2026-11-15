// Each phase runs in the same host session, then Rust requests a full collection.
// Reuse the application data and index so the default gate does not repeatedly
// validate identical 100k-item trees. Only the current source stays reachable.
import { arrayRowSource } from "./src/list-diff.ts";
import { OutlineIndex, OutlineSource } from "./src/outline-source.ts";

const { count, shape } = globalThis.outlineHeap;
const phases = ["data", "list", "index", "collapsed", "expanded"];
let nextPhase = 0;
let flat;
let items;
__tansy.listen({
  event() {
    const phase = phases[nextPhase++];
    if (phase === "data") {
      flat = Array.from({ length: count }, (_, position) => ({
        key: `item-${position}`,
        value: position,
      }));
      items = shape === "flat" ? flat : [flat[0]];
      if (shape === "balanced") {
        for (let position = 1; position < count; position++) {
          const parent = flat[Math.floor((position - 1) / 8)];
          parent.children ??= [];
          parent.children.push(flat[position]);
        }
      }
    } else if (phase === "list") {
      globalThis.outlineHeapSource = arrayRowSource(flat, (node) => node.key);
    } else if (phase === "index") {
      globalThis.outlineHeapSource = OutlineIndex.from(items);
    } else if (phase === "collapsed" || phase === "expanded") {
      globalThis.outlineHeapSource = OutlineSource.from(
        items,
        phase === "expanded"
          ? flat
              .filter((node) => (node.children?.length ?? 0) > 0)
              .map((node) => node.key)
          : [],
      );
      const expected = phase === "expanded" || shape === "flat" ? count : 1;
      if (globalThis.outlineHeapSource.count !== expected)
        throw new Error("Incorrect heap scenario visibility");
    } else throw new Error("Unexpected outline heap phase");
    console.log(phase);
  },
  fatal() {},
});
