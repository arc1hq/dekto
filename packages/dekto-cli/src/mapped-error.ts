import type { Message } from "esbuild";
import type { AppSources } from "./app-sources.js";
import type { BundleMap, OriginalPosition } from "./bundle-map.js";
import { type Excerpt, excerptOf, type SourceLocation } from "./excerpt.js";
import type { RunnerLine, StopReason } from "./lines.js";
import { type EngineFrame, parseFrame } from "./stack-frames.js";

// What went wrong, as data: `error-text.ts` prints it. Nothing here is fit for a terminal
// yet; texts and paths are as the app, the engine and the file system gave them.

/** One step of a stack. */
export interface MappedFrame {
  /** The function or component, or `null` if it is anonymous or unknown. */
  readonly name: string | null;
  readonly location: SourceLocation | null;
  /** What the engine said instead of a location: `native`, or a line that is no frame. */
  readonly note: string | null;
  /** Whether it belongs to React, Dekto, the host or the bundler rather than to the app. */
  readonly framework: boolean;
}

/** Anything `dekto dev` reports about the app, with its places in the app's sources. */
export interface MappedError {
  readonly kind: "build" | "warning" | "exception" | "rejection" | "stopped";
  /** What kind of failure it is, for a person. */
  readonly title: string;
  readonly message: string;
  /** Innermost first. */
  readonly frames: readonly MappedFrame[];
  /** The source at the first place that belongs to the app. */
  readonly excerpt: Excerpt | null;
  /** The components React was in, innermost first. */
  readonly componentStack: readonly MappedFrame[];
  /** Whether the runner cut a text. */
  readonly truncated: boolean;
}

/** One line of a text whose stacks are mapped. */
export interface MappedLine {
  readonly text: string;
  /** Whether it only stands for frames that are left out. */
  readonly dimmed: boolean;
}

/** What positions are looked up in. */
export interface MappingContext {
  /** The scripts of the session that reports, as far as they are known, by their names. */
  readonly scripts: ReadonlyMap<string, BundleMap>;
  readonly sources: AppSources;
}

/** The line `@dekto/core`'s renderer puts between an error's own stack and React's. */
export const COMPONENT_STACK_HEADING = "component stack:";

/** The name the host's own script has in stacks. */
const HOST_SCRIPT = "eval_script";

/**
 * What a frame of Fast Refresh's own code is called, without a place: its functions have the
 * names a minifier gave them, and its place is in a script nobody wrote.
 */
const REFRESH_FRAME = { name: "Fast Refresh", location: null, note: null };

const STOP_TITLES: Readonly<Record<StopReason, string>> = {
  decode: "JavaScript stopped: the app sent an update Dekto cannot read",
  version: "JavaScript stopped: the bundle and the runner do not match",
  apply: "JavaScript stopped: the runner rejected an update",
  engine: "JavaScript stopped: the engine failed",
  out_of_memory: "JavaScript stopped: the JavaScript heap is full",
};

/** A line of the runner that reports a failure. */
export type FailureLine = Extract<
  RunnerLine,
  { readonly type: "exception" | "stopped" }
>;

/** Maps what the runner reported. */
export function mapFailure(
  line: FailureLine,
  context: MappingContext,
): MappedError {
  if (line.type === "stopped")
    return {
      kind: "stopped",
      title: STOP_TITLES[line.reason],
      message: joined(mapText(line.detail, context)),
      frames: [],
      excerpt: null,
      componentStack: [],
      truncated: line.truncated,
    };
  const lines = line.stack.split("\n");
  const heading = lines.lastIndexOf(COMPONENT_STACK_HEADING);
  const own = heading === -1 ? lines : lines.slice(0, heading);
  const components = heading === -1 ? [] : lines.slice(heading + 1);
  const frames = mapStack(own, context);
  const componentStack = mapStack(components, context);
  return {
    kind: line.rejection ? "rejection" : "exception",
    title: line.rejection ? "Unhandled rejection" : "Uncaught exception",
    message: joined(mapText(line.message, context)),
    frames: frames.map(({ frame }) => frame),
    excerpt: excerptFor([...frames, ...componentStack], context),
    componentStack: componentStack.map(({ frame }) => frame),
    truncated: line.truncated,
  };
}

