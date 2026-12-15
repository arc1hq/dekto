import { describe, expect, test } from "vitest";
import type { DektoPackage } from "./dekto-package.js";
import { buildFailure, type MappedError } from "./mapped-error.js";
import type { ModuleVersions } from "./native-modules.js";
import {
  advance,
  initialState,
  type Problem,
  type SessionInput,
  type SessionOutput,
  type SessionState,
} from "./session.js";

/** Feeds inputs to the state machine and keeps what the last one produced. */
class Machine {
  state: SessionState;
  outputs: readonly SessionOutput[] = [];

  constructor(
    interactive = true,
    dekto: DektoPackage | null = null,
    needs: ModuleVersions = new Map(),
  ) {
    this.state = initialState({
      entry: "src/index.tsx",
      runnerPath: "/bin/runner",
      dekto,
      needs,
      interactive,
    });
  }

  feed(...inputs: readonly SessionInput[]): readonly SessionOutput[] {
    const outputs: SessionOutput[] = [];
    for (const input of inputs) {
      const step = advance(this.state, input);
      this.state = step.state;
      outputs.push(...step.outputs);
    }
    this.outputs = outputs;
    return outputs;
  }
}

const line = (message: object): SessionInput => ({
  type: "runner_line",
  line: JSON.stringify(message),
});
const hello = line({ type: "hello", line_protocol: 1, protocol: 53 });
const windowOpened = line({ type: "window" });
const started = (session: number) => line({ type: "started", session });
const loaded = (session: number) => line({ type: "loaded", session });
const bundleOf = (build: number) => `/app/app.${build}.js`;
const problem = buildFailure("Expected expression");
const show = (error: MappedError): SessionOutput => ({ type: "show", error });
const buildStarted = (build: number): SessionInput => ({
  type: "build_started",
  build,
});
const buildSucceeded = (
  build: number,
  more: { assets?: string; warnings?: readonly MappedError[] } = {},
): SessionInput => ({
  type: "build_succeeded",
  build,
  bundle: bundleOf(build),
  assets: more.assets ?? null,
  milliseconds: 41.6,
  warnings: more.warnings ?? [],
});
const built = (build: number) => [buildStarted(build), buildSucceeded(build)];
const buildFailed = (build: number): SessionInput => ({
  type: "build_failed",
  build,
  errors: [problem],
});
const press = (key: string): SessionInput => ({ type: "key", key });
const exited = (
  code: number | null,
  signal: string | null = null,
): SessionInput => ({ type: "runner_exited", code, signal });

const load = (session: number, build: number): SessionOutput => ({
  type: "send",
  command: { type: "load", session, bundle: bundleOf(build) },
});
const removed = (build: number): SessionOutput => ({
  type: "remove",
  bundle: bundleOf(build),
});
const print = (text: string): SessionOutput => ({ type: "print", text });
const printError = (text: string): SessionOutput => ({
  type: "print_error",
  text,
});
const builtText = print("Built src/index.tsx in 42 ms.");
const waiting = printError("The build failed. Waiting for a fix.");
const prepare: SessionOutput = { type: "prepare_screen" };
const buildScreen = (screen: number, problem: Problem): SessionOutput => ({
  type: "build_screen",
  screen,
  problem,
});
const problems: Problem = { type: "build", errors: [problem] };
const screenBundle = (screen: number) => `/app/error.${screen}.js`;
const screenBuilt = (screen: number): SessionInput => ({
  type: "screen_built",
  screen,
  bundle: screenBundle(screen),
});
const screenFailed = (screen: number): SessionInput => ({
  type: "screen_failed",
  screen,
  message: 'Could not resolve "dekto"',
});
const loadScreen = (session: number, screen: number): SessionOutput => ({
  type: "send",
  command: { type: "load", session, bundle: screenBundle(screen) },
});
const removedScreen = (screen: number): SessionOutput => ({
  type: "remove",
  bundle: screenBundle(screen),
});
const quitting: readonly SessionOutput[] = [
  { type: "send", command: { type: "quit" } },
  { type: "stop_runner" },
];
const exit = (code: number): SessionOutput => ({ type: "exit", code });

/** A machine whose window is open and whose first session is loaded. */
function running(interactive = true): Machine {
  const machine = new Machine(interactive);
  machine.feed(hello, windowOpened, ...built(1), started(1), loaded(1));
  return machine;
}

