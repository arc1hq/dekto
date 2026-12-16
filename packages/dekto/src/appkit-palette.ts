/**
 * Internal: the colours that more than one component draws for the same AppKit
 * role, as the hex the components pass in their styles. Not exported from the
 * package entry.
 *
 * An enum, not one `const` per colour: esbuild inlines an enum member as its
 * literal at every use and drops the enum, so a bundle is byte-identical to one
 * with the literals written out, while an imported `const` stays a hoisted
 * variable that costs every app bytes until a bundle uses it three times. A bundle
 * test pins that this module puts no bytes in the package build.
 *
 * A colour that equals one of these by coincidence (Toolbar's pressed fill is the
 * separator grey) stays a literal in its component.
 */
export enum AppKitColor {
  /** `NSColor.controlAccentColor`, the same in both appearances; native Slider's default fill too. */
  ACCENT = "#007AFF",

  /** Button's pale blue focus ring (A7), which Toolbar items and DateCalendar cells copy. */
  FOCUS_RING = "#99caff",

  /** The Light border and separator grey of Menu and Popover. */
  SEPARATOR_LIGHT = "#c6c6c8",

  /** `NSColor.separatorColor` in Dark: white at 25/255. */
  SEPARATOR_DARK = "#ffffff19",

  /**
   * Black at 20/255: a Light control face, as AppKit draws it offscreen under aqua (look-5):
   * NSPopUpButton's face (Picker names it "fill") and NSSegmentedControl's track, 235 on
   * white, where desk-5 read both at 236 on screen. The mirror of `CONTROL_FILL_DARK`.
   */
  CONTROL_FILL_LIGHT = "#00000014",

  /**
   * White at 20/255: a Dark control face, as AppKit draws it offscreen under darkAqua.
   * Measured as NSPopUpButton's face (PICKER-DARK), NSSegmentedControl's track
   * (DARK-2), NSTableView's pressed header (Table, TB-0) and NSProgressIndicator's bar
   * track (ProgressBar, DARK-3). It is also `NSColor.secondarySystemFill` in Dark.
   */
  CONTROL_FILL_DARK = "#ffffff14",

  /**
   * White at 25/255: the off face of an NSButton checkbox or radio and the off track of
   * an NSSwitch under darkAqua, one flat ink with no stroke (DARK-3). The same value as
   * `SEPARATOR_DARK`, but not the same role.
   */
  // biome-ignore lint/suspicious/noDuplicateEnumValues: the off face equals the Dark separator by measurement, not by role.
  TOGGLE_OFF_DARK = "#ffffff19",

  /** `NSColor.labelColor` in Dark: white at 216/255, AppKit's ink. */
  LABEL_DARK = "#ffffffd8",

  /**
   * RGB 30, the Dark value of `NSColor.windowBackgroundColor`,
   * `controlBackgroundColor` and `textBackgroundColor` alike (DARK-TEXT-1, TB-8).
   */
  BACKGROUND_DARK = "#1e1e1e",

  /** The Light text-field bezel line as ComboBox measured it on screen (CUA-3): 243. */
  BEZEL_LINE_LIGHT = "#f3f3f3",

  /**
   * RGB 25: a real NSMenu's and NSPopover's Dark panel over the 30 window, as desk-1
   * measured them on screen beside AppKit (macOS 26.5, 2x). Both are vibrant materials;
   * this is their value over the Dark window colour.
   */
  POPUP_PANEL_DARK = "#191919",

  /**
   * RGB 87: the 1 pt inner rim of that NSMenu and NSPopover in Dark (desk-1: device
   * pixels 91 and 83 inside a 1 px outer line of 4). Opaque, so it reads the same over
   * any panel fill.
   */
  POPUP_RIM_DARK = "#575757",

  /**
   * Grey 135 at 21/255: a disabled push button's and pop-up button's face in both
   * appearances. Headless probes (look-2, look-4) draw both NSButton and NSPopUpButton
   * disabled with a face of black at 10/255 under aqua and white at 10/255 under
   * darkAqua; this one grey composites to 245.1 on white and 38.65 on the 30 Dark window,
   * where desk-1 and desk-2 read 245 and 38 on screen.
   */
  DISABLED_FACE = "#87878715",
}

/** Internal: opacities that more than one component applies for the same AppKit role. */
export enum AppKitOpacity {
  /**
   * A disabled control's opacity: `NSColor.disabledControlTextColor` (black or white at
   * 63/255 under aqua and darkAqua, a headless NSColor probe on macOS 26.5) over
   * `labelColor` (216/255), 63/216. Text in the unset label ink then draws exactly in
   * the disabled ink, 192 on white as desk-1 measured AppKit's, and 86 on the 30 Dark
   * window.
   */
  DISABLED = 0.2917,
}