/** Converts an esbuild message, which is positioned in the sources already. */
export function mapBuildMessage(
  message: Message,
  kind: "build" | "warning",
  sources: AppSources,
): MappedError {
  const { location, pluginName } = message;
  const place = location === null ? null : buildLocation(location);
  const notes = message.notes.map((note) =>
    note.location === null
      ? note.text
      : `${note.text} (${describeLocation(buildLocation(note.location))})`,
  );
  return {
    kind,
    title: kind === "build" ? "Build error" : "Build warning",
    message: [
      pluginName === "" ? message.text : `${message.text} [${pluginName}]`,
      ...(location?.suggestion ? [`Suggested: ${location.suggestion}`] : []),
      ...notes,
    ].join("\n"),
    frames:
      place === null
        ? []
        : [{ name: null, location: place, note: null, framework: false }],
    excerpt:
      location === null || place === null
        ? null
        : buildExcerpt(location.lineText, place, sources),
    componentStack: [],
    truncated: false,
  };
}

/** A build that failed without a message of esbuild's. */
export function buildFailure(message: string): MappedError {
  return {
    kind: "build",
    title: "Build error",
    message,
    frames: [],
    excerpt: null,
    componentStack: [],
    truncated: false,
  };
}

/**
 * Maps every stack in a text in place. Only runs of frames that reach into a script are
 * touched, so a sentence that starts with "at" stays as it is.
 */
export function mapText(text: string, context: MappingContext): MappedLine[] {
  const mapped: MappedLine[] = [];
  let run: TextFrame[] = [];
  const endRun = () => {
    mapped.push(...mapRun(run, context));
    run = [];
  };
  for (const line of text.split("\n")) {
    const frame = parseTextFrame(line, context);
    if (frame !== null) {
      run.push(frame);
      continue;
    }
    endRun();
    mapped.push({ text: line, dimmed: false });
  }
  endRun();
  return mapped;
}

/** What to show of a stack: framework frames only if there are no others. */
export function visibleFrames(frames: readonly MappedFrame[]): {
  readonly shown: readonly MappedFrame[];
  readonly hidden: number;
} {
  const shown = frames.filter(({ framework }) => !framework);
  return shown.length === 0
    ? { shown: frames, hidden: 0 }
    : { shown, hidden: frames.length - shown.length };
}

/** Whether `frames` would only repeat the excerpt's heading. */
export function repeatsExcerpt(
  frames: readonly MappedFrame[],
  excerpt: Excerpt | null,
): boolean {
  const [first] = frames;
  return (
    excerpt !== null &&
    frames.length === 1 &&
    first?.name === null &&
    first.location === excerpt.location
  );
}

/** The line that stands for `count` frames left out. */
export function describeHidden(count: number): string {
  return `… ${count} framework ${count === 1 ? "frame" : "frames"}`;
}

/** `frame` as one line. */
export function describeFrame({ name, location, note }: MappedFrame): string {
  const place = location === null ? note : describeLocation(location);
  if (name === null) return location === null ? (note ?? "") : `at ${place}`;
  return place === null ? `at ${name}` : `at ${name} (${place})`;
}

/** `file:line:column`, which terminals and editors open. */
export function describeLocation(location: SourceLocation): string {
  return `${location.file}:${location.line}:${location.column}`;
}

interface PositionedFrame {
  readonly frame: MappedFrame;
  /** Where in the sources it is, if the map of its script says. */
  readonly origin: OriginalPosition | null;
  /** The script it is in, if that is known. Another one can have another text of the file. */
  readonly script: BundleMap | undefined;
}

function mapStack(
  lines: readonly string[],
  context: MappingContext,
): PositionedFrame[] {
  return mapFrames(
    lines
      .filter((line) => line.trim() !== "")
      .map(
        (line) =>
          parseFrame(line, context.scripts) ?? {
            name: null,
            position: null,
            note: line.trim(),
          },
      ),
    context,
  );
}