describe("loading", () => {
  test("waits for both a good build and the window, in either order", () => {
    const buildFirst = new Machine();
    expect(buildFirst.feed(...built(1))).toEqual([builtText]);
    expect(buildFirst.feed(hello)).toEqual([]);
    expect(buildFirst.feed(windowOpened)).toEqual([load(1, 1)]);

    const windowFirst = new Machine();
    expect(windowFirst.feed(hello, windowOpened, buildStarted(1))).toEqual([]);
    expect(windowFirst.feed(buildSucceeded(1))).toEqual([
      builtText,
      load(1, 1),
    ]);
  });

  test("says what loaded, first and again", () => {
    const machine = new Machine();
    machine.feed(hello, windowOpened, ...built(1), started(1));
    expect(machine.feed(loaded(1))).toEqual([
      print("Loaded src/index.tsx."),
      prepare,
    ]);
    expect(machine.feed(line({ type: "applied", session: 1 }))).toEqual([]);
    machine.feed(...built(2), started(2));
    expect(machine.feed(loaded(2))).toEqual([print("Reloaded src/index.tsx.")]);
  });

  test("names the assets directory the newest build saw", () => {
    const machine = new Machine();
    const command = (session: number, build: number, assets?: string) => ({
      type: "send",
      command: {
        type: "load",
        session,
        bundle: bundleOf(build),
        ...(assets === undefined ? {} : { assets }),
      },
    });
    machine.feed(hello, windowOpened);
    expect(
      machine.feed(buildSucceeded(1, { assets: "/app/assets" })),
    ).toContainEqual(command(1, 1, "/app/assets"));
    expect(machine.feed(started(1), press("r"))).toContainEqual(
      command(2, 1, "/app/assets"),
    );
    expect(machine.feed(started(2), buildSucceeded(2))).toContainEqual(
      command(3, 2),
    );
  });

  test("saves before the window opens load only the newest bundle", () => {
    const machine = new Machine();
    machine.feed(hello, ...built(1));
    expect(machine.feed(...built(2))).toEqual([builtText, removed(1)]);
    machine.feed(...built(3));
    expect(machine.feed(windowOpened)).toEqual([load(1, 3)]);
  });

  test("saves while a load is unanswered become one load of the newest bundle", () => {
    const machine = new Machine();
    machine.feed(hello, windowOpened, ...built(1));
    expect(machine.feed(...built(2))).toEqual([builtText]);
    expect(machine.feed(...built(3))).toEqual([builtText, removed(2)]);
    expect(machine.feed(started(1))).toEqual([load(2, 3)]);
    expect(machine.feed(started(2))).toEqual([]);
  });

  test.each([
    [
      "an exception",
      { type: "exception", message: "", stack: "", rejection: false },
    ],
    ["a stop", { type: "stopped", reason: "engine", detail: "" }],
    ["console text", { type: "console", level: "log", text: "" }],
    ["a failed load", { type: "load_failed", message: "" }],
  ])("%s of the sent session answers its load", (_name, message) => {
    const machine = new Machine();
    machine.feed(hello, windowOpened, ...built(1), ...built(2));
    expect(machine.feed(line({ ...message, session: 1 }))).toContainEqual(
      load(2, 2),
    );
  });

  test("a line of another session does not answer a load", () => {
    const machine = running();
    machine.feed(...built(2), ...built(3));
    const state = machine.state;
    for (const session of [1, 9]) {
      machine.feed(started(session), loaded(session));
      machine.feed(
        line({ type: "load_failed", session, message: "late" }),
        line({ type: "console", session, level: "log", text: "late" }),
      );
      expect(machine.state).toEqual(state);
    }
    expect(machine.feed(started(2))).toEqual([load(3, 3)]);
  });

  test("a load that failed leaves the old session and can be retried", () => {
    const machine = running();
    machine.feed(...built(2));
    expect(
      machine.feed(line({ type: "load_failed", session: 2, message: "gone" })),
    ).toEqual([printError("The runner could not load the bundle: gone")]);
    expect(machine.state.running).toEqual({
      session: 1,
      kind: "app",
      bundle: bundleOf(1),
    });
    expect(machine.feed(press("r"))).toEqual([load(3, 2)]);
  });
});

describe("builds", () => {
  test("a failing first build waits for a fix", () => {
    const machine = new Machine();
    expect(
      machine.feed(hello, windowOpened, buildStarted(1), buildFailed(1)),
    ).toEqual([show(problem), waiting, buildScreen(1, problems)]);
    expect(machine.feed(...built(2))).toEqual([builtText, load(1, 2)]);
  });

  test("a later failure keeps the running session", () => {
    const machine = running();
    expect(machine.feed(buildStarted(2), buildFailed(2))).toEqual([
      show(problem),
      waiting,
      buildScreen(1, problems),
    ]);
    expect(machine.state.running?.session).toBe(1);
    expect(machine.feed(...built(3))).toEqual([builtText, load(2, 3)]);
  });

  test("a build that ends after a newer one started is dropped", () => {
    const machine = running();
    expect(
      machine.feed(buildStarted(2), buildStarted(3), buildSucceeded(2)),
    ).toEqual([removed(2)]);
    expect(machine.feed(buildSucceeded(3))).toEqual([builtText, load(2, 3)]);
    expect(
      machine.feed(buildStarted(4), buildStarted(5), buildFailed(4)),
    ).toEqual([]);
    expect(machine.state.failing).toBe(false);
  });

  test("warnings are printed with the build", () => {
    const machine = new Machine();
    const warnings = [buildFailure("odd"), buildFailure("odder")];
    expect(machine.feed(buildSucceeded(1, { warnings }))).toEqual([
      builtText,
      ...warnings.map(show),
    ]);
  });

  test("a bundle is kept while the runner may read it or a report may name it", () => {
    const machine = running();
    expect(machine.feed(...built(2))).not.toContainEqual(removed(1));
    expect(machine.feed(started(2))).toEqual([]);
    expect(machine.feed(...built(3))).not.toContainEqual(removed(1));
    expect(machine.feed(started(3))).toEqual([removed(1)]);
    expect(machine.state.previous?.bundle).toBe(bundleOf(2));
  });

  test("reloading the same bundle never removes it", () => {
    const machine = running();
    for (const session of [2, 3, 4, 5]) {
      const outputs = machine.feed(press("r"), started(session));
      expect(outputs).toEqual([load(session, 1)]);
    }
  });
});

