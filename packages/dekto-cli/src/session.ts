import { constants } from "node:os";
import { buildNotice } from "./build-notice.js";
import type { DektoPackage } from "./dekto-package.js";
import {
  type ConsoleLevel,
  LINE_PROTOCOL,
  parseRunnerLine,
  type RunnerCommand,
  type RunnerLine,
  type RunnerVersions,
} from "./lines.js";
import type { FailureLine, MappedError } from "./mapped-error.js";
import {
  type ModuleVersions,
  moduleProblem,
  runnerModulesText,
} from "./native-modules.js";
import type { Outcome, Reload } from "./refresh-runtime/contract.js";

// The whole of `dekto dev`'s decision making, with no process, file or timer in it.
// `advance` is a pure function from a state and one input to the next state and a list
// of outputs; `dev.ts` turns the outside world into inputs and carries the outputs out.
//
// With Fast Refresh (docs/decisions/HOT-1.md) a good build can go to the running app as a patch
// that keeps its state. That is one exchange at a time:
//
//   the patch  →  `refreshed`, and its result says that it counts
//   SETTLE_SCRIPT, until it answers `settled`  →  "Refreshed …"
//
// `refreshed` alone is no success. The engine says it when the script and its microtasks are
// done, and an error that React could not give to a boundary is thrown by a task of its own
// after that. The settle script queues a task and says when that one has run. Tasks of that kind
// run in the order they were queued, so by then every one the patch queued has run too, and its
// exception is on a line before the answer. Two things can still come later: what the new code
// puts off further, with a timer say, and the `stopped` of a batch that the window refuses, for
// which JavaScript never waits. Either is shown as any failure is, under the line that was
// printed. Whatever else becomes of a patch, and no answer in time, is a full load that names
// the reason, or the error path if the session failed.

/** How long a refresh may take from its patch to the last answer of the settle script. */
export const REFRESH_PATIENCE_MILLISECONDS = 2_000;

/**
 * How much text of patches one session takes, since React keeps the components of each. The
 * next patch is a full load instead.
 */
export const REFRESH_BUDGET_BYTES = 64 * 1024 * 1024;

const SETTLED = "settled";
const SETTLING = "settling";

/**
 * The refresh script that says whether the tasks queued before its first run have run. A
 * session is asked again only after it said `settled`, so the global is of one refresh.
 */
export const SETTLE_SCRIPT = `(() => {
  const scope = globalThis;
  const known = scope.__dektoSettling;
  if (known === undefined) {
    const settling = (scope.__dektoSettling = { done: false });
    setImmediate(() => {
      settling.done = true;
    });
  } else if (known.done) {
    scope.__dektoSettling = undefined;
    return "${SETTLED}";
  }
  return "${SETTLING}";
})();
`;

/** A signal that asks the command to end. */
export type EndSignal = "SIGINT" | "SIGTERM" | "SIGHUP";

/** A script that brings an app to a build without a new session. */
export interface Patch {
  /** Absolute path of the written script. */
  readonly bundle: string;
  /** The number of the build whose full script the app must have been loaded with. */
  readonly base: number;
  /** The size of the script. */
  readonly bytes: number;
  /** Absolute path of a file that holds {@link SETTLE_SCRIPT}. */
  readonly settle: string;
}

/**
 * What Fast Refresh made of a build. Unless it is unavailable, the bundle of the build is the
 * full script that later patches can name as their base.
 */
