import { useSyncExternalStore } from "react";
import {
  checkListener,
  createEnvironmentStore,
  type EnvironmentSubscription,
} from "./environment.js";

/** The window's effective appearance; null when the backend cannot tell. */
export type ColorSchemeName = "light" | "dark" | null;

/** Payload of an appearance change listener. */
export interface AppearanceChange {
  readonly colorScheme: ColorSchemeName;
}

const store = /* @__PURE__ */ createEnvironmentStore<ColorSchemeName>(
  (snapshot) => snapshot.color_scheme,
  "Tansy Appearance listener failed",
);

/**
 * Effective appearance of the sole startup window. Native captures the real
 * value before the bundle runs, so the first render already sees it; there is
 * no light default followed by a switch. Changes arrive as coarse, eventually
 * current samples, not ordered with input events. There is no setter.
 */
export const Appearance = {
  /** The current scheme, read synchronously from the JS-thread cache; safe during render. */
  getColorScheme(): ColorSchemeName {
    return store.get();
  },
  /**
   * Calls `listener` after each later change of scheme, never for the current
   * value. Each call adds a separate subscription, even for the same function.
   */
  addChangeListener(
    listener: (change: AppearanceChange) => void,
  ): EnvironmentSubscription {
    checkListener(listener);
    const remove = store.subscribe((colorScheme) =>
      listener(Object.freeze({ colorScheme })),
    );
    return { remove };
  },
};

/**
 * The current scheme; rerenders only the calling component when it changes.
 * Dimension-only changes do not rerender it.
 */
export function useColorScheme(): ColorSchemeName {
  return useSyncExternalStore(store.subscribe, store.get, store.get);
}