describe("runner lines", () => {
  test.each([
    ["log", "hi", false, "hi"],
    ["warn", "hm", true, "hm … (cut by the runner)"],
  ])(
    "%s text is shown with the bundle it comes from",
    (level, text, truncated, shown) => {
      const message = { type: "console", session: 1, level, text, truncated };
      expect(running().feed(line(message))).toEqual([
        { type: "show_console", level, text: shown, bundle: bundleOf(1) },
      ]);
    },
  );

  test.each([
    {
      type: "exception",
      session: 1,
      message: "no",
      stack: "    at f (app.1.js:1:2)",
      rejection: false,
      truncated: false,
    },
    {
      type: "exception",
      session: 1,
      message: "no",
      stack: "",
      rejection: true,
      truncated: true,
    },
    {
      type: "stopped",
      session: 1,
      reason: "out_of_memory",
      detail: "heap",
      truncated: false,
    },
  ])("%j is shown with the bundle it comes from", (message) => {
    expect(running().feed(line(message))[0]).toEqual({
      type: "show_failure",
      line: message,
      bundle: bundleOf(1),
    });
  });

  test("a diagnostic is shown and a goodbye is not", () => {
    const machine = running();
    expect(
      machine.feed(line({ type: "diagnostic", text: "dropped 3 lines" })),
    ).toEqual([printError("[runner] dropped 3 lines")]);
    expect(machine.feed(line({ type: "bye", code: 0 }))).toEqual([]);
  });

  test.each([
    "plain text",
    "",
    "{",
    "null",
    '{"type":"telemetry"}',
    '{"type":"started","session":0}',
    '{"type":"stopped","session":1,"reason":"bored","detail":""}',
    // No refresh was asked for.
    '{"type":"refreshed","session":1,"refresh":1,"result":"{}"}',
    '{"type":"refresh_failed","session":1,"refresh":1,"reason":"failed","message":"m"}',
  ])("%j passes through and changes nothing", (text) => {
    const loading = new Machine();
    loading.feed(hello, windowOpened, ...built(1));
    expect(loading.state.unanswered).toHaveLength(1);
    for (const machine of [new Machine(), loading, running()]) {
      const before = machine.state;
      expect(machine.feed({ type: "runner_line", line: text })).toEqual([
        print(text),
      ]);
      expect(machine.state).toEqual(before);
    }
  });

  test("a failure goes with the bundle of its session, whichever runs", () => {
    const failure = (session: number) =>
      line({
        type: "exception",
        session,
        message: "no",
        stack: "",
        rejection: false,
      });
    const bundle = (outputs: readonly SessionOutput[]) =>
      outputs.flatMap((output) =>
        output.type === "show_failure" ? [output.bundle] : [],
      );
    const machine = running();
    machine.feed(...built(2));
    expect(bundle(machine.feed(failure(1)))).toEqual([bundleOf(1)]);
    // The first line of a session also answers its load.
    expect(bundle(machine.feed(failure(2)))).toEqual([bundleOf(2)]);
    const state = machine.state;
    expect(bundle(machine.feed(failure(1)))).toEqual([bundleOf(1)]);
    expect(machine.state).toEqual(state);
  });

  test("a failure finds its bundle for a few sessions after it was replaced", () => {
    const machine = running();
    for (const build of [2, 3, 4, 5]) {
      machine.feed(...built(build), started(build));
      expect(machine.state.running?.session).toBe(build);
    }
    const outputs = [1, 2, 3, 4, 5].map(
      (session) =>
        machine.feed(
          line({ type: "stopped", session, reason: "engine", detail: "" }),
        )[0],
    );
    expect(outputs).toMatchObject(
      [null, bundleOf(2), bundleOf(3), bundleOf(4), bundleOf(5)].map(
        (bundle) => ({ type: "show_failure", bundle }),
      ),
    );
  });

  test("a session that answers late finds its bundle however many loads followed", () => {
    const text = line({ type: "console", session: 2, level: "log", text: "" });
    const failure = line({
      type: "stopped",
      session: 2,
      reason: "engine",
      detail: "",
    });
    for (const input of [text, failure]) {
      const machine = running();
      machine.feed(...Array.from({ length: 6 }, () => press("r")));
      expect(machine.feed(input)[0]).toMatchObject({ bundle: bundleOf(1) });
    }
  });
});

