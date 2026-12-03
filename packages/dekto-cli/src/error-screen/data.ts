// What the CLI tells the error screen. Every text is short, well formed and free of control
// characters: `screen-data.ts` sees to that, so the screen draws it as it is.

/** The source around the place of a failure. */
export interface ScreenExcerpt {
  /** `file:line:column`. */
  readonly place: string;
  readonly lines: readonly ScreenSourceLine[];
}

export interface ScreenSourceLine {
  readonly number: string;
  /** The line as it is, up to a limit; the screen shows as much of it as fits. */
  readonly text: string;
  /** What is marked of `text`, in the line of the place. */
  readonly mark: ScreenMark | null;
}

export interface ScreenMark {
  /** The part of the line before the place. */
  readonly before: string;
  /** What follows it and is underlined; empty at the end of the line. */
  readonly marked: string;
}

export interface ScreenStack {
  /** Innermost first, one per line; empty if there are none. */
  readonly frames: string;
  /** The line that stands for frames left out. */
  readonly more: string | null;
}

/** One failure. */
export interface ScreenProblem {
  /** What kind of failure it is. */
  readonly title: string;
  readonly message: string;
  readonly excerpt: ScreenExcerpt | null;
  readonly stack: ScreenStack | null;
  readonly componentStack: ScreenStack | null;
  /** Why a text ends early, if one does. */
  readonly note: string | null;
}

export interface ScreenData {
  readonly problems: readonly ScreenProblem[];
  /** How many more problems there are. */
  readonly omitted: number;
}
