import { useContext, useMemo, useSyncExternalStore } from "react";
import {
  checkListener,
  createEnvironmentStore,
  type EnvironmentSubscription,
  environmentError,
  WindowContext,
} from "./environment.js";
import type { EnvironmentSnapshot } from "./protocol.js";

/** Window content size in logical points, device scale, and font scale (always 1 in v1). */
export type ScaledSize = Readonly<{
  width: number;
  height: number;
  scale: number;
  fontScale: number;
}>;

/** Payload of a dimensions change listener. */
export interface DimensionsChange {
  readonly window: ScaledSize;
}

function windowSize(
  snapshot: EnvironmentSnapshot,
  previous: ScaledSize | undefined,
): ScaledSize {
  const { width, height, scale, font_scale } = snapshot.window;
  // Snapshots replace the window object on every revision, including
  // appearance-only ones; keeping the previous object when the numbers match
  // is what lets those revisions skip dimension subscribers.
  if (
    previous !== undefined &&
    previous.width === width &&
    previous.height === height &&
    previous.scale === scale &&
    previous.fontScale === font_scale
  )
    return previous;
  return Object.freeze({ width, height, scale, fontScale: font_scale });
}

const report = "Dekto Dimensions listener failed";
const store = /* @__PURE__ */ createEnvironmentStore(windowSize, report);

function checkName(name: unknown): void {
  if (name === "window") return;
  if (name === "screen")
    throw environmentError(
      "unavailable",
      'Dimensions.get("screen") is unsupported in Dekto v1; use "window"',
    );
  throw environmentError(
    "invalid_argument",
    `Unknown dimensions name ${String(name)}`,
  );
}

/**
 * Content size of the main window, excluding title bar and chrome, wherever it is
 * called: a static API cannot see which `<Window>` calls it.
 * Native layout follows a resize immediately; JS receives coarse, eventually
 * current samples, so lay out with flex rather than with these numbers where
 * precision matters.
 */
export const Dimensions = {
  /**
   * A frozen object that stays the same until a dimension changes. Throws
   * `code: "unavailable"` for "screen", which v1 does not support, and
   * `code: "invalid_argument"` for any other name.
   */
  get(name: "window"): ScaledSize {
    checkName(name);
    return store.get();
  },
  /**
   * Calls `listener` after each later change of window size or scale, never
   * for the current value. Each call adds a separate subscription.
   */
  addEventListener(
    type: "change",
    listener: (change: DimensionsChange) => void,
  ): EnvironmentSubscription {
    if (type !== "change")
      throw environmentError(
        "invalid_argument",
        `Unknown Dimensions event ${String(type)}`,
      );
    checkListener(listener);
    const remove = store.subscribe((window) =>
      listener(Object.freeze({ window })),
    );
    return { remove };
  },
};

/**
 * The dimensions of the window the calling component renders in: its `<Window>`'s,
 * or the main window's outside any. Until a `<Window>`'s first native sample arrives
 * they are its `width` and `height` props with the main window's scale. Rerenders
 * only the calling component, and only when a dimension changes. Keep it out of
 * components that render a large List: List calls renderItem for every mounted row
 * whenever it renders, so a subscribing parent that passes new List props
 * re-renders every row on each resize sample. Subscribe in a small sibling (a
 * toolbar) and put the List behind a memoized boundary with stable props instead.
 */
export function useWindowDimensions(): ScaledSize {
  const window = useContext(WindowContext);
  const { subscribe, get } = useMemo(
    () => (window ? window.store(windowSize, report) : store),
    [window],
  );
  return useSyncExternalStore(subscribe, get, get);
}