describe("the error screen", () => {
  const exception = (session: number, message = "no") =>
    ({
      type: "exception",
      session,
      message,
      stack: "",
      rejection: false,
      truncated: false,
    }) as const;
  const showFailure = (
    failure: ReturnType<typeof exception>,
    build: number,
  ): SessionOutput => ({
    type: "show_failure",
    line: failure,
    bundle: bundleOf(build),
  });
  /** The problem of `failure` in the bundle of `build`. */
  const failed = (
    failure: ReturnType<typeof exception>,
    build: number,
  ): Problem => ({ type: "failure", line: failure, bundle: bundleOf(build) });

  /** A machine whose first session has failed and whose window shows the screen of that. */
  function screened(): Machine {
    const machine = running();
    machine.feed(
      line(exception(1)),
      screenBuilt(1),
      started(2),
      loaded(2),
      line({ type: "applied", session: 2 }),
    );
    return machine;
  }

  test("replaces an app that failed, and a good build replaces it", () => {
    const machine = running();
    expect(machine.feed(line(exception(1)))).toEqual([
      showFailure(exception(1), 1),
      buildScreen(1, failed(exception(1), 1)),
    ]);
    expect(machine.feed(screenBuilt(1))).toEqual([loadScreen(2, 1)]);
    // It is not the app, so nothing says that the app was loaded.
    expect(machine.feed(started(2), loaded(2))).toEqual([]);
    expect(machine.state.running?.kind).toBe("screen");
    expect(machine.feed(...built(2))).toEqual([builtText, load(3, 2)]);
    // The failed app and its bundle are two sessions back now.
    expect(machine.feed(started(3))).toEqual([removed(1)]);
    expect(machine.feed(loaded(3))).toEqual([print("Reloaded src/index.tsx.")]);
    expect(machine.feed(...built(3), started(4))).toEqual([
      builtText,
      load(4, 3),
      removedScreen(1),
    ]);
  });

  test.each([
    { type: "exception", message: "no", stack: "", rejection: true },
    { type: "stopped", reason: "engine", detail: "no" },
    { type: "stopped", reason: "out_of_memory", detail: "no" },
  ])("shows %j", (failure) => {
    const told = { ...failure, session: 1, truncated: false };
    expect(running().feed(line(told))).toEqual([
      { type: "show_failure", line: told, bundle: bundleOf(1) },
      {
        type: "build_screen",
        screen: 1,
        problem: { type: "failure", line: told, bundle: bundleOf(1) },
      },
    ]);
  });

  test("shows an app that fails as it loads, and no success", () => {
    const machine = new Machine();
    machine.feed(hello, windowOpened, ...built(1));
    expect(machine.feed(started(1), line(exception(1)), loaded(1))).toEqual([
      showFailure(exception(1), 1),
      buildScreen(1, failed(exception(1), 1)),
    ]);
    machine.feed(screenBuilt(1), started(2), ...built(2), started(3));
    expect(machine.feed(loaded(3))).toEqual([print("Loaded src/index.tsx.")]);
  });

  test("replaces an app that runs when a build fails", () => {
    const machine = running();
    machine.feed(buildStarted(2), buildFailed(2));
    expect(machine.feed(screenBuilt(1))).toEqual([loadScreen(2, 1)]);
    machine.feed(started(2));
    expect(machine.feed(...built(3))).toEqual([builtText, load(3, 3)]);
  });

  test("is shown for a first build that fails, once the window is open", () => {
    const machine = new Machine();
    machine.feed(hello, buildStarted(1), buildFailed(1));
    expect(machine.feed(screenBuilt(1))).toEqual([]);
    expect(machine.feed(windowOpened)).toEqual([loadScreen(1, 1)]);
    expect(machine.feed(started(1), press("r"))).toEqual([
      print("Nothing to reload yet."),
    ]);
    machine.feed(...built(2), started(2));
    // Screens have been built already, so none is prepared.
    expect(machine.feed(loaded(2))).toEqual([print("Loaded src/index.tsx.")]);
  });

  test("shows the errors of a build and never its warnings", () => {
    const warning: MappedError = { ...problem, kind: "warning" };
    const failing = (errors: readonly MappedError[]): SessionInput => ({
      type: "build_failed",
      build: 2,
      errors,
    });
    expect(
      running().feed(buildStarted(2), failing([problem, warning])),
    ).toEqual([
      show(problem),
      show(warning),
      waiting,
      buildScreen(1, problems),
    ]);
    expect(running().feed(buildStarted(2), failing([warning]))).toEqual([
      show(warning),
      waiting,
    ]);
    const machine = running();
    const outputs = machine.feed(
      buildStarted(2),
      buildSucceeded(2, { warnings: [warning] }),
      started(2),
      loaded(2),
    );
    expect(outputs).not.toContainEqual(
      expect.objectContaining({ type: "build_screen" }),
    );
  });

  test("shows the first failure of a session and no later one", () => {
    const machine = running();
    machine.feed(line(exception(1)));
    const later = exception(1, "later");
    expect(machine.feed(line(later))).toEqual([showFailure(later, 1)]);
    machine.feed(screenBuilt(1));
    expect(machine.feed(line(later))).toEqual([showFailure(later, 1)]);
    machine.feed(started(2));
    expect(machine.feed(line(later))).toEqual([showFailure(later, 1)]);
  });

  test("a late failure of an older session replaces no newer app", () => {
    const machine = running();
    machine.feed(...built(2));
    // Session 2 is on its way to the window.
    expect(machine.feed(line(exception(1)))).toEqual([
      showFailure(exception(1), 1),
    ]);
    expect(machine.feed(started(2), loaded(2))).toEqual([
      print("Reloaded src/index.tsx."),
    ]);
    const late = exception(1, "late");
    expect(machine.feed(line(late))).toEqual([showFailure(late, 1)]);
    // Its own failures are shown.
    expect(machine.feed(line(exception(2)))).toContainEqual(
      buildScreen(1, failed(exception(2), 2)),
    );
  });

  test("a failure is shown after all if the app on its way cannot be loaded", () => {
    const machine = running();
    machine.feed(...built(2), line(exception(1)));
    expect(
      machine.feed(line({ type: "load_failed", session: 2, message: "gone" })),
    ).toEqual([
      printError("The runner could not load the bundle: gone"),
      buildScreen(1, failed(exception(1), 1)),
    ]);
  });

  test("a bundle that waits goes before the failure of the running app", () => {
    const machine = new Machine();
    machine.feed(hello, windowOpened, ...built(1), ...built(2));
    expect(machine.feed(line(exception(1)))).toEqual([
      showFailure(exception(1), 1),
      load(2, 2),
    ]);
  });

  test("a screen that is built too late is dropped", () => {
    const rebuilt = running();
    rebuilt.feed(line(exception(1)), ...built(2));
    expect(rebuilt.feed(screenBuilt(1))).toEqual([removedScreen(1)]);
    expect(rebuilt.feed(screenFailed(1))).toEqual([]);

    const reloaded = running();
    reloaded.feed(line(exception(1)));
    expect(reloaded.feed(press("r"))).toEqual([load(2, 1)]);
    expect(reloaded.feed(screenBuilt(1))).toEqual([removedScreen(1)]);

    const ending = running();
    ending.feed(line(exception(1)), press("q"));
    expect(ending.feed(screenBuilt(1))).toEqual([removedScreen(1)]);
    const unscreened = running();
    unscreened.feed(line(exception(1)), press("q"));
    expect(unscreened.feed(screenFailed(1))).toEqual([]);
  });

  test("no screen is asked for while the command is ending", () => {
    const machine = running();
    machine.feed(press("q"));
    expect(machine.feed(line(exception(1)))).toEqual([
      showFailure(exception(1), 1),
    ]);
  });

  test("a screen that waits is dropped by what comes after it", () => {
    const waitingScreen = () => {
      const machine = running();
      machine.feed(...built(2), buildStarted(3), buildFailed(3));
      expect(machine.feed(screenBuilt(1))).toEqual([]);
      return machine;
    };
    expect(waitingScreen().feed(started(2))).toEqual([loadScreen(3, 1)]);
    expect(waitingScreen().feed(...built(4))).toEqual([
      builtText,
      removedScreen(1),
    ]);
    expect(waitingScreen().feed(press("r"))).toEqual([
      print("The build is failing; reloading the last working version."),
      load(3, 2),
      removedScreen(1),
    ]);
    const again = waitingScreen();
    expect(again.feed(buildStarted(4), buildFailed(4))).toEqual([
      show(problem),
      waiting,
      buildScreen(2, problems),
      removedScreen(1),
    ]);
    expect(again.feed(started(2))).toEqual([]);
    expect(again.feed(screenBuilt(2))).toEqual([loadScreen(3, 2)]);
  });

  test("a bundle that waits goes before the screen of a later build that fails", () => {
    const machine = new Machine();
    machine.feed(hello, windowOpened, ...built(1), ...built(2));
    machine.feed(buildStarted(3), buildFailed(3));
    // `r` reloads it, and it is shown if the screen cannot be.
    expect(machine.feed(started(1))).toEqual([load(2, 2)]);
    expect(machine.feed(screenBuilt(1))).toEqual([]);
    expect(machine.feed(started(2))).toEqual([loadScreen(3, 1)]);
    expect(machine.feed(press("r"))).toContainEqual(load(4, 2));
  });

  test("a failure after a screen that never was is shown", () => {
    const unbuilt = running();
    unbuilt.feed(buildStarted(2), buildFailed(2), screenFailed(1));
    const unloaded = running();
    unloaded.feed(
      buildStarted(2),
      buildFailed(2),
      screenBuilt(1),
      line({ type: "load_failed", session: 2, message: "gone" }),
    );
    for (const machine of [unbuilt, unloaded])
      expect(machine.feed(line(exception(1)))).toEqual([
        showFailure(exception(1), 1),
        buildScreen(2, failed(exception(1), 1)),
      ]);
  });

  test("a newer failure takes the place of a screen that is being built", () => {
    const machine = running();
    machine.feed(line(exception(1)), buildStarted(2), buildFailed(2));
    expect(machine.feed(screenBuilt(1))).toEqual([removedScreen(1)]);
    expect(machine.feed(screenBuilt(2))).toEqual([loadScreen(2, 2)]);
    // The other way round, the app's failure comes from what the build replaces.
    const other = running();
    other.feed(buildStarted(2), buildFailed(2));
    expect(other.feed(line(exception(1)))).toEqual([
      showFailure(exception(1), 1),
    ]);
    expect(other.feed(screenBuilt(1))).toEqual([loadScreen(2, 1)]);
  });

  test("a build that fails replaces a screen", () => {
    const machine = screened();
    expect(machine.feed(buildStarted(2), buildFailed(2))).toContainEqual(
      buildScreen(2, problems),
    );
    expect(machine.feed(screenBuilt(2), started(3))).toEqual([
      loadScreen(3, 2),
      // `previous` is the first screen; the app stays what `r` reloads.
    ]);
    expect(machine.feed(...built(3), started(4))).toEqual([
      builtText,
      load(4, 3),
      removed(1),
      removedScreen(1),
    ]);
  });

  test("r on a screen reloads the app", () => {
    const machine = screened();
    expect(machine.feed(press("r"))).toEqual([load(3, 1)]);
    expect(machine.feed(started(3), loaded(3))).toEqual([
      print("Reloaded src/index.tsx."),
    ]);
    // It fails again: a new session has a first failure of its own.
    expect(machine.feed(line(exception(3)))).toContainEqual(
      buildScreen(2, failed(exception(3), 1)),
    );
  });

  test("assets belong to the app and not to the screen", () => {
    const machine = new Machine();
    machine.feed(
      hello,
      windowOpened,
      buildSucceeded(1, { assets: "/app/assets" }),
      started(1),
      line(exception(1)),
    );
    expect(machine.feed(screenBuilt(1))).toEqual([loadScreen(2, 1)]);
    expect(machine.feed(started(2), press("r"))).toMatchObject([
      { command: { assets: "/app/assets" } },
    ]);
  });

  test.each([
    [exception(2, "Error: odd\nmore"), "Error: odd"],
    [exception(2, ""), "exception"],
    [
      {
        type: "stopped",
        session: 2,
        reason: "apply",
        detail: "op 3",
        truncated: false,
      },
      "op 3",
    ],
  ])("a failure of the screen itself is one sentence", (failure, text) => {
    const machine = screened();
    const sentence = printError(
      `The error screen failed (${text}); errors are shown in the terminal only.`,
    );
    expect(machine.feed(line(failure))).toEqual([sentence]);
    expect(machine.feed(line(failure), line(exception(2)))).toEqual([]);
    // The next screen is a new one.
    machine.feed(buildStarted(2), buildFailed(2), screenBuilt(2), started(3));
    expect(machine.feed(line({ ...failure, session: 3 }))).toEqual([sentence]);
    // A late one of the first says nothing more.
    expect(machine.feed(line(failure))).toEqual([]);
  });

  test("a screen that fails before it has answered is a screen too", () => {
    const machine = running();
    machine.feed(line(exception(1)), screenBuilt(1));
    expect(machine.feed(line(exception(2)))).toEqual([
      printError(
        "The error screen failed (no); errors are shown in the terminal only.",
      ),
    ]);
  });

  test("a screen that cannot be loaded says so", () => {
    const machine = running();
    machine.feed(line(exception(1)), screenBuilt(1));
    expect(
      machine.feed(line({ type: "load_failed", session: 2, message: "gone" })),
    ).toEqual([
      printError("The runner could not load the error screen: gone"),
      removedScreen(1),
    ]);
    expect(machine.feed(press("r"))).toEqual([load(3, 1)]);
  });

  test("a screen that cannot be built says so until one can", () => {
    const machine = running();
    const sentence = printError(
      'The error screen cannot be built (Could not resolve "dekto"); errors are shown in the terminal only.',
    );
    machine.feed(line(exception(1)));
    expect(machine.feed(screenFailed(1))).toEqual([sentence]);
    // Not asked for again by itself.
    expect(machine.feed(line(exception(1)))).toEqual([
      showFailure(exception(1), 1),
    ]);
    machine.feed(buildStarted(2), buildFailed(2));
    expect(machine.feed(screenFailed(2))).toEqual([]);
    machine.feed(buildStarted(3), buildFailed(3), screenBuilt(3), started(2));
    machine.feed(buildStarted(4), buildFailed(4));
    expect(machine.feed(screenFailed(4))).toEqual([sentence]);
  });

  test("console text of a screen is shown and maps through nothing", () => {
    const text = { type: "console", session: 2, level: "warn", text: "hm" };
    expect(screened().feed(line(text))).toEqual([
      {
        type: "show_console",
        level: "warn",
        text: "hm",
        bundle: screenBundle(1),
      },
    ]);
  });
});

