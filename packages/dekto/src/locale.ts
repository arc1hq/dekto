import { useSyncExternalStore } from "react";
import { createEnvironmentStore } from "./environment.js";
import type { Locale } from "./protocol.js";

const scalars = [
  "tag",
  "date_pattern",
  "long_date_pattern",
  "first_weekday",
] as const;
const lists = [
  "digits",
  "months",
  "months_standalone",
  "months_standalone_abbreviated",
  "weekdays",
  "weekdays_very_short",
  "weekdays_standalone_short",
] as const;

function sameLocale(previous: Locale, next: Locale): boolean {
  return (
    scalars.every((key) => previous[key] === next[key]) &&
    lists.every(
      (key) =>
        previous[key].length === next[key].length &&
        previous[key].every((value, index) => value === next[key][index]),
    )
  );
}

// Its own module, like titlebar.ts, so an app that never reads the locale bundles
// neither this store nor this module's React import. Every delivery carries a new
// frozen locale object; an unchanged one keeps the previous identity.
const localeStore = /* @__PURE__ */ createEnvironmentStore<Locale>(
  (snapshot, previous) =>
    previous !== undefined && sameLocale(previous, snapshot.locale)
      ? previous
      : snapshot.locale,
  "Locale listener failed",
);

/**
 * The user's locale for date formatting, read synchronously; safe during render.
 * Returns the same frozen object until a value in it changes.
 */
export function getLocale(): Locale {
  return localeStore.get();
}

/**
 * The user's locale; rerenders the calling component only when a value in it
 * changes, never for a bounds, appearance or titlebar change.
 */
export function useLocale(): Locale {
  return useSyncExternalStore(
    localeStore.subscribe,
    localeStore.get,
    localeStore.get,
  );
}
