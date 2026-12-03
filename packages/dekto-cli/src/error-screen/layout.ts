/** The sizes, in points, that decide how much of a source line is in view (`excerpt-fit.ts`). */
export const LAYOUT = {
  /** The space around everything that scrolls. */
  contentPadding: 16,
  /** The space around an excerpt in its box. */
  excerptPadding: 10,
  /** Between a line's number and its text. */
  numberGap: 10,
  codeFontSize: 12,
  /** The least width of the mark under the place. */
  markWidth: 4,
} as const;