describe("the runner's greeting", () => {
  test("another line protocol ends the command with 1 before any load", () => {
    const machine = new Machine();
    machine.feed(...built(1));
    expect(machine.feed(line({ type: "hello", line_protocol: 2 }))).toEqual([
      printError(
        "The runner /bin/runner speaks line protocol 2, this dekto-cli speaks 1; install matching versions.",
      ),
      ...quitting,
    ]);
    expect(machine.feed(windowOpened)).toEqual([]);
    expect(machine.feed(exited(0))).toEqual([exit(1)]);
  });

  const dekto: DektoPackage = {
    directory: "/app/node_modules/dekto",
    version: "0.4.0",
    protocol: 53,
    hostInterface: 3,
  };
  const greeting = (versions: object) =>
    line({ type: "hello", line_protocol: 1, ...versions });

  test.each([
    [52, 3],
    [54, 3],
    [53, 2],
    [53, 4],
  ])(
    "a runner of protocol %i with host interface %i ends the command with 1 before any load",
    (protocol, hostInterface) => {
      const machine = new Machine(true, dekto);
      machine.feed(...built(1));
      expect(
        machine.feed(
          greeting({
            runner: "0.3.0",
            protocol,
            host_interface: hostInterface,
          }),
        ),
      ).toEqual([
        printError(
          `The runner 0.3.0 at /bin/runner speaks protocol ${protocol} with host interface ${hostInterface}, but dekto 0.4.0 in /app/node_modules/dekto needs protocol 53 with host interface 3; install dekto and dekto-cli of the same release, or pass a matching runner with --runner <path>.`,
        ),
        ...quitting,
      ]);
      expect(machine.feed(windowOpened)).toEqual([]);
      expect(machine.feed(exited(0))).toEqual([exit(1)]);
    },
  );

  test("a runner that does not state its versions ends the command with 1", () => {
    const machine = new Machine(true, dekto);
    expect(machine.feed(greeting({ protocol: 53 }))).toEqual([
      printError(
        "The runner /bin/runner does not say which protocol it speaks, but dekto 0.4.0 in /app/node_modules/dekto needs protocol 53 with host interface 3; install dekto and dekto-cli of the same release, or pass a matching runner with --runner <path>.",
      ),
      ...quitting,
    ]);
  });

  test("another line protocol is named first", () => {
    const machine = new Machine(true, dekto);
    expect(
      machine.feed(line({ type: "hello", line_protocol: 2 }))[0],
    ).toMatchObject({
      text: expect.stringContaining("speaks line protocol 2"),
    });
  });

  test.each([
    ["the app's dekto", dekto, { protocol: 53, host_interface: 3 }],
    ["no dekto", null, { protocol: 99, host_interface: 99 }],
  ])("a runner that matches %s is loaded", (_what, needed, versions) => {
    const machine = new Machine(true, needed);
    machine.feed(...built(1), greeting({ runner: "0.3.0", ...versions }));
    expect(machine.feed(windowOpened)).toEqual([load(1, 1)]);
  });

  const needs = new Map([
    ["greeting", 2],
    ["files", 1],
  ]);

  test.each([
    [
      "lacks a module",
      { greeting: 2 },
      'has no module files, but package.json "dekto".native needs files 1 or newer; register files 1 or newer in the app\'s runner crate, or pass a runner that has it with --runner <path>.',
    ],
    [
      "has one older than needed",
      { files: 1, greeting: 1 },
      'has greeting 1, but package.json "dekto".native needs greeting 2 or newer; register greeting 2 or newer in the app\'s runner crate, or pass a runner that has it with --runner <path>.',
    ],
    [
      "states no modules, as an older runner does,",
      undefined,
      'has no module files, but package.json "dekto".native needs files 1 or newer; register files 1 or newer in the app\'s runner crate, or pass a runner that has it with --runner <path>.',
    ],
    [
      "states them in a shape the CLI does not read",
      ["greeting"],
      'does not say which native modules it has, but package.json "dekto".native needs some; pass a runner of this release with --runner <path>.',
    ],
  ])(
    "a runner that %s ends the command with 1 before any load",
    (_what, modules, problem) => {
      const machine = new Machine(true, dekto, needs);
      machine.feed(...built(1));
      expect(
        machine.feed(
          greeting({
            runner: "0.3.0",
            protocol: 53,
            host_interface: 3,
            ...(modules === undefined ? {} : { modules }),
          }),
        ),
      ).toEqual([
        printError(`The runner 0.3.0 at /bin/runner ${problem}`),
        ...quitting,
      ]);
      expect(machine.feed(windowOpened)).toEqual([]);
      expect(machine.feed(exited(0))).toEqual([exit(1)]);
    },
  );

  test("the modules are checked without a dekto, and name the runner by its path when it states no versions", () => {
    const machine = new Machine(true, null, needs);
    expect(machine.feed(greeting({ modules: { files: 1 } }))).toEqual([
      printError(
        `The runner /bin/runner has no module greeting, but package.json "dekto".native needs greeting 2 or newer; register greeting 2 or newer in the app's runner crate, or pass a runner that has it with --runner <path>.`,
      ),
      ...quitting,
    ]);
  });

  test("a version mismatch is named before the modules", () => {
    const machine = new Machine(true, dekto, needs);
    expect(
      machine.feed(
        greeting({ runner: "0.3.0", protocol: 52, host_interface: 3 }),
      )[0],
    ).toMatchObject({ text: expect.stringContaining("speaks protocol 52") });
  });

  test.each([
    [
      "has every module at its minimum version or newer",
      needs,
      { greeting: 3, files: 1, extra: 1 },
    ],
    ["has none, and none is needed", new Map(), undefined],
    ["states them in another shape, and none is needed", new Map(), 7],
  ])("a runner that %s is loaded", (_what, needed, modules) => {
    const machine = new Machine(true, dekto, needed);
    machine.feed(
      ...built(1),
      greeting({
        runner: "0.3.0",
        protocol: 53,
        host_interface: 3,
        ...(modules === undefined ? {} : { modules }),
      }),
    );
    expect(machine.feed(windowOpened)).toEqual([load(1, 1)]);
  });

  const runnerModules = (modules?: unknown) =>
    greeting({
      runner: "0.3.0",
      protocol: 53,
      host_interface: 3,
      ...(modules === undefined ? {} : { modules }),
    });

  test("an accepted hello names the runner's modules once, by name in byte order", () => {
    const machine = new Machine(true, dekto, needs);
    expect(
      machine.feed(
        ...built(1),
        runnerModules({ ticker: 1, greeting: 2, files: 3, Zed: 4 }),
      ),
    ).toEqual([
      builtText,
      print("Runner modules: Zed 4, files 3, greeting 2, ticker 1."),
    ]);
    expect(machine.feed(windowOpened)).toEqual([load(1, 1)]);
  });

  test.each([
    ["states no modules", undefined],
    ["states none", {}],
    ["states them in a shape the CLI does not read", 7],
    ["states a name that breaks the module name rule", { "a\u001b[31m": 1 }],
  ])("a runner that %s is loaded and names no modules", (_what, modules) => {
    const machine = new Machine(true, dekto);
    expect(machine.feed(...built(1), runnerModules(modules))).toEqual([
      builtText,
    ]);
    expect(machine.feed(windowOpened)).toEqual([load(1, 1)]);
  });

  test("a hello that is refused names no modules", () => {
    const machine = new Machine(true, dekto, needs);
    expect(machine.feed(runnerModules({ greeting: 1, files: 1 }))).toEqual([
      printError(
        `The runner 0.3.0 at /bin/runner has greeting 1, but package.json "dekto".native needs greeting 2 or newer; register greeting 2 or newer in the app's runner crate, or pass a runner that has it with --runner <path>.`,
      ),
      ...quitting,
    ]);
  });

  test("the runner's modules are not named again on a reload or a second hello", () => {
    const machine = new Machine(true, dekto);
    machine.feed(...built(1), runnerModules({ greeting: 1 }), windowOpened);
    expect(machine.feed(started(1), loaded(1))).toEqual([
      print("Loaded src/index.tsx."),
      prepare,
    ]);
    expect(machine.feed(press("r"), started(2), loaded(2))).toEqual([
      load(2, 1),
      print("Reloaded src/index.tsx."),
    ]);
    expect(machine.feed(runnerModules({ greeting: 1 }))).toEqual([]);
  });

  test("a protocol line before hello ends the command with 1", () => {
    const machine = new Machine();
    expect(machine.feed(...built(1), windowOpened)).toEqual([
      builtText,
      printError(
        'The runner /bin/runner sent "window" before "hello"; it does not speak line protocol 1.',
      ),
      ...quitting,
    ]);
    expect(machine.feed(exited(0))).toEqual([exit(1)]);
  });
});

