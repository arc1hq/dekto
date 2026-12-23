import type { ViewStyle } from "./style.js";

/**
 * Internal: the drop shadows of the boxes that open above the window, which AppKit
 * draws as separate windows with a window-server shadow. Not exported from the
 * package entry.
 *
 * POPUP-SHADOW measured both on screen (macOS 27.2, 2x): an NSMenu and an NSPopover
 * over a flat window, each captured by its window id, with one Gaussian box shadow
 * fitted to the darkening along a side, the top and the bottom edge. The Dark NSMenu
 * fits Light's shadow (the Dark NSPopover is too faint over the 30 window to fit), so
 * a plain black needs no colour pair and native draws it unchanged when the
 * appearance turns. GPUI's blur is the fitted σ one to one (`dekto-gpui`
 * `style::shadow`).
 *
 * A shadow paints outside its box and changes no layout, placement or hit test, the
 * box's own overflow does not clip it, and a layer has no clip but the window's. Each
 * is one style an app's own `style` merges over key by key, so `shadowOpacity: 0`
 * removes it and `shadowRadius` alone changes only the blur.
 */

/** NSMenu's: black at 20 % with a 16 pt blur, 10 pt down (fit RMS under 0.5 %). */
export const MENU_SHADOW = {
  shadowOpacity: 0.2,
  shadowRadius: 16,
  shadowOffset: { width: 0, height: 10 },
} as const satisfies ViewStyle;

/** NSPopover's: black at 22 % with a 7 pt blur, 3.5 pt down (fit RMS under 0.6 %). */
export const POPOVER_SHADOW = {
  shadowOpacity: 0.22,
  shadowRadius: 7,
  shadowOffset: { width: 0, height: 3.5 },
} as const satisfies ViewStyle;