function mapFrames(
  frames: readonly EngineFrame[],
  { scripts, sources }: MappingContext,
): PositionedFrame[] {
  let callerIsFramework = false;
  return frames
    .toReversed()
    .map(({ name, position, note }) => {
      const script = position === null ? undefined : scripts.get(position.file);
      const origin =
        position === null ? null : (script?.locate(position) ?? null);
      // A native function belongs to whoever called it, and what the bundler put into the
      // bundle has no source.
      const framework =
        note === "native"
          ? callerIsFramework
          : origin === null
            ? script !== undefined || position?.file === HOST_SCRIPT
            : sources.isFramework(origin.file);
      callerIsFramework = framework;
      if (position !== null && script?.isRefreshRuntime(position))
        return { frame: { ...REFRESH_FRAME, framework }, origin, script };
      const place = origin ?? position;
      const location =
        place === null
          ? null
          : {
              file: sources.display(place.file),
              line: place.line,
              column: place.column,
            };
      return { frame: { name, location, note, framework }, origin, script };
    })
    .toReversed();
}

/** The source at the first place in the app, or at the first place at all. */
function excerptFor(
  frames: readonly PositionedFrame[],
  { sources }: MappingContext,
): Excerpt | null {
  const located = frames.filter(({ origin }) => origin !== null);
  const { frame, origin, script } =
    located.find(({ frame: { framework } }) => !framework) ?? located[0] ?? {};
  if (!frame?.location || !origin) return null;
  const text = script?.sourceText(origin.file) ?? sources.read(origin.file);
  return text === null ? null : excerptOf(text, frame.location);
}

/** One line of a text that looks like a frame. */
interface TextFrame {
  readonly line: string;
  readonly frame: EngineFrame;
  /** What follows the frame, such as the bracket of an inspected object. */
  readonly suffix: string;
}

function parseTextFrame(
  line: string,
  { scripts }: MappingContext,
): TextFrame | null {
  const whole = parseFrame(line, scripts);
  if (whole !== null) return { line, frame: whole, suffix: "" };
  if (!line.trimStart().startsWith("at ")) return null;
  const end = /(?::\d{1,9}:\d{1,9}|<anonymous>|native|missing)\)/.exec(line);
  if (end === null) return null;
  const length = end.index + end[0].length;
  const frame = parseFrame(line.slice(0, length), scripts);
  return frame === null ? null : { line, frame, suffix: line.slice(length) };
}

function mapRun(
  run: readonly TextFrame[],
  context: MappingContext,
): MappedLine[] {
  const { scripts } = context;
  if (
    !run.some(
      ({ frame: { position } }) =>
        position !== null && scripts.has(position.file),
    )
  )
    return run.map(({ line }) => ({ text: line, dimmed: false }));
  const frames = mapFrames(
    run.map(({ frame }) => frame),
    context,
  ).map(({ frame }) => frame);
  const { shown, hidden } = visibleFrames(frames);
  const lines = shown.map((frame) => ({
    text: `    ${describeFrame(frame)}`,
    dimmed: false,
  }));
  if (hidden > 0)
    lines.push({ text: `    ${describeHidden(hidden)}`, dimmed: true });
  // Whatever closed the text after its last frame still closes it.
  const suffix = run.map((frame) => frame.suffix).join("");
  if (suffix !== "") lines.push({ text: suffix, dimmed: false });
  return lines;
}

function joined(lines: readonly MappedLine[]): string {
  return lines.map(({ text }) => text).join("\n");
}

function buildLocation(location: NonNullable<Message["location"]>) {
  const { file, line, column, lineText } = location;
  return {
    file,
    line,
    // esbuild counts UTF-8 bytes from 0.
    column: Buffer.from(lineText).subarray(0, column).toString().length + 1,
  };
}

/** The lines around a message, if the file still holds the line esbuild saw. */
function buildExcerpt(
  lineText: string,
  location: SourceLocation,
  sources: AppSources,
): Excerpt | null {
  const around = excerptOf(sources.read(location.file) ?? "", location);
  if (around?.lines[location.line - around.firstLine] === lineText)
    return around;
  const alone = excerptOf(lineText, { ...location, line: 1 });
  return alone === null
    ? null
    : { ...alone, location, firstLine: location.line };
}