describe("the end of the runner", () => {
  test("a closed window is 0", () => {
    expect(running().feed(line({ type: "bye", code: 0 }), exited(0))).toEqual([
      print("The window was closed."),
      exit(0),
    ]);
  });

  test.each([
    [exited(1), "The runner crashed: it exited with code 1."],
    [exited(null, "SIGSEGV"), "The runner crashed: it was killed by SIGSEGV."],
  ])("a crash is 1 and says how", (input, text) => {
    expect(running().feed(input)).toEqual([printError(text), exit(1)]);
  });

  test.each([
    [exited(2), "exited with code 2"],
    [exited(0), "exited with code 0"],
    [exited(null, "SIGKILL"), "was killed by SIGKILL"],
  ])("an end before the window is 1", (input, how) => {
    const machine = new Machine();
    machine.feed(hello);
    expect(machine.feed(input)).toEqual([
      printError(`The runner /bin/runner ${how} before it opened a window.`),
      exit(1),
    ]);
  });

  test("a runner that cannot start is 1", () => {
    expect(
      new Machine().feed({ type: "runner_failed", message: "spawn ENOENT" }),
    ).toEqual([printError("Cannot start the runner: spawn ENOENT"), exit(1)]);
  });

  test("nothing follows the exit", () => {
    const machine = running();
    machine.feed(exited(1));
    expect(
      machine.feed(
        exited(1),
        { type: "runner_failed", message: "" },
        ...built(2),
        started(1),
        press("r"),
        press("q"),
        { type: "signal", signal: "SIGTERM" },
        { type: "grace_expired" },
      ),
    ).toEqual([]);
  });
});

