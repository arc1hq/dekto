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
  /** The Light border and separator grey of Menu and Popover. */
  SEPARATOR_LIGHT = "#c6c6c8",

  /** `NSColor.separatorColor` in Dark: white at 25/255. */
  SEPARATOR_DARK = "#ffffff19",

  /**
   * White at 20/255: a Dark control face, as AppKit draws it offscreen under darkAqua.
   * Measured as NSTableView's pressed header (Table, TB-0) and NSProgressIndicator's bar
   * track (ProgressBar, DARK-3), whose Light colours are not the mirror of it. A face that
   * is black at 20/255 in Light is `"fill"`: Picker's and SegmentedControl's.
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

  /** The Light text-field bezel line as ComboBox measured it on screen (CUA-3): 243. */
  BEZEL_LINE_LIGHT = "#f3f3f3",

  /**
   * RGB 55: a real NSMenu's and NSPopover's Dark panel over the 30 window on macOS 27.2
   * (POPUP-DARK, 2x captures: 54 to 55 for both). Both are vibrant materials; this is
   * their value over the Dark window colour. macOS 26.5 drew them 25 (desk-1).
   */
  POPUP_PANEL_DARK = "#373737",

  /**
   * RGB 87: the 1 pt inner rim of NSMenu and NSPopover in Dark as desk-1 read it on
   * macOS 26.5 (device pixels 91 and 83 inside a 1 px outer line of 4). macOS 27.2 draws
   * no side rim on either and a 1.5 pt top and bottom highlight (116, 90, 67) that one
   * border colour cannot draw; 87 is kept as a choice, lighter than the 55 panel.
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
