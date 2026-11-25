import { constants } from "node:os";
import {
  type ConsoleLevel,
  LINE_PROTOCOL,
  parseRunnerLine,
  type RunnerCommand,
  type RunnerLine,
  type RunnerVersions,
} from "./lines.js";
import type { FailureLine, MappedError } from "./mapped-error.js";
import type { TansyPackage } from "./tansy-package.js";

// The whole of `tansy dev`'s decision making, with no process, file or timer in it.
// `advance` is a pure function from a state and one input to the next state and a list
// of outputs; `dev.ts` turns the outside world into inputs and carries the outputs out.

/** A signal that asks the command to end. */
export type EndSignal = "SIGINT" | "SIGTERM" | "SIGHUP";

/** Something that happened. Builds are numbered in the order they started. */
export type SessionInput =
  | { readonly type: "build_started"; readonly build: number }
  | {
      readonly type: "build_succeeded";
      readonly build: number;
      /** Absolute path of the written bundle. */
      readonly bundle: string;
      /** Absolute path of the app's asset directory, if it has one. */
      readonly assets: string | null;
      readonly milliseconds: number;
      readonly warnings: readonly MappedError[];
    }
  | {
      readonly type: "build_failed";
      readonly build: number;
      /** Errors, then warnings. */
      readonly errors: readonly MappedError[];
    }
  | { readonly type: "runner_line"; readonly line: string }
  | { readonly type: "runner_failed"; readonly message: string }
  | {
      readonly type: "runner_exited";
      readonly code: number | null;
      readonly signal: string | null;
    }
  | { readonly type: "key"; readonly key: string }
  | { readonly type: "signal"; readonly signal: EndSignal }
  /** The runner did not exit soon after `stop_runner`. */
  | { readonly type: "grace_expired" };

/** Something to do, in order. */
export type SessionOutput =
  | { readonly type: "send"; readonly command: RunnerCommand }
  | { readonly type: "print"; readonly text: string }
  | { readonly type: "print_error"; readonly text: string }
  /** Print something positioned in the sources already. */
  | { readonly type: "show"; readonly error: MappedError }
  /** Map a failure through the map of `bundle` and print it. */
  | {
      readonly type: "show_failure";
      readonly line: FailureLine;
      /** The bundle of the session that failed; `null` if it is no longer known. */
      readonly bundle: string | null;
    }
  /** Map the stacks in a console text through the map of `bundle` and print it. */
  | {
      readonly type: "show_console";
      readonly level: ConsoleLevel;
      readonly text: string;
      readonly bundle: string | null;
    }
  /** The runner will not read the bundle file again. */
  | { readonly type: "remove"; readonly bundle: string }
  /** Close the runner's stdin and report `grace_expired` if it stays alive. */
  | { readonly type: "stop_runner" }
  | { readonly type: "kill_runner" }
  /** Nothing follows this output. */
  | { readonly type: "exit"; readonly code: number };

/** How many sessions back a late failure still finds its bundle. */
const RECENT_SESSIONS = 4;

/** A bundle sent to the runner under a session number. */
interface Load {
  readonly session: number;
  readonly bundle: string;
}

/** Where one `tansy dev` run stands. */
export interface SessionState {
  /** The entry as printed. */
  readonly entry: string;
  /** The runner binary as printed. */
  readonly runnerPath: string;
  /** The `tansy` the app is bundled with, if it resolves one. */
  readonly tansy: TansyPackage | null;
  /** Whether a person can press keys. */
  readonly interactive: boolean;
  /** `greeted` after a valid `hello`, `ready` once loads are accepted. */
  readonly runner: "starting" | "greeted" | "ready";
  /** The number of the newest build that started. */
  readonly newestBuild: number;
  /** Whether the newest finished build failed. */
  readonly failing: boolean;
  /** The bundle of the newest build that succeeded. */
  readonly newest: string | null;
  readonly assets: string | null;
  /** `newest` still has to be sent. */
  readonly wanted: boolean;
  readonly lastSession: number;
  /** Loads the runner has not answered, oldest first. */
  readonly unanswered: readonly Load[];
  readonly running: Load | null;
  /** What `running` replaced; a late report may still name it. */
  readonly previous: Load | null;
  /** The newest loads, oldest first; their bundles may be gone. */
  readonly recent: readonly Load[];
  /** The exit code once the command is ending. */
  readonly closing: number | null;
  readonly exited: boolean;
}

/** The next state and what to do on the way there. */
export interface Step {
  readonly state: SessionState;
  readonly outputs: readonly SessionOutput[];
}

/** The state before anything happened. */
export function initialState(options: {
  readonly entry: string;
  readonly runnerPath: string;
  readonly tansy: TansyPackage | null;
  readonly interactive: boolean;
}): SessionState {
  return {
    ...options,
    runner: "starting",
    newestBuild: 0,
    failing: false,
    newest: null,
    assets: null,
    wanted: false,
    lastSession: 0,
    unanswered: [],
    running: null,
    previous: null,
    recent: [],
    closing: null,
    exited: false,
  };
}