describe("ending the command", () => {
  test.each([
    [press("q"), 0],
    [press("\u0003"), 0],
    [{ type: "signal", signal: "SIGINT" } as const, 130],
    [{ type: "signal", signal: "SIGTERM" } as const, 143],
    [{ type: "signal", signal: "SIGHUP" } as const, 129],
  ])("%j asks the runner to quit and exits with %i", (input, code) => {
    for (const machine of [new Machine(), running()]) {
      expect(machine.feed(input)).toEqual(quitting);
      expect(machine.feed(exited(null, "SIGTERM"))).toEqual([exit(code)]);
    }
  });

  test("a second request kills the runner and keeps the first code", () => {
    const machine = running();
    machine.feed(press("q"));
    expect(machine.feed({ type: "signal", signal: "SIGINT" })).toEqual([
      { type: "kill_runner" },
      exit(0),
    ]);
  });

  test("a runner that ignores the request is killed", () => {
    const machine = running();
    machine.feed({ type: "signal", signal: "SIGTERM" });
    expect(machine.feed({ type: "grace_expired" })).toEqual([
      printError("The runner did not stop; it was killed."),
      { type: "kill_runner" },
      exit(143),
    ]);
  });

  test("builds that end meanwhile are dropped; output is still shown", () => {
    const machine = running();
    machine.feed(press("q"));
    expect(machine.feed(...built(2))).toEqual([removed(2)]);
    expect(machine.feed(buildStarted(3), buildFailed(3))).toEqual([]);
    expect(machine.feed(press("r"))).toEqual([]);
    expect(
      machine.feed(
        line({ type: "console", session: 1, level: "log", text: "bye" }),
      ),
    ).toEqual([
      { type: "show_console", level: "log", text: "bye", bundle: bundleOf(1) },
    ]);
  });

  test("an answer that arrives meanwhile sends nothing", () => {
    const machine = new Machine();
    machine.feed(hello, windowOpened, ...built(1), ...built(2), press("q"));
    expect(machine.feed(started(1))).toEqual([]);
  });
});

