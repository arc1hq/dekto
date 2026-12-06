import { readFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import type { Plugin } from "esbuild";
import { patchReconciler } from "../../../scripts/bundle.mjs";

/**
 * Counts the steps React's commit spends finding where each placed child goes: one per
 * pass of getHostSibling's outer loop, which moves to the next sibling or up a level,
 * into `globalThis.hostSiblingSteps`. Without Dekto's reconciler patch, n siblings
 * placed in one commit cost n(n+1)/2 steps; with it, about n. The counter is added to
 * the pinned reconciler builds on their way into a test bundle, so production code
 * carries no hook. Dev-only: nothing in the package entry reaches this file.
 */
export function countHostSiblingSteps({
  patched = true,
}: {
  /** Leaves out Dekto's patch, to measure what React itself does. */
  readonly patched?: boolean;
} = {}): Plugin {
  return {
    name: "count-host-sibling-steps",
    setup(builder) {
      // The host plugins load every react-reconciler file whose path ends in `.js`, in
      // any namespace; the suffix keeps these builds out of their filter.
      builder.onResolve(
        { filter: /react-reconciler\.(?:production|development)\.js$/ },
        ({ path, resolveDir }) => ({
          path: `${resolve(resolveDir, path)}${COUNTED}`,
          namespace: "counted",
        }),
      );
      builder.onLoad({ filter: /.*/, namespace: "counted" }, async (args) => {
        const path = args.path.slice(0, -COUNTED.length);
        const source = await readFile(path, "utf8");
        const counted = (patched ? patchReconciler(source) : source).replace(
          SEARCH_LOOP,
          (loop) => `${loop} globalThis.hostSiblingSteps++;`,
        );
        // A pattern that stopped matching would make every bound pass vacuously.
        if (counted.split("globalThis.hostSiblingSteps++").length !== 2)
          throw new Error("getHostSibling's loop is not where it was");
        return { contents: counted, loader: "js", resolveDir: dirname(path) };
      });
    },
  };
}

const COUNTED = "?counted";
const SEARCH_LOOP = /function getHostSibling\(fiber\) \{\s*a: for \(;;\) \{/g;