/** Applies one input. After an `exit` output every input is ignored. */
export function advance(state: SessionState, input: SessionInput): Step {
  if (state.exited) return { state, outputs: [] };
  switch (input.type) {
    case "build_started":
      return only({ ...state, newestBuild: input.build });
    case "build_succeeded":
      return buildSucceeded(state, input);
    case "build_failed":
      return buildFailed(state, input);
    case "runner_line":
      return runnerLine(state, input.line);
    case "runner_failed":
      return exit(
        state,
        state.closing ?? 1,
        printError(`Cannot start the runner: ${input.message}`),
      );
    case "runner_exited":
      return runnerExited(state, input);
    case "key":
      return key(state, input.key);
    case "signal":
      return close(state, 128 + constants.signals[input.signal]);
    case "grace_expired":
      return state.closing === null
        ? only(state)
        : exit(
            state,
            state.closing,
            printError("The runner did not stop; it was killed."),
            { type: "kill_runner" },
          );
  }
}

function buildSucceeded(
  state: SessionState,
  input: Extract<SessionInput, { type: "build_succeeded" }>,
): Step {
  // A newer build has started, or the command is ending: nobody will load this bundle.
  if (input.build < state.newestBuild || state.closing !== null)
    return only(state, { type: "remove", bundle: input.bundle });
  return flush(
    state,
    {
      ...state,
      failing: false,
      newest: input.bundle,
      assets: input.assets,
      wanted: true,
    },
    print(`Built ${state.entry} in ${Math.round(input.milliseconds)} ms.`),
    ...input.warnings.map(show),
  );
}

function buildFailed(
  state: SessionState,
  input: Extract<SessionInput, { type: "build_failed" }>,
): Step {
  if (input.build < state.newestBuild || state.closing !== null)
    return only(state);
  return only(
    { ...state, failing: true },
    ...input.errors.map(show),
    printError(
      state.newest === null
        ? "The build failed. Waiting for a fix."
        : "The build failed. The window keeps the last working version.",
    ),
  );
}

function runnerLine(state: SessionState, text: string): Step {
  const line = parseRunnerLine(text);
  if (line === null) return only(state, print(text));
  if (line.type === "hello") return hello(state, line);
  if (state.runner === "starting" && state.closing === null)
    return close(
      state,
      1,
      printError(
        `The runner ${state.runnerPath} sent "${line.type}" before "hello"; it does not speak line protocol ${LINE_PROTOCOL}.`,
      ),
    );
  const answered = "session" in line ? answer(state, line) : state;
  switch (line.type) {
    case "window":
      return flush(state, { ...state, runner: "ready" });
    case "started":
    case "applied":
    case "bye":
      return flush(state, answered);
    case "loaded":
      return flush(
        state,
        answered,
        print(`${line.session === 1 ? "Loaded" : "Reloaded"} ${state.entry}.`),
      );
    case "load_failed":
      return flush(
        state,
        answered,
        printError(
          `The runner could not load the bundle: ${shown(line.message, line.truncated)}`,
        ),
      );
    case "console":
      return flush(state, answered, {
        type: "show_console",
        level: line.level,
        text: shown(line.text, line.truncated),
        bundle: bundleOf(answered, line.session),
      });
    case "exception":
    case "stopped":
      return flush(state, answered, {
        type: "show_failure",
        line,
        bundle: bundleOf(answered, line.session),
      });
    case "diagnostic":
      return only(
        state,
        printError(`[runner] ${shown(line.text, line.truncated)}`),
      );
  }
}

function hello(
  state: SessionState,
  line: Extract<RunnerLine, { readonly type: "hello" }>,
): Step {
  if (line.lineProtocol !== LINE_PROTOCOL)
    return close(
      state,
      1,
      printError(
        `The runner ${state.runnerPath} speaks line protocol ${line.lineProtocol}, this tansy-cli speaks ${LINE_PROTOCOL}; install matching versions.`,
      ),
    );
  const mismatch = versionMismatch(state, line.versions);
  if (mismatch !== null) return close(state, 1, printError(mismatch));
  return only(
    state.runner === "starting" ? { ...state, runner: "greeted" } : state,
  );
}

/** Why the runner cannot run bundles of the app's `tansy`; `null` if it can. */
function versionMismatch(
  { runnerPath, tansy }: SessionState,
  runner: RunnerVersions | null,
): string | null {
  if (
    tansy === null ||
    (runner?.protocol === tansy.protocol &&
      runner.hostInterface === tansy.hostInterface)
  )
    return null;
  const speaks =
    runner === null
      ? `The runner ${runnerPath} does not say which protocol it speaks`
      : `The runner ${runner.runner} at ${runnerPath} speaks protocol ${runner.protocol} with host interface ${runner.hostInterface}`;
  return `${speaks}, but tansy ${tansy.version} in ${tansy.directory} needs protocol ${tansy.protocol} with host interface ${tansy.hostInterface}; install tansy and tansy-cli of the same release, or pass a matching runner with --runner <path>.`;
}

/**
 * Settles every unanswered load up to the one `line` reports on. Reports on older sessions
 * change nothing.
 */
