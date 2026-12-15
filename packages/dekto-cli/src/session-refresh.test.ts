import { describe, expect, test } from "vitest";
import type { RefreshFailure } from "./lines.js";
import type { BuildRefresh, SessionInput, SessionOutput } from "./session.js";
import {
  buildFailed,
  buildScreen,
  buildStarted,
  buildSucceeded,
  builtText,
  exit,
  exited,
  hello,
  line,
  load,
  loaded,
  Machine,
  press,
  print,
  printError,
  problem,
  problems,
  quitting,
  removed,
  screenBuilt,
  show,
  started,
  waiting,
  windowOpened,
} from "./session-machine.test-helper.js";

// What the command does with Fast Refresh, one input at a time. `refresh-session.test.ts` has the
// same state machine with the real runner.

describe("Fast Refresh", () => {
  const SETTLE = "/app/settle.js";
  const patchPath = (build: number) => `/app/patch.${build}.js`;
  const helloRefresh = line({ type: "hello", line_protocol: 1, refresh: 1 });
  /** A build and what Fast Refresh made of it. */
  const builtWith = (build: number, refresh: BuildRefresh) => [
    buildStarted(build),
    buildSucceeded(build, { refresh }),
  ];
  const patch = (build: number, base = 1, bytes = 100): BuildRefresh => ({
    bundle: patchPath(build),
    base,
    bytes,
    settle: SETTLE,
  });
  const patched = (build: number, base?: number, bytes?: number) =>
    builtWith(build, patch(build, base, bytes));
  const refresh = (
    number: number,
    bundle: string,
    session = 1,
  ): SessionOutput => ({
    type: "send",
    command: { type: "refresh", session, refresh: number, bundle },
  });
  const timer = (number: number): SessionOutput => ({
    type: "start_refresh_timer",
    refresh: number,
    milliseconds: 2_000,
  });
  const counts = (build: number): SessionOutput => ({
    type: "patch_counts",
    bundle: patchPath(build),
  });
  const removedPatch = (build: number): SessionOutput => ({
    type: "remove",
    bundle: patchPath(build),
  });
  const refreshed = (number: number, result?: unknown, session = 1) =>
    line({
      type: "refreshed",
      session,
      refresh: number,
      ...(result === undefined
        ? {}
        : {
            result:
              typeof result === "string" ? result : JSON.stringify(result),
          }),
    });
  const ok = { refreshed: ["src/a.tsx"], changed: 1 };
  const refreshFailed = (
    number: number,
    reason: RefreshFailure,
    message = "why",
  ) =>
    line({
      type: "refresh_failed",
      session: 1,
      refresh: number,
      reason,
      message,
    });
  const exception = (session: number, rejection = false) =>
    line({ type: "exception", session, message: "no", stack: "", rejection });
  const expired = (number: number): SessionInput => ({
    type: "refresh_expired",
    refresh: number,
  });
  const first: BuildRefresh = { reload: null };
  const failureShown = expect.objectContaining({ type: "show_failure" });
  const screenAsked = (screen: number) =>
    expect.objectContaining({ type: "build_screen", screen });

  /** A machine whose app runs the full script of build 1 in session 1. */
  function refreshable(): Machine {
    const machine = new Machine();
    machine.feed(
      helloRefresh,
      windowOpened,
      ...builtWith(1, first),
      started(1),
      loaded(1),
    );
    return machine;
  }

  /** The same with the patch of build 2 unanswered, as refresh 1. */
  function refreshing(): Machine {
    const machine = refreshable();
    machine.feed(...patched(2));
    return machine;
  }

  /** The same with that patch run and the first settle script unanswered, as refresh 2. */
  function settling(): Machine {
    const machine = refreshing();
    machine.feed(refreshed(1, ok));
    return machine;
  }

  /** What is printed as `machine`'s next load, which is `session`, completes. */
  const printedBy = (machine: Machine, session: number) =>
    machine
      .feed(started(session), loaded(session))
      .flatMap((output) => (output.type === "print" ? [output.text] : []));

  test("a save is a patch that is done once what it queued has run", () => {
    const machine = refreshable();
    expect(machine.feed(...patched(2))).toEqual([
      builtText,
      timer(1),
      refresh(1, patchPath(2)),
    ]);
    expect(machine.feed(refreshed(1, ok))).toEqual([
      counts(2),
      refresh(2, SETTLE),
    ]);
    expect(machine.feed(refreshed(2, "settling"))).toEqual([
      refresh(3, SETTLE),
    ]);
    expect(machine.feed(refreshed(3, "settled"))).toEqual([
      print("Refreshed src/a.tsx."),
    ]);
    // The session is that of build 1, and so is the base of the next patch.
    expect(machine.feed(...patched(3))).toEqual([
      builtText,
      timer(4),
      refresh(4, patchPath(3)),
      removed(2),
    ]);
    expect(machine.state.running?.session).toBe(1);
  });

  test.each([
    [["a.tsx"], 1, "Refreshed a.tsx."],
    [["a.ts", "b.tsx"], 1, "Refreshed a.ts and 1 module that uses it."],
    [["a.ts", "b", "c"], 1, "Refreshed a.ts and 2 modules that use it."],
    [["a", "b"], 2, "Refreshed a and b."],
    [
      ["a", "b", "c", "d"],
      3,
      "Refreshed a, b and c, and 1 module that uses them.",
    ],
    [["a", "b", "c", "d"], 4, "Refreshed a, b, c and 1 more module."],
    [
      ["a", "b", "c", "d", "e", "f", "g"],
      5,
      "Refreshed a, b, c and 2 more modules, and 2 modules that use them.",
    ],
    [[], 0, "Nothing to refresh: the app runs this code."],
  ])("%j, of which %i changed, reads %j", (modules, changed, text) => {
    const machine = refreshing();
    machine.feed(refreshed(1, { refreshed: modules, changed }));
    expect(machine.feed(refreshed(2, "settled"))).toEqual([print(text)]);
  });

  describe("a build is loaded whole, and the terminal says why,", () => {
    test.each<[string, () => Machine, BuildRefresh, string]>([
      [
        "if the build says so",
        refreshable,
        { reload: "package.json changed" },
        "package.json changed",
      ],
      [
        "if the app is of another build than the patch is for",
        refreshable,
        patch(9, 7),
        "it was loaded again during the build",
      ],
      [
        "if the build had nothing to compare itself with",
        refreshable,
        first,
        "it was loaded again during the build",
      ],
      [
        "if the app was loaded as a plain bundle",
        () => {
          const machine = new Machine();
          machine.feed(helloRefresh, windowOpened);
          machine.feed(...builtWith(1, { unavailable: "no oxc" }));
          machine.feed(started(1), loaded(1));
          return machine;
        },
        patch(9),
        "what was running could not be refreshed",
      ],
      [
        "if the script of the app has not completed",
        () => {
          const machine = new Machine();
          machine.feed(helloRefresh, windowOpened, ...builtWith(1, first));
          machine.feed(started(1), loaded(1), press("r"), started(2));
          return machine;
        },
        patch(9),
        "it was still starting",
      ],
      [
        "if the app failed",
        () => {
          const machine = refreshable();
          machine.feed(exception(1));
          return machine;
        },
        patch(9),
        "it had failed",
      ],
      [
        "if an error screen is up",
        () => {
          const machine = refreshable();
          machine.feed(exception(1), screenBuilt(1), started(2), loaded(2));
          return machine;
        },
        patch(9),
        "it was not running",
      ],
    ])("%s", (_when, start, offer, reason) => {
      const machine = start();
      const session = machine.state.lastSession + 1;
      const outputs = machine.feed(...builtWith(9, offer));
      expect(outputs).toContainEqual(load(session, 9));
      expect(outputs).not.toContainEqual(
        expect.objectContaining({ type: "start_refresh_timer" }),
      );
      if ("bundle" in offer) expect(outputs).toContainEqual(removedPatch(9));
      expect(printedBy(machine, session)).toEqual([
        `Reloaded src/index.tsx: ${reason}.`,
      ]);
    });

    test("once the patches of a session have used up their budget", () => {
      const machine = refreshable();
      const save = (build: number, bytes: number, base: number) =>
        machine.feed(...patched(build, base, bytes));
      const half = 32 * 1024 * 1024;
      for (const [build, bytes] of [
        [2, half],
        [3, half],
      ] as const) {
        const number = machine.state.lastRefresh + 1;
        expect(save(build, bytes, 1)).toContainEqual(
          refresh(number, patchPath(build)),
        );
        machine.feed(refreshed(number, ok), refreshed(number + 1, "settled"));
      }
      expect(save(4, 1, 1)).toContainEqual(load(2, 4));
      expect(printedBy(machine, 2)).toEqual([
        "Reloaded src/index.tsx: after many refreshes, to free memory.",
      ]);
      // The new session has a budget of its own.
      expect(save(5, half, 4)).toContainEqual(
        refresh(machine.state.lastRefresh, patchPath(5), 2),
      );
    });
  });

  test.each([
    ["the app cannot refresh", helloRefresh, "src/a.tsx imports a data: URL"],
    ["the runner cannot", hello, "the runner /bin/runner takes no refreshes"],
  ])("if %s that is said once, and every save loads", (_who, greeting, why) => {
    const machine = new Machine();
    const save = (build: number) =>
      machine.feed(
        ...builtWith(
          build,
          greeting === hello ? patch(build) : { unavailable: why },
        ),
      );
    const said = print(
      `Fast Refresh is off, so every save reloads the app: ${why}.`,
    );
    machine.feed(greeting, windowOpened);
    expect(save(1)).toEqual([
      builtText,
      said,
      load(1, 1),
      ...(greeting === hello ? [removedPatch(1)] : []),
    ]);
    machine.feed(started(1), loaded(1));
    expect(save(2)).not.toContainEqual(said);
    expect(printedBy(machine, 2)).toEqual(["Reloaded src/index.tsx."]);
    // The app has no patch to wait for, so a build that fails is the error screen.
    expect(machine.feed(buildStarted(3), buildFailed(3))).toContainEqual(
      buildScreen(1, problems),
    );
  });

  test("another reason why the app cannot refresh is said, and the same one again later", () => {
    const machine = new Machine();
    machine.feed(helloRefresh, windowOpened);
    const said = (build: number, offer: BuildRefresh) => {
      const outputs = machine.feed(...builtWith(build, offer));
      machine.feed(started(build), loaded(build));
      return outputs.filter(({ type }) => type === "print").length;
    };
    // Each has the line of the build.
    expect(said(1, { unavailable: "one" })).toBe(2);
    expect(said(2, { unavailable: "one" })).toBe(1);
    expect(said(3, { unavailable: "two" })).toBe(2);
    expect(said(4, first)).toBe(1);
    expect(said(5, { unavailable: "two" })).toBe(2);
  });

  describe("the answer to a patch", () => {
    /** What it is, the answer, why the build is loaded then, and what goes first. */
    type AnswerCase = [string, SessionInput, string, SessionOutput[]];
    test.each<AnswerCase>([
      [
        "asks for a load",
        refreshed(1, { reload: "asks for a reload", module: "src/a.tsx" }),
        "src/a.tsx asks for a reload",
        [removedPatch(2)],
      ],
      ...(["superseded", "replaced", "not_running", "unreadable"] as const).map(
        (reason): AnswerCase => [
          `is ${reason}`,
          refreshFailed(1, reason, "gone"),
          "the refresh did not run (gone)",
          [removedPatch(2)],
        ],
      ),
      // Whether these count nobody knows, so the files stay.
      ...[
        undefined,
        "",
        JSON.stringify(ok).slice(0, -1),
        "null",
        "7",
        { loaded: 3 },
        { refreshed: "src/a.tsx", changed: 1 },
        { refreshed: [7], changed: 1 },
        { refreshed: ["src/a.tsx"] },
        { refreshed: ["src/a.tsx"], changed: 2 },
        { refreshed: ["src/a.tsx"], changed: -1 },
        { refreshed: ["src/a.tsx"], changed: 0.5 },
        { reload: "changed" },
      ].map(
        (result): AnswerCase => [
          `cannot be read: ${JSON.stringify(result)}`,
          refreshed(1, result),
          "the answer to the refresh could not be read",
          [],
        ],
      ),
    ])("%s: the build is loaded whole", (_what, answer, reason, removals) => {
      const machine = refreshing();
      expect(machine.feed(answer)).toEqual([...removals, load(2, 2)]);
      expect(printedBy(machine, 2)).toEqual([
        `Reloaded src/index.tsx: ${reason}.`,
      ]);
      // Patches for the new session work as before.
      expect(machine.feed(...patched(3, 2))).toContainEqual(
        refresh(machine.state.lastRefresh, patchPath(3), 2),
      );
    });

    test("does not come in time: one load, and the late answer is nothing", () => {
      const machine = refreshing();
      expect(machine.feed(expired(1))).toEqual([load(2, 2)]);
      expect(machine.feed(expired(1))).toEqual([]);
      expect(
        machine.feed(refreshFailed(1, "replaced"), refreshed(1, ok)),
      ).toEqual([]);
      expect(printedBy(machine, 2)).toEqual([
        "Reloaded src/index.tsx: it did not answer within 2 seconds.",
      ]);
    });

    test("of an older refresh expires nothing", () => {
      const machine = settling();
      machine.feed(refreshed(2, "settled"), ...patched(3));
      expect(machine.feed(expired(1))).toEqual([]);
      expect(machine.state.refreshing).not.toBeNull();
      expect(machine.feed(expired(3))).toEqual([load(2, 3)]);
    });

    test("a load that cannot be read leaves an app that takes no patch any more", () => {
      for (const failing of [
        [expired(1)],
        [press("r")],
        [refreshFailed(1, "unreadable")],
      ]) {
        const machine = refreshing();
        machine.feed(...failing);
        expect(
          machine.feed(
            line({ type: "load_failed", session: 2, message: "gone" }),
          ),
        ).toEqual([printError("The runner could not load the bundle: gone")]);
        expect(machine.feed(...patched(3))).toContainEqual(load(3, 3));
        expect(printedBy(machine, 3)).toEqual([
          "Reloaded src/index.tsx: what was running could not be refreshed.",
        ]);
      }
    });

    test.each(["failed", "stopped"] as const)(
      "%s waits for the line that says why, and it can be missing",
      (reason) => {
        for (const [start, removals] of [
          [refreshing, [removedPatch(2)]],
          [settling, []],
        ] as const) {
          const machine = start();
          const { lastRefresh } = machine.state;
          expect(machine.feed(refreshFailed(lastRefresh, reason))).toEqual(
            removals,
          );
          const waiting = machine.state;
          // A newer build waits for it, too, and is what is loaded then.
          expect(machine.feed(...patched(3))).toEqual([builtText, removed(2)]);
          expect(machine.feed(exception(1))).toEqual([
            failureShown,
            load(2, 3),
            removedPatch(3),
          ]);
          machine.state = waiting;
          expect(machine.feed(exception(1))).toEqual([
            failureShown,
            screenAsked(1),
          ]);
          machine.state = waiting;
          expect(machine.feed(expired(1))).toEqual([load(2, 2)]);
          expect(printedBy(machine, 2)).toEqual([
            "Reloaded src/index.tsx: it had failed.",
          ]);
          // It is no healthy app that a build error could leave up.
          machine.state = waiting;
          expect(machine.feed(buildStarted(3), buildFailed(3))).toContainEqual(
            buildScreen(1, problems),
          );
        }
      },
    );

    test("to a number that was never sent passes through", () => {
      const machine = refreshing();
      const before = machine.state;
      const text = '{"type":"refreshed","session":1,"refresh":2,"result":"{}"}';
      expect(machine.feed({ type: "runner_line", line: text })).toEqual([
        print(text),
      ]);
      expect(machine.state).toBe(before);
    });
  });

  describe("no success is printed", () => {
    const notDone = expect.objectContaining({
      text: expect.stringContaining("Refreshed"),
    });

    test("if the patch throws: the error screen, and the next save is a load", () => {
      const machine = refreshing();
      // The screen waits for the answer, which comes right behind.
      expect(machine.feed(exception(1))).toEqual([failureShown]);
      expect(machine.feed(refreshFailed(1, "failed"))).toEqual([
        removedPatch(2),
        screenAsked(1),
      ]);
      expect(
        machine.feed(screenBuilt(1), started(2), ...patched(3)),
      ).toContainEqual(load(3, 3));
      expect(printedBy(machine, 3)).toEqual([
        "Reloaded src/index.tsx: it was not running.",
      ]);
    });

    test.each([
      ["an exception", exception(1), refreshFailed(2, "failed")],
      [
        "a stop",
        line({ type: "stopped", session: 1, reason: "apply", detail: "op 3" }),
        refreshFailed(2, "stopped"),
      ],
      ["a rejection", exception(1, true), refreshed(2, "settled")],
    ])("if %s follows the patch's answer", (_what, failure, answer) => {
      const machine = settling();
      const outputs = machine.feed(failure, answer);
      expect(outputs).toEqual([failureShown, screenAsked(1)]);
      expect(outputs).not.toContainEqual(notDone);
    });

    test("if a rejection comes before it, though the patch counts", () => {
      const machine = refreshing();
      expect(machine.feed(exception(1, true), refreshed(1, ok))).toEqual([
        failureShown,
        counts(2),
        screenAsked(1),
      ]);
    });

    test("if a rejection comes before an answer that is none: the error screen", () => {
      for (const answer of [
        refreshFailed(1, "unreadable"),
        refreshed(1, "odd"),
        refreshed(1, { reload: "asks for a reload", module: "src/a.tsx" }),
      ]) {
        const machine = refreshing();
        const outputs = machine.feed(exception(1, true), answer);
        expect(outputs.at(-1)).toEqual(screenAsked(1));
        expect(outputs).not.toContainEqual(
          expect.objectContaining({ type: "send" }),
        );
      }
    });

    test("if the app does not go on: a load", () => {
      for (const [answer, reason] of [
        [expired(1), "it did not answer within 2 seconds"],
        [
          refreshFailed(2, "unreadable", "gone"),
          "nothing says whether the refresh worked (gone)",
        ],
        [refreshed(2, "odd"), "nothing says whether the refresh worked"],
      ] as const) {
        const machine = settling();
        // The app runs the patch's code, so its file stays.
        expect(machine.feed(answer)).toEqual([load(2, 2)]);
        expect(printedBy(machine, 2)).toEqual([
          `Reloaded src/index.tsx: ${reason}.`,
        ]);
      }
    });

    test("and a failure after it is shown as any other", () => {
      const machine = settling();
      machine.feed(refreshed(2, "settled"));
      expect(machine.feed(exception(1))).toEqual([
        failureShown,
        screenAsked(1),
      ]);
    });
  });

  test("a build waits for a refresh that is under way, and only the newest goes", () => {
    for (const [start, answers] of [
      [refreshing, [refreshed(1, ok), refreshed(2, "settled")]],
      [settling, [refreshed(2, "settled")]],
    ] as const) {
      const machine = start();
      // Nothing runs the full script of build 2, and no reload needs it any more.
      expect(machine.feed(...patched(3))).toEqual([builtText, removed(2)]);
      expect(machine.feed(...patched(4))).toEqual([
        builtText,
        removedPatch(3),
        removed(3),
      ]);
      const outputs = machine.feed(...answers);
      expect(outputs.slice(-3)).toEqual([
        print("Refreshed src/a.tsx."),
        timer(3),
        refresh(3, patchPath(4)),
      ]);
    }
  });

  test("a refresh that goes wrong loads the newest build, not its own", () => {
    const machine = refreshing();
    machine.feed(...patched(3));
    expect(machine.feed(refreshFailed(1, "unreadable", "gone"))).toEqual([
      removedPatch(2),
      load(2, 3),
      removedPatch(3),
    ]);
  });

  test("a build that waited behind a failure is loaded instead of the error screen", () => {
    const machine = refreshing();
    machine.feed(...patched(3), exception(1));
    expect(machine.feed(refreshFailed(1, "failed"))).toEqual([
      removedPatch(2),
      load(2, 3),
      removedPatch(3),
    ]);
    expect(printedBy(machine, 2)).toEqual([
      "Reloaded src/index.tsx: it had failed.",
    ]);
  });

  test("a build that comes too late takes its patch with it", () => {
    const late = refreshable();
    late.feed(buildStarted(3));
    expect(late.feed(buildSucceeded(2, { refresh: patch(2) }))).toEqual([
      removedPatch(2),
      removed(2),
    ]);
    const ending = refreshable();
    ending.feed(press("q"));
    expect(ending.feed(...patched(2))).toEqual([removedPatch(2), removed(2)]);
  });

  test("r during a refresh loads the newest build at once, and no answer counts", () => {
    for (const [start, answer] of [
      [refreshing, refreshed(1, ok)],
      [refreshing, refreshFailed(1, "replaced")],
      [settling, refreshed(2, "settled")],
      [settling, refreshFailed(2, "superseded")],
    ] as const) {
      const machine = start();
      expect(machine.feed(press("r"))).toEqual([load(2, 2)]);
      expect(machine.feed(answer, expired(1))).toEqual([]);
      expect(printedBy(machine, 2)).toEqual(["Reloaded src/index.tsx."]);
    }
  });

  test("r takes a patch that waits with it", () => {
    const machine = refreshing();
    machine.feed(...patched(3));
    expect(machine.feed(press("r"))).toEqual([load(2, 3), removedPatch(3)]);
  });

  test("quitting during a refresh sends nothing more and says nothing", () => {
    for (const start of [refreshing, settling]) {
      const machine = start();
      const number = machine.state.lastRefresh;
      expect(machine.feed(press("q"))).toEqual(quitting);
      expect(
        machine.feed(
          refreshed(number, number === 1 ? ok : "settled"),
          refreshFailed(number, "stopped"),
          expired(1),
        ),
      ).toEqual([]);
      expect(machine.feed(exited(0))).toEqual([exit(0)]);
    }
  });

  describe("a build that fails", () => {
    const keeps = [
      show(problem),
      printError("The build failed. The app keeps running; waiting for a fix."),
    ];
    const replaces = [show(problem), waiting];
    const failing = (build: number) => [
      buildStarted(build),
      buildFailed(build),
    ];

    test("leaves an app that can be refreshed as it is, also during a refresh", () => {
      for (const start of [refreshable, refreshing, settling]) {
        const machine = start();
        expect(machine.feed(...failing(3))).toEqual(keeps);
      }
      const machine = refreshable();
      machine.feed(...failing(2));
      expect(machine.feed(...patched(3))).toContainEqual(
        refresh(1, patchPath(3)),
      );
    });

    test("is the error screen of a first build", () => {
      const machine = new Machine();
      machine.feed(helloRefresh, windowOpened);
      expect(machine.feed(...failing(1))).toEqual([
        ...replaces,
        buildScreen(1, problems),
      ]);
    });

    test("is the error screen while one is up or on its way", () => {
      const failed = () => {
        const machine = refreshable();
        machine.feed(exception(1));
        return machine;
      };
      const up = failed();
      up.feed(screenBuilt(1), started(2), loaded(2));
      // The app that is starting is healthy once it has loaded, but the screen is asked for.
      const ahead = refreshable();
      ahead.feed(press("r"), ...failing(2), started(2), loaded(2));
      for (const [machine, screen] of [
        [failed(), 2],
        [up, 2],
        [ahead, 2],
      ] as const)
        expect(machine.feed(...failing(9))).toEqual([
          ...replaces,
          buildScreen(screen, problems),
        ]);
    });

    test("is the error screen while the app is on its way", () => {
      const sent = refreshable();
      sent.feed(press("r"));
      const starting = refreshable();
      starting.feed(press("r"), started(2));
      for (const machine of [sent, starting])
        expect(machine.feed(...failing(2))).toContainEqual(
          buildScreen(1, problems),
        );
    });

    test("leaves the app to fail by itself", () => {
      const machine = refreshable();
      machine.feed(...failing(2));
      expect(machine.feed(exception(1))).toEqual([
        failureShown,
        screenAsked(1),
      ]);
    });
  });
});