export type BuildRefresh =
  | Patch
  /**
   * There is no patch. The reason is a sentence without its full stop, or `null` if there was
   * nothing to compare the build with.
   */
  | { readonly reload: string | null }
  /** The app, or this installation, cannot refresh at all, for a reason of the same form. */
  | { readonly unavailable: string };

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
      /** Absent without Fast Refresh: every save is a load. */
      readonly refresh?: BuildRefresh;
    }
  | {
      readonly type: "build_failed";
      readonly build: number;
      /** Errors, then warnings. */
      readonly errors: readonly MappedError[];
    }
  | { readonly type: "watch_failed"; readonly message: string }
  | {
      readonly type: "screen_built";
      readonly screen: number;
      /** Absolute path of the written bundle. */
      readonly bundle: string;
    }
  | {
      readonly type: "screen_failed";
      readonly screen: number;
      readonly message: string;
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
  /** The time of `start_refresh_timer` is over. It may come after the refresh has ended. */
  | { readonly type: "refresh_expired"; readonly refresh: number }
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
  /** Get ready to build error screens; nothing depends on it. */
  | { readonly type: "prepare_screen" }
  /** Build the error screen that shows `problem` and report `screen_built` or `screen_failed`. */
  | {
      readonly type: "build_screen";
      readonly screen: number;
      readonly problem: Problem;
    }
  /** The runner will not read the bundle file again, or the patch does not run. */
  | { readonly type: "remove"; readonly bundle: string }
  /** The app runs with the code of this patch from now on (`BundleFiles.patchCounts`). */
  | { readonly type: "patch_counts"; readonly bundle: string }
  /** Report `refresh_expired` after this time. It takes the place of the timer before. */
  | {
      readonly type: "start_refresh_timer";
      readonly refresh: number;
      readonly milliseconds: number;
    }
  /** Close the runner's stdin and report `grace_expired` if it stays alive. */
  | { readonly type: "stop_runner" }
  | { readonly type: "kill_runner" }
  /** Nothing follows this output. */
  | { readonly type: "exit"; readonly code: number };

/** How many sessions back a late failure still finds its bundle. */
const RECENT_SESSIONS = 4;

/** A failure of a session, with its bundle if that is still known. */
export interface SessionFailure {
  readonly line: FailureLine;
  readonly bundle: string | null;
}

/** What an error screen shows. */
export type Problem =
  | { readonly type: "build"; readonly errors: readonly MappedError[] }
  | ({ readonly type: "failure" } & SessionFailure);

/** A bundle of the app, or of an error screen. */
interface Target {
  readonly kind: "app" | "screen";
  readonly bundle: string;
  /** The number of its build, if it is a full script that patches can have as their base. */
  readonly base?: number;
}

/** A bundle that still has to be sent, and what Fast Refresh made of its build. */
interface Wanted extends Target {
  readonly refresh?: BuildRefresh;
}

/** A bundle sent to the runner under a session number. */
interface Load extends Target {
  readonly session: number;
  /** Why the app was not refreshed instead, if there is something to say. */
  readonly reason?: string;
}

/** The refresh of the running session that has not ended. */
interface Refreshing {
  readonly session: number;
  /** The number of its patch, which its timer has too. */
  readonly refresh: number;
  readonly patch: string;
  readonly settle: string;
  /**
   * The number of the script that has no answer: the patch, or a settle script after it. `null`
   * once the session has failed and only the line that says why is to come.
   */
  readonly asked: number | null;
  /** What the patch did, once it counts. */
  readonly done: Refreshed | null;
}

/** The registry's answer to a patch that counts. */
type Refreshed = Extract<Outcome, { readonly refreshed: unknown }>;

/** Where one `dekto dev` run stands. */
export interface SessionState {
  /** The entry as printed. */
  readonly entry: string;
  /** The runner binary as printed. */
  readonly runnerPath: string;
  /** The `@dekto/core` the app is bundled with, if it resolves one. */
  readonly dekto: DektoPackage | null;
  /** The native modules package.json `"dekto".native` needs; none without it. */
  readonly needs: ModuleVersions;
  /** Whether a person can press keys. */
  readonly interactive: boolean;
  /** `greeted` after a valid `hello`, `ready` once loads are accepted. */
  readonly runner: "starting" | "greeted" | "ready";
  /** The number of the newest build that started. */
  readonly newestBuild: number;
  /** What the window can say of the newest finished build: `null` unless that failed. */
  readonly failing: string | null;
  /** The bundle of the newest build that succeeded. */
  readonly newest: Target | null;
  readonly assets: string | null;
  /** The bundle that still has to be sent. */
  readonly wanted: Wanted | null;
  /** Whether the runner takes `refresh` lines. */
  readonly takesRefreshes: boolean;
  /** Whether the runner takes `notice` lines. */
  readonly takesNotices: boolean;
  /** The notice that is up, and over which session. A new session starts without one. */
  readonly notice: { readonly session: number; readonly text: string } | null;
  /** Why the newest build that was sent could not refresh at all, which was said. */
  readonly unavailable: string | null;
  readonly refreshing: Refreshing | null;
  /** The number of the newest `refresh` line. */
  readonly lastRefresh: number;
  /** How much text of patches a session got. */
  readonly patched: { readonly session: number; readonly bytes: number };
  /** The newest session in which a refresh went wrong. It is not trusted with another. */
  readonly spent: number;
  /** The newest session whose script has completed. */
  readonly loaded: number;
  /** The number of the newest error screen that was asked for. */
  readonly newestScreen: number;
  /** The error screen that is being built, unless it is no longer of use. */
  readonly screen: number | null;
  /** Whether it was said that error screens cannot be built, and none was since. */
  readonly screenless: boolean;
  /** The newest session of a screen that failed itself. */
  readonly brokenScreen: number;
  /** The first failure of the newest session of the app that failed while it ran. */
  readonly failure: (SessionFailure & { readonly screened: boolean }) | null;
  /** Whether the app has been loaded. */
  readonly loadedOnce: boolean;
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
  readonly dekto: DektoPackage | null;
  readonly needs: ModuleVersions;
  readonly interactive: boolean;
}): SessionState {
  return {
    ...options,
    runner: "starting",
    newestBuild: 0,
    failing: null,
    newest: null,
    assets: null,
    wanted: null,
    takesRefreshes: false,
    takesNotices: false,
    notice: null,
    unavailable: null,
    refreshing: null,
    lastRefresh: 0,
    patched: { session: 0, bytes: 0 },
    spent: 0,
    loaded: 0,
    newestScreen: 0,
    screen: null,
    screenless: false,
    brokenScreen: 0,
    failure: null,
    loadedOnce: false,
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
  return state.exited ? only(state) : notify(decide(state, input));
}

/**
 * Has the window say that the build fails while the app runs on, and stop saying it. A load on
 * its way to the window takes the notice with the session it is over.
 */
function notify({ state, outputs }: Step): Step {
  const { running, unanswered } = state;
  if (
    !state.takesNotices ||
    running === null ||
    unanswered.length > 0 ||
    state.closing !== null ||
    state.exited
  )
    return { state, outputs };
  const { session } = running;
  const before =
    state.notice?.session === session ? state.notice.text : undefined;
  const text =
    runsWell(state) && !hasScreenAhead(state)
      ? (state.failing ?? undefined)
      : undefined;
  if (text === before) return { state, outputs };
  const command = {
    type: "notice",
    session,
    ...(text === undefined ? {} : { text }),
  } as const;
  return only(
    { ...state, notice: text === undefined ? null : { session, text } },
    ...outputs,
    { type: "send", command },
  );
}

function decide(state: SessionState, input: SessionInput): Step {
  switch (input.type) {
    case "build_started":
      return only({ ...state, newestBuild: input.build });
    case "build_succeeded":
      return buildSucceeded(state, input);
    case "build_failed":
      return buildFailed(state, input);
    case "watch_failed":
      return only(
        state,
        printError(
          `Cannot watch for changes (${input.message}); restart dekto dev to see them.`,
        ),
      );
    case "screen_built":
      return screenBuilt(state, input);
    case "screen_failed":
      return screenFailed(state, input);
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
    case "refresh_expired":
      return refreshExpired(state, input.refresh);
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

/**
 * The number of the build whose full script the app was loaded with, or will have been once the
 * runner has answered. `null` if that is another script, or none. A patch is made for it.
 */
export function baseOf({ unanswered, running }: SessionState): number | null {
  return (unanswered.at(-1) ?? running)?.base ?? null;
}

function buildSucceeded(
  state: SessionState,
  input: Extract<SessionInput, { type: "build_succeeded" }>,
): Step {
  const { build, bundle, assets, refresh } = input;
  // A newer build has started, or the command is ending: nobody will load this bundle.
  if (build < state.newestBuild || state.closing !== null)
    return only(
      state,
      ...[patchOf(input), bundle].flatMap((path) =>
        path === null ? [] : [{ type: "remove", bundle: path } as const],
      ),
    );
  const newest: Target = {
    kind: "app",
    bundle,
    ...(refresh === undefined || "unavailable" in refresh
      ? {}
      : { base: build }),
  };
  return flush(
    state,
    {
      ...state,
      failing: null,
      newest,
      assets,
      wanted: { ...newest, ...(refresh === undefined ? {} : { refresh }) },
      screen: null,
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
  const errors = input.errors.filter(({ kind }) => kind !== "warning");
  const failing = { ...state, failing: buildNotice(errors[0] ?? null) };
  const staysUp = canRefresh(state) && !hasScreenAhead(state);
  const outputs = [
    ...input.errors.map(show),
    printError(
      staysUp
        ? "The build failed. The app keeps running; waiting for a fix."
        : "The build failed. Waiting for a fix.",
    ),
  ];
  return errors.length === 0 || staysUp
    ? only(failing, ...outputs)
    : askForScreen(state, failing, { type: "build", errors }, ...outputs);
}

/** Whether a fix can reach the running app as a patch, so that its state is worth keeping. */
function canRefresh(state: SessionState): boolean {
  const { running } = state;
  return (
    state.takesRefreshes &&
    running?.base !== undefined &&
    running.session !== state.spent &&
    runsWell(state)
  );
}

/** Whether the app has the window, its script has completed and it did not fail. */
function runsWell(state: SessionState): boolean {
  const { running } = state;
  return (
    running?.kind === "app" &&
    running.session === state.loaded &&
    !hasFailed(state) &&
    state.refreshing?.asked !== null &&
    state.unanswered.length === 0
  );
}

/** Whether the app that runs gives its place to an error screen. */
function hasScreenAhead({ screen, wanted }: SessionState): boolean {
  return screen !== null || wanted?.kind === "screen";
}

/** Whether the app that runs failed. */
function hasFailed({ running, failure }: SessionState): boolean {
  return running !== null && failure?.line.session === running.session;
}

/** Has the error screen that shows `problem` built, in place of any that waits. */
function askForScreen(
  before: SessionState,
  state: SessionState,
  problem: Problem,
  ...outputs: readonly SessionOutput[]
): Step {
  const screen = state.newestScreen + 1;
  const after: SessionState = {
    ...state,
    newestScreen: screen,
    screen,
    // A newer bundle of the app is still sent first: it is what `r` reloads.
    wanted: state.wanted?.kind === "screen" ? null : state.wanted,
  };
  return only(
    after,
    ...outputs,
    { type: "build_screen", screen, problem },
    ...removals(before, after),
  );
}

function screenBuilt(
  state: SessionState,
  input: Extract<SessionInput, { type: "screen_built" }>,
): Step {
  // The app was rebuilt or reloaded meanwhile, or failed again, or the command is ending.
  if (input.screen !== state.screen || state.closing !== null)
    return only(state, { type: "remove", bundle: input.bundle });
  return flush(state, {
    ...state,
    screen: null,
    screenless: false,
    wanted: { kind: "screen", bundle: input.bundle },
  });
}

function screenFailed(
  state: SessionState,
  input: Extract<SessionInput, { type: "screen_failed" }>,
): Step {
  if (input.screen !== state.screen || state.closing !== null)
    return only(state);
  return flush(
    state,
    { ...state, screen: null, screenless: true },
    ...(state.screenless
      ? []
      : [
          printError(
            `The error screen cannot be built (${input.message}); errors are shown in the terminal only.`,
          ),
        ]),
  );
}

function runnerLine(state: SessionState, text: string): Step {
  const line = parseRunnerLine(text);
  if (line === null) return only(state, print(text));
  // It does not settle the load of the session it names.
  if (line.type === "refreshed" || line.type === "refresh_failed")
    return line.refresh > state.lastRefresh
      ? // Nobody asked for it, as for free text.
        only(state, print(text))
      : refreshAnswered(state, line);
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
    // The menu is there without a terminal too, so this is not the key's way in.
    case "reload":
      return reload(state);
    case "window":
      return flush(state, { ...state, runner: "ready" });
    case "started":
    case "applied":
    case "bye":
      return flush(state, answered);
    case "loaded":
      return sessionLoaded(state, answered, line.session);
    case "load_failed":
      return flush(
        state,
        answered,
        printError(
          `The runner could not load the ${kindOf(state, line.session) === "screen" ? "error screen" : "bundle"}: ${shown(line.message, line.truncated)}`,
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
      return sessionFailed(state, answered, line);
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
        `The runner ${state.runnerPath} speaks line protocol ${line.lineProtocol}, this dekto-cli speaks ${LINE_PROTOCOL}; install matching versions.`,
      ),
    );
  const mismatch = versionMismatch(state, line.versions);
  if (mismatch !== null) return close(state, 1, printError(mismatch));
  const unmet = moduleProblem(
    state.needs,
    line.modules,
    line.versions === null
      ? `The runner ${state.runnerPath}`
      : `The runner ${line.versions.runner} at ${state.runnerPath}`,
  );
  if (unmet !== null) return close(state, 1, printError(`${unmet}.`));
  // A runner says hello once; one that says it again is not named again.
  if (state.runner !== "starting") return only(state);
  const modules = runnerModulesText(line.modules);
  return only(
    {
      ...state,
      runner: "greeted",
      takesRefreshes: line.takesRefreshes,
      takesNotices: line.takesNotices,
    },
    ...(modules === null ? [] : [print(modules)]),
  );
}

/** Why the runner cannot run bundles of the app's `@dekto/core`; `null` if it can. */
function versionMismatch(
  { runnerPath, dekto }: SessionState,
  runner: RunnerVersions | null,
): string | null {
  if (
    dekto === null ||
    (runner?.protocol === dekto.protocol &&
      runner.hostInterface === dekto.hostInterface)
  )
    return null;
  const speaks =
    runner === null
      ? `The runner ${runnerPath} does not say which protocol it speaks`
      : `The runner ${runner.runner} at ${runnerPath} speaks protocol ${runner.protocol} with host interface ${runner.hostInterface}`;
  return `${speaks}, but @dekto/core ${dekto.version} in ${dekto.directory} needs protocol ${dekto.protocol} with host interface ${dekto.hostInterface}; install @dekto/core and dekto-cli of the same release, or pass a matching runner with --runner <path>.`;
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
  return loadOf(state, session)?.bundle ?? null;
}

/** Whether a session is the app's or an error screen's, by the same memory. */
function kindOf(state: SessionState, session: number): Target["kind"] {
  return loadOf(state, session)?.kind ?? "app";
}

function loadOf(state: SessionState, session: number): Load | null {
  const loads = [state.running, state.previous, ...state.recent];
  return loads.find((load) => load?.session === session) ?? null;
}

function sessionLoaded(
  before: SessionState,
  answered: SessionState,
  session: number,
): Step {
  const state =
    answered.running?.session === session
      ? { ...answered, loaded: session }
      : answered;
  // A script that throws has completed too.
  if (
    kindOf(state, session) === "screen" ||
    state.failure?.line.session === session
  )
    return flush(before, state);
  const reason = loadOf(state, session)?.reason;
  return flush(
    before,
    { ...state, loadedOnce: true },
    print(
      state.loadedOnce
        ? `Reloaded ${state.entry}${reason === undefined ? "" : `: ${reason}`}.`
        : `Loaded ${state.entry}.`,
    ),
    ...(state.loadedOnce || state.newestScreen > 0
      ? []
      : [{ type: "prepare_screen" } as const]),
  );
}

function sessionFailed(
  before: SessionState,
  state: SessionState,
  line: FailureLine,
): Step {
  const { session } = line;
  if (kindOf(state, session) === "screen")
    return session <= state.brokenScreen
      ? flush(before, state)
      : flush(
          before,
          { ...state, brokenScreen: session },
          printError(
            `The error screen failed (${failureText(line)}); errors are shown in the terminal only.`,
          ),
        );
  const bundle = bundleOf(state, session);
  const isFirst =
    state.running?.session === session &&
    state.failure?.line.session !== session;
  // A refresh that failed may have waited for this line.
  const refreshing =
    state.refreshing?.asked === null && state.refreshing.session === session
      ? null
      : state.refreshing;
  return flush(
    before,
    isFirst
      ? { ...state, refreshing, failure: { line, bundle, screened: false } }
      : state,
    { type: "show_failure", line, bundle },
  );
}

/** Goes on with a refresh, or ends it, once the script it waits for has its answer. */
function refreshAnswered(
  state: SessionState,
  line: Extract<RunnerLine, { readonly type: "refreshed" | "refresh_failed" }>,
): Step {
  const { refreshing } = state;
  // A load took over, or the command is ending. Whether the patch counts does not matter then:
  // its files go with those of the script it was for.
  if (refreshing?.asked !== line.refresh) return only(state);
  return refreshing.done === null
    ? patchAnswered(state, refreshing, line)
    : settleAnswered(state, refreshing, refreshing.done, line);
}

function patchAnswered(
  state: SessionState,
  refreshing: Refreshing,
  line: Extract<RunnerLine, { readonly type: "refreshed" | "refresh_failed" }>,
): Step {
  const { patch } = refreshing;
  const removed = { type: "remove", bundle: patch } as const;
  if (line.type === "refresh_failed")
    return saysFailed(line)
      ? sessionHasFailed(state, refreshing, removed)
      : refreshWentWrong(
          state,
          refreshing,
          `the refresh did not run (${shown(line.message, line.truncated)})`,
          removed,
        );
  const outcome = outcomeOf(line.result);
  // Nothing tells whether it counts, so its file stays until that of its base goes.
  if (outcome === null)
    return refreshWentWrong(
      state,
      refreshing,
      "the answer to the refresh could not be read",
    );
  if ("reload" in outcome)
    return refreshWentWrong(
      state,
      refreshing,
      `${outcome.module} ${outcome.reload}`,
      removed,
    );
  const counts = { type: "patch_counts", bundle: patch } as const;
  // A rejection came first. It does not end the session, but its error screen does.
  return hasFailed(state)
    ? flush(state, { ...state, refreshing: null }, counts)
    : settle(state, { ...refreshing, done: outcome }, counts);
}

function settleAnswered(
  state: SessionState,
  refreshing: Refreshing,
  done: Refreshed,
  line: Extract<RunnerLine, { readonly type: "refreshed" | "refresh_failed" }>,
): Step {
  if (hasFailed(state) || saysFailed(line))
    return sessionHasFailed(state, refreshing);
  if (line.type === "refreshed" && line.result === SETTLING)
    return settle(state, refreshing);
  if (line.type === "refreshed" && line.result === SETTLED)
    return flush(
      state,
      { ...state, refreshing: null },
      print(refreshedText(done)),
    );
  const why =
    line.type === "refreshed"
      ? ""
      : ` (${shown(line.message, line.truncated)})`;
  return refreshWentWrong(
    state,
    refreshing,
    `nothing says whether the refresh worked${why}`,
  );
}

/** Whether the session of a refresh failed or stopped, for which it has a line of its own. */
function saysFailed(
  line: Extract<RunnerLine, { readonly type: "refreshed" | "refresh_failed" }>,
): boolean {
  return (
    line.type === "refresh_failed" &&
    (line.reason === "failed" || line.reason === "stopped")
  );
}

/**
 * Goes the way of any failure once the line that says why is here. It can come soon after the
 * answer, or be missing (docs/dev.md, "Refreshes"), so the timer of the refresh runs on.
 */
function sessionHasFailed(
  state: SessionState,
  refreshing: Refreshing,
  ...outputs: readonly SessionOutput[]
): Step {
  return flush(
    state,
    {
      ...state,
      refreshing: hasFailed(state) ? null : { ...refreshing, asked: null },
    },
    ...outputs,
  );
}

/** Asks the running session whether what the patch queued has run. */
function settle(
  state: SessionState,
  refreshing: Refreshing,
  ...outputs: readonly SessionOutput[]
): Step {
  return sendRefresh(
    state,
    state,
    { ...refreshing, asked: state.lastRefresh + 1 },
    refreshing.settle,
    ...outputs,
  );
}

function refreshExpired(state: SessionState, refresh: number): Step {
  const { refreshing } = state;
  // It ended in time, or a load took over.
  if (refreshing?.refresh !== refresh) return only(state);
  const seconds = REFRESH_PATIENCE_MILLISECONDS / 1000;
  return reloadInstead(
    state,
    refreshing,
    refreshing.asked === null
      ? "it had failed"
      : `it did not answer within ${seconds} seconds`,
  );
}

/** Ends the refresh without success: the error path if the session failed, else a full load. */
function refreshWentWrong(
  state: SessionState,
  refreshing: Refreshing,
  reason: string,
  ...outputs: readonly SessionOutput[]
): Step {
  return hasFailed(state)
    ? flush(state, { ...state, refreshing: null }, ...outputs)
    : reloadInstead(state, refreshing, reason, ...outputs);
}

/** Ends the refresh and loads the newest build whole. There is one: the patch came with it. */
function reloadInstead(
  state: SessionState,
  { session }: Refreshing,
  reason: string,
  ...outputs: readonly SessionOutput[]
): Step {
  const { newest } = state;
  return flush(
    state,
    {
      ...state,
      refreshing: null,
      spent: session,
      wanted: newest && { ...newest, refresh: { reload: reason } },
    },
    ...outputs,
  );
}

/** What the registry answered, or `null` if it is cut or not what a patch can give. */
function outcomeOf(result: string | null): Refreshed | Reload | null {
  let value: unknown;
  try {
    value = JSON.parse(result ?? "");
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null) return null;
  const members: Partial<Record<string, unknown>> = { ...value };
  const { refreshed, changed, reload, module } = members;
  if (typeof reload === "string" && typeof module === "string")
    return { reload, module };
  return Array.isArray(refreshed) &&
    refreshed.every((key) => typeof key === "string") &&
    typeof changed === "number" &&
    Number.isInteger(changed) &&
    changed >= 0 &&
    changed <= refreshed.length
    ? { refreshed, changed }
    : null;
}

/** How many changed modules a line names. */
const NAMED_MODULES = 3;

function refreshedText({ refreshed, changed }: Refreshed): string {
  if (changed === 0) return "Nothing to refresh: the app runs this code.";
  const names = refreshed.slice(0, Math.min(changed, NAMED_MODULES));
  const more = changed - names.length;
  const users = refreshed.length - changed;
  const modules = (count: number) => `module${count === 1 ? "" : "s"}`;
  const all = [
    ...names,
    ...(more === 0 ? [] : [`${more} more ${modules(more)}`]),
  ];
  const last = all.pop();
  const edited = all.length === 0 ? last : `${all.join(", ")} and ${last}`;
  if (users === 0) return `Refreshed ${edited}.`;
  const use = `use${users === 1 ? "s" : ""} ${changed === 1 ? "it" : "them"}`;
  return `Refreshed ${edited}${all.length === 0 ? "" : ","} and ${users} ${modules(users)} that ${use}.`;
}

/** The first line of what `line` says. */
function failureText(line: FailureLine): string {
  const text = line.type === "stopped" ? line.detail : line.message;
  return text.trim().split("\n", 1)[0] || line.type;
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

/**
 * Whether a load of the newest bundle waits behind another that is not over, so that one more
 * would show nothing else. A shortcut that is held down asks again and again. A session that
 * blocks never says `loaded`, so alone it holds nothing back.
 */
function isReloadAhead(state: SessionState): boolean {
  const { unanswered, running, loaded, newest, wanted, screen } = state;
  const isStarting = running !== null && running.session !== loaded;
  return (
    unanswered.length + (isStarting ? 1 : 0) > 1 &&
    unanswered.at(-1)?.bundle === newest?.bundle &&
    wanted === null &&
    screen === null
  );
}

/** Loads the newest bundle whole, for the key `r` and for `Reload` in the menu bar. */
function reload(state: SessionState): Step {
  if (state.closing !== null) return only(state);
  if (state.newest === null)
    return only(state, print("Nothing to reload yet."));
  if (state.runner !== "ready" || isReloadAhead(state)) return only(state);
  // A person asked, so one load the runner has not answered does not hold this one back.
  return send(
    state,
    {
      ...state,
      screen: null,
      refreshing: null,
      spent: state.refreshing?.session ?? state.spent,
    },
    state.newest,
    ...(state.failing !== null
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
        { ...state, closing: code, refreshing: null },
        ...outputs,
        { type: "send", command: { type: "quit" } },
        { type: "stop_runner" },
      )
    : exit(state, state.closing, ...outputs, { type: "kill_runner" });
}

/**
 * Sends the bundle that is wanted, or the patch to it, if the runner accepts loads and has
 * answered the last one, so saves that arrive meanwhile become one. With nothing on the way to
 * the window, has an error screen built for the failure of the session that runs there.
 */
function flush(
  before: SessionState,
  state: SessionState,
  ...outputs: readonly SessionOutput[]
): Step {
  const { wanted, failure } = state;
  const isIdle =
    state.runner === "ready" &&
    state.unanswered.length === 0 &&
    state.refreshing === null &&
    state.closing === null;
  if (isIdle && wanted !== null)
    return deliver(before, state, wanted, ...outputs);
  if (
    isIdle &&
    state.screen === null &&
    failure !== null &&
    !failure.screened &&
    failure.line.session === state.running?.session
  )
    return askForScreen(
      before,
      { ...state, failure: { ...failure, screened: true } },
      { type: "failure", line: failure.line, bundle: failure.bundle },
      ...outputs,
    );
  return only(state, ...outputs, ...removals(before, state));
}

/** Sends the patch to `wanted` if the running session can take it, else `wanted` itself. */
function deliver(
  before: SessionState,
  state: SessionState,
  wanted: Wanted,
  ...outputs: readonly SessionOutput[]
): Step {
  const { refresh } = wanted;
  if (refresh === undefined) return send(before, state, wanted, ...outputs);
  if ("unavailable" in refresh)
    return sendUnavailable(
      before,
      state,
      wanted,
      refresh.unavailable,
      ...outputs,
    );
  if (!state.takesRefreshes)
    return sendUnavailable(
      before,
      state,
      wanted,
      `the runner ${state.runnerPath} takes no refreshes`,
      ...outputs,
    );
  const able = { ...state, unavailable: null };
  const way = wayTo(able, refresh);
  return "patch" in way
    ? sendPatch(before, able, way, ...outputs)
    : send(
        before,
        able,
        {
          ...wanted,
          ...(way.reload === null ? {} : { reason: way.reload }),
        },
        ...outputs,
      );
}

/** Sends `wanted` and says, unless that was the last thing said of it, why no save refreshes. */
function sendUnavailable(
  before: SessionState,
  state: SessionState,
  wanted: Wanted,
  unavailable: string,
  ...outputs: readonly SessionOutput[]
): Step {
  return send(
    before,
    { ...state, unavailable },
    wanted,
    ...outputs,
    ...(unavailable === state.unavailable
      ? []
      : [
          print(
            `Fast Refresh is off, so every save reloads the app: ${unavailable}.`,
          ),
        ]),
  );
}

/** How the running session gets to a build. */
type Way =
  | {
      readonly patch: Patch;
      readonly session: number;
      /** How much text of patches the session has had with this one. */
      readonly bytes: number;
    }
  /** It is replaced, for this reason. */
  | { readonly reload: string | null };

function wayTo(
  state: SessionState,
  refresh: Exclude<BuildRefresh, { readonly unavailable: string }>,
): Way {
  const { running, patched } = state;
  if (running === null) return { reload: null };
  if (running.kind === "screen") return { reload: "it was not running" };
  if (hasFailed(state)) return { reload: "it had failed" };
  if ("reload" in refresh && refresh.reload !== null) return refresh;
  const { session, base } = running;
  if (session !== state.loaded) return { reload: "it was still starting" };
  if (!canRefresh(state))
    return { reload: "what was running could not be refreshed" };
  if ("reload" in refresh || refresh.base !== base)
    return { reload: "it was loaded again during the build" };
  const bytes =
    refresh.bytes + (patched.session === session ? patched.bytes : 0);
  return bytes > REFRESH_BUDGET_BYTES
    ? { reload: "after many refreshes, to free memory" }
    : { patch: refresh, session, bytes };
}

function sendPatch(
  before: SessionState,
  state: SessionState,
  { patch, session, bytes }: Extract<Way, { readonly patch: Patch }>,
  ...outputs: readonly SessionOutput[]
): Step {
  const { bundle, settle } = patch;
  const refresh = state.lastRefresh + 1;
  return sendRefresh(
    before,
    { ...state, wanted: null, patched: { session, bytes } },
    { session, refresh, patch: bundle, settle, asked: refresh, done: null },
    bundle,
    ...outputs,
    {
      type: "start_refresh_timer",
      refresh,
      milliseconds: REFRESH_PATIENCE_MILLISECONDS,
    },
  );
}

/** Sends `bundle`, the script `refreshing` waits for from now on, to its session. */
function sendRefresh(
  before: SessionState,
  state: SessionState,
  refreshing: Refreshing & { readonly asked: number },
  bundle: string,
  ...outputs: readonly SessionOutput[]
): Step {
  const { session, asked: refresh } = refreshing;
  const after = { ...state, refreshing, lastRefresh: refresh };
  return only(
    after,
    ...outputs,
    { type: "send", command: { type: "refresh", session, refresh, bundle } },
    ...removals(before, after),
  );
}

/** Sends `target` under the next session number. */
function send(
  before: SessionState,
  state: SessionState,
  target: Target & Pick<Load, "reason">,
  ...outputs: readonly SessionOutput[]
): Step {
  const { kind, bundle, base, reason } = target;
  const { assets } = state;
  const session = state.lastSession + 1;
  const load: Load = {
    session,
    kind,
    bundle,
    ...(base === undefined ? {} : { base }),
    ...(reason === undefined ? {} : { reason }),
  };
  const after: SessionState = {
    ...state,
    wanted: null,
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
        bundle,
        ...(kind === "screen" || assets === null ? {} : { assets }),
      },
    },
    ...removals(before, after, state.wanted),
  );
}

/**
 * The bundles `before` needed and `after` does not, and the patches that waited, that of
 * `passed` included, if they were not sent. One that was sent is not among them: if it counts,
 * the app runs its code.
 */
function removals(
  before: SessionState,
  after: SessionState,
  passed: Wanted | null = null,
): SessionOutput[] {
  const kept = needed(after);
  const inUse = [patchOf(after.wanted), after.refreshing?.patch];
  const waited = new Set([patchOf(before.wanted), patchOf(passed)]);
  return [
    ...[...waited].filter((patch) => patch !== null && !inUse.includes(patch)),
    ...[...needed(before)].filter((bundle) => !kept.has(bundle)),
  ].flatMap((bundle) => (bundle === null ? [] : [{ type: "remove", bundle }]));
}

/** The path of the patch that came with a build, if one did. */
function patchOf(build: Pick<Wanted, "refresh"> | null): string | null {
  const refresh = build?.refresh;
  return refresh !== undefined && "bundle" in refresh ? refresh.bundle : null;
}

/** Bundles the runner may still read, or whose source map a report may still need. */
function needed(state: SessionState): Set<string> {
  const bundles = new Set(state.unanswered.map((load) => load.bundle));
  for (const bundle of [
    state.newest?.bundle,
    state.wanted?.bundle,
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
