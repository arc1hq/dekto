import { useSyncExternalStore } from "react";
import { createEnvironmentStore } from "./environment.js";
import type { Titlebar } from "./protocol.js";

// Its own module, like dimensions.ts and appearance.ts, so an app that never calls
// useTitlebar bundles neither this store nor this module's React import.
const titlebarStore = /* @__PURE__ */ createEnvironmentStore<Titlebar>(
  (snapshot, previous) => {
    const { style, height, leading } = snapshot.titlebar;
    return previous?.style === style &&
      previous.height === height &&
      previous.leading === leading
      ? previous
      : Object.freeze({ style, height, leading });
  },
  "Titlebar listener failed",
);

/** Stable native titlebar metrics; rerenders only when those metrics change. */
export function useTitlebar(): Titlebar {
  return useSyncExternalStore(
    titlebarStore.subscribe,
    titlebarStore.get,
    titlebarStore.get,
  );
}
