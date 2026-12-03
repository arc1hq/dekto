import type { StyleInput, ViewStyle } from "./style.js";

// Keys that place a composite control among its siblings. They go on its outer box,
// so the box, not the parent, decides how wide the inner parts and any anchored
// popup are.
const PLACEMENT =
  /^(width|minWidth|maxWidth|flex|flexGrow|flexShrink|flexBasis|alignSelf|position|inset|top|right|bottom|left|margin\w*)$/;

/**
 * Internal: copies `style`'s placement keys into `outer` and every other key into
 * `inner`; a later entry of a style array overwrites an earlier one's key.
 */
export function splitPlacement(
  style: StyleInput<ViewStyle>,
  outer: Record<string, unknown>,
  inner: Record<string, unknown>,
): void {
  if (Array.isArray(style))
    for (const entry of style) splitPlacement(entry, outer, inner);
  else if (style)
    for (const key of Object.keys(style))
      (PLACEMENT.test(key) ? outer : inner)[key] = Reflect.get(style, key);
}