describe("keys", () => {
  test("r reloads the newest bundle at once, even if a load is unanswered", () => {
    const machine = running();
    expect(machine.feed(press("r"))).toEqual([load(2, 1)]);
    expect(machine.feed(press("r"))).toEqual([load(3, 1)]);
    // The runner keeps only the newest load, so only the last one is answered.
    machine.feed(...built(2));
    expect(machine.feed(started(3))).toEqual([load(4, 2)]);
  });

  test("r takes a waiting bundle with it", () => {
    const machine = running();
    machine.feed(...built(2), ...built(3));
    expect(machine.feed(press("r"))).toEqual([load(3, 3)]);
    expect(machine.feed(started(2))).toEqual([]);
    expect(machine.feed(started(3))).toEqual([removed(1)]);
  });

  test("r reloads the last working version while the build fails", () => {
    const machine = running();
    machine.feed(buildStarted(2), buildFailed(2));
    expect(machine.feed(press("r"))).toEqual([
      print("The build is failing; reloading the last working version."),
      load(2, 1),
    ]);
    machine.feed(started(2), ...built(3), started(3));
    expect(machine.feed(press("r"))).toEqual([load(4, 3)]);
  });

  test("r before anything can load says so or waits", () => {
    const machine = new Machine();
    expect(machine.feed(press("r"))).toEqual([print("Nothing to reload yet.")]);
    expect(machine.feed(...built(1), press("r"))).toEqual([builtText]);
    expect(machine.feed(hello, windowOpened)).toEqual([load(1, 1)]);
  });

  test("other keys do nothing", () => {
    const machine = running();
    const before = machine.state;
    expect(machine.feed(press("x"), press("\r"), press("R"))).toEqual([]);
    expect(machine.state).toEqual(before);
  });

  test("no key does anything without a terminal", () => {
    const machine = running(false);
    const before = machine.state;
    expect(machine.feed(press("r"), press("q"), press("\u0003"))).toEqual([]);
    expect(machine.state).toEqual(before);
  });
});

test("a directory that cannot be watched is said, and nothing else changes", () => {
  const machine = running();
  const { state } = machine;
  expect(
    machine.feed({ type: "watch_failed", message: "EMFILE, watch '/app'" }),
  ).toEqual([
    printError(
      "Cannot watch for changes (EMFILE, watch '/app'); restart dekto dev to see them.",
    ),
  ]);
  expect(machine.state).toBe(state);
});

test("advance changes neither the state nor the input it is given", () => {
  const deepFreeze = <Value>(value: Value): Value => {
    if (typeof value === "object" && value !== null) {
      Object.freeze(value);
      for (const member of Object.values(value)) deepFreeze(member);
    }
    return value;
  };
  let state = deepFreeze(running().state);
  for (const input of [
    ...built(2),
    started(2),
    press("r"),
    ...built(3),
    started(3),
    line({ type: "stopped", session: 3, reason: "engine", detail: "" }),
    screenBuilt(1),
    started(4),
    buildStarted(4),
    buildFailed(4),
    screenFailed(2),
    press("q"),
    exited(0),
  ]) {
    deepFreeze(input);
    state = deepFreeze(advance(state, input).state);
  }
  expect(state.exited).toBe(true);
});
