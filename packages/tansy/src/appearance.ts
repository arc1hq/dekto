import { useSyncExternalStore } from "react";
import {
  checkListener,
  createEnvironmentStore,
  type EnvironmentSubscription,
  environmentError,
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
 * current samples, not ordered with input events.
 */
export const Appearance = {
  /** The current scheme, read synchronously from the JS-thread cache; safe during render. */
  getColorScheme(): ColorSchemeName {
    return store.get();
  },
  /**
   * Forces the app's appearance, as React Native's `Appearance.setColorScheme`
   * does: `"light"` or `"dark"` overrides the system, and `"unspecified"`, `null`
   * or `undefined` follows the system again. The window, its native controls and
   * its system colours switch; `getColorScheme`, `useColorScheme` and change
   * listeners report the new scheme with the next environment sample, not at once.
   * The choice lasts for this session: a reload or an update starts following the
   * system until the new bundle calls this again. Throws a `TypeError` with
   * `code: "invalid_argument"` for any other value.
   */
  setColorScheme(
    scheme: "light" | "dark" | "unspecified" | null | undefined,
  ): void {
    const requested = scheme ?? "unspecified";
    if (
      requested !== "light" &&
      requested !== "dark" &&
      requested !== "unspecified"
    )
      throw environmentError(
        "invalid_argument",
        `Unknown color scheme ${typeof requested === "string" ? JSON.stringify(requested) : String(requested)}`,
      );
    globalThis.__tansy.setColorScheme(requested);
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
