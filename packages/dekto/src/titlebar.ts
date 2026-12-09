import { useContext, useMemo, useSyncExternalStore } from "react";
import { createEnvironmentStore, WindowContext } from "./environment.js";
import type { EnvironmentSnapshot, Titlebar } from "./protocol.js";

// Its own module, like dimensions.ts and appearance.ts, so an app that never calls
// useTitlebar bundles neither this store nor this module's React import.
function metrics(snapshot: EnvironmentSnapshot, previous?: Titlebar): Titlebar {
  const { style, height, leading } = snapshot.titlebar;
  return previous?.style === style &&
    previous.height === height &&
    previous.leading === leading
    ? previous
    : Object.freeze({ style, height, leading });
}
const report = "Titlebar listener failed";
const store = /* @__PURE__ */ createEnvironmentStore(metrics, report);

/**
 * Stable native titlebar metrics of the window the calling component renders in: its
 * `<Window>`'s, or the main window's outside any. Until a `<Window>`'s first native
 * sample arrives they are what its `titlebar` prop declares, with `leading` 0.
 * Rerenders only when those metrics change.
 */
export function useTitlebar(): Titlebar {
  const window = useContext(WindowContext);
  const { subscribe, get } = useMemo(
    () => (window ? window.store(metrics, report) : store),
    [window],
  );
  return useSyncExternalStore(subscribe, get, get);
}