function answer(
  state: SessionState,
  line: Extract<RunnerLine, { readonly session: number }>,
): SessionState {
  const load = state.unanswered.find(
    (unanswered) => unanswered.session === line.session,
  );
  if (load === undefined) return state;
  const unanswered = state.unanswered.filter(
    (other) => other.session > load.session,
  );
  return line.type === "load_failed"
    ? { ...state, unanswered }
    : { ...state, unanswered, running: load, previous: state.running };
}

/** The bundle of a session that runs, ran a short while ago or is about to run. */
function bundleOf(state: SessionState, session: number): string | null {
  const loads = [state.running, state.previous, ...state.recent];
  return loads.find((load) => load?.session === session)?.bundle ?? null;
}

function runnerExited(
  state: SessionState,
  input: Extract<SessionInput, { type: "runner_exited" }>,
): Step {
  if (state.closing !== null) return exit(state, state.closing);
  if (input.code === 0 && state.runner === "ready")
    return exit(state, 0, print("The window was closed."));
  const how =
    input.signal === null
      ? `exited with code ${input.code}`
      : `was killed by ${input.signal}`;
  return exit(
    state,
    1,
    printError(
      state.runner === "ready"
        ? `The runner crashed: it ${how}.`
        : `The runner ${state.runnerPath} ${how} before it opened a window.`,
    ),
  );
}

function key(state: SessionState, pressed: string): Step {
  if (!state.interactive) return only(state);
  switch (pressed) {
    case "r":
      return reload(state);
    case "q":
    case "\u0003": // Ctrl-C: in raw mode the terminal sends the byte, not the signal.
      return close(state, 0);
    default:
      return only(state);
  }
}

function reload(state: SessionState): Step {
  if (state.closing !== null) return only(state);
  if (state.newest === null)
    return only(state, print("Nothing to reload yet."));
  if (state.runner !== "ready") return only(state);
  // A person asked, so a load the runner has not answered does not hold this one back.
  return send(
    state,
    state,
    ...(state.failing
      ? [print("The build is failing; reloading the last working version.")]
      : []),
  );
}

/** Begins an orderly end; a second request kills the runner. */
function close(
  state: SessionState,
  code: number,
  ...outputs: readonly SessionOutput[]
): Step {
  return state.closing === null
    ? only(
        { ...state, closing: code },
        ...outputs,
        { type: "send", command: { type: "quit" } },
        { type: "stop_runner" },
      )
    : exit(state, state.closing, ...outputs, { type: "kill_runner" });
}

/**
 * Sends the newest bundle if it is wanted, the runner accepts loads and it has answered the
 * last one, so saves that arrive meanwhile become one load.
 */
function flush(
  before: SessionState,
  state: SessionState,
  ...outputs: readonly SessionOutput[]
): Step {
  return state.wanted &&
    state.runner === "ready" &&
    state.unanswered.length === 0 &&
    state.closing === null
    ? send(before, state, ...outputs)
    : only(state, ...outputs, ...removals(before, state));
}

/** Sends the newest bundle under the next session number. */
function send(
  before: SessionState,
  state: SessionState,
  ...outputs: readonly SessionOutput[]
): Step {
  const { newest, assets } = state;
  if (newest === null) return only(state, ...outputs);
  const session = state.lastSession + 1;
  const load: Load = { session, bundle: newest };
  const after: SessionState = {
    ...state,
    wanted: false,
    lastSession: session,
    unanswered: [...state.unanswered, load],
    recent: [...state.recent, load].slice(-RECENT_SESSIONS),
  };
  return only(
    after,
    ...outputs,
    {
      type: "send",
      command: {
        type: "load",
        session,
        bundle: newest,
        ...(assets === null ? {} : { assets }),
      },
    },
    ...removals(before, after),
  );
}

/** The bundles `before` needed and `after` does not. */
function removals(before: SessionState, after: SessionState): SessionOutput[] {
  const kept = needed(after);
  return [...needed(before)]
    .filter((bundle) => !kept.has(bundle))
    .map((bundle) => ({ type: "remove", bundle }));
}

/** Bundles the runner may still read, or whose source map a report may still need. */
function needed(state: SessionState): Set<string> {
  const bundles = new Set(state.unanswered.map((load) => load.bundle));
  for (const bundle of [
    state.newest,
    state.running?.bundle,
    state.previous?.bundle,
  ])
    if (typeof bundle === "string") bundles.add(bundle);
  return bundles;
}

function exit(
  state: SessionState,
  code: number,
  ...outputs: readonly SessionOutput[]
): Step {
  return only({ ...state, exited: true }, ...outputs, { type: "exit", code });
}

function only(state: SessionState, ...outputs: readonly SessionOutput[]): Step {
  return { state, outputs };
}

function print(text: string): SessionOutput {
  return { type: "print", text };
}

function printError(text: string): SessionOutput {
  return { type: "print_error", text };
}

function show(error: MappedError): SessionOutput {
  return { type: "show", error };
}

function shown(text: string, truncated: boolean): string {
  return truncated ? `${text} … (cut by the runner)` : text;
}
