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

  /** The Light border and separator grey of Menu, Picker, Popover and SegmentedControl. */
  SEPARATOR_LIGHT = "#c6c6c8",

  /** `NSColor.separatorColor` in Dark: white at 25/255. */
  SEPARATOR_DARK = "#ffffff19",

  /** `NSColor.labelColor` in Dark: white at 216/255, AppKit's ink. */
  LABEL_DARK = "#ffffffd8",

  /**
   * RGB 30, the Dark value of `NSColor.windowBackgroundColor`,
   * `controlBackgroundColor` and `textBackgroundColor` alike (DARK-TEXT-1, TB-8).
   */
  BACKGROUND_DARK = "#1e1e1e",

  /** The Light text-field bezel line as ComboBox measured it on screen (CUA-3): 243. */
  BEZEL_LINE_LIGHT = "#f3f3f3",
}
