import { describe, expect, test } from "vitest";
import type { BuildRefresh, SessionOutput } from "./session.js";
import {
  buildFailed,
  buildScreen,
  buildStarted,
  buildSucceeded,
  built,
  builtText,
  hello,
  line,
  load,
  loaded,
  loadScreen,
  Machine,
  press,
  print,
  printError,
  problems,
  quitting,
  removed,
  running,
  screenBuilt,
  started,
  windowOpened,
} from "./session-machine.test-helper.js";

// `Reload` in the menu bar (HOT-1, 7): the runner's `reload` line does what the key `r` does,
// and however often either comes, one load at most waits behind the one that runs.

const chosen = line({ type: "reload" });
const reloadedText = print("Reloaded src/index.tsx.");

/** The two ways a person asks for a reload. */
const WAYS = [
  ["the item", chosen],
  ["r", press("r")],
] as const;

describe("the Reload item", () => {
  test("loads the newest bundle whole", () => {
    const machine = running();
    expect(machine.feed(chosen)).toEqual([load(2, 1)]);
    expect(machine.feed(started(2), loaded(2))).toContainEqual(reloadedText);
  });

  test("works without a terminal, where no key does", () => {
    const machine = running(false);
    expect(machine.feed(press("r"))).toEqual([]);
    expect(machine.feed(chosen)).toEqual([load(2, 1)]);
  });

  test("takes the app out of its error screen, also one on its way", () => {
    const failing = line({
      type: "exception",
      session: 1,
      message: "no",
      stack: "",
      rejection: false,
    });
    const up = running();
    up.feed(failing, screenBuilt(1), started(2), loaded(2));
    expect(up.feed(chosen)).toEqual([load(3, 1)]);
    const ahead = running();
    ahead.feed(failing);
    expect(ahead.feed(chosen)).toEqual([load(2, 1)]);
    expect(ahead.feed(screenBuilt(1))).toEqual([
      { type: "remove", bundle: "/app/error.1.js" },
    ]);
  });

  test("loads the last version that built while a build fails, and says so", () => {
    const machine = running();
    expect(machine.feed(buildStarted(2), buildFailed(2))).toContainEqual(
      buildScreen(1, problems),
    );
    expect(machine.feed(screenBuilt(1))).toEqual([loadScreen(2, 1)]);
    machine.feed(started(2), loaded(2));
    expect(machine.feed(chosen)).toEqual([
      print("The build is failing; reloading the last working version."),
      load(3, 1),
    ]);
  });

  test("says so while nothing has built", () => {
    const machine = new Machine();
    machine.feed(hello, windowOpened);
    expect(machine.feed(chosen)).toEqual([print("Nothing to reload yet.")]);
    expect(machine.feed(...built(1))).toEqual([builtText, load(1, 1)]);
  });

  test("waits for the window, as the first load does", () => {
    const machine = new Machine();
    machine.feed(hello, ...built(1));
    expect(machine.feed(chosen)).toEqual([]);
    expect(machine.feed(windowOpened)).toEqual([load(1, 1)]);
  });

  test("does nothing once the command is ending", () => {
    const machine = running();
    expect(machine.feed(press("q"))).toEqual(quitting);
    expect(machine.feed(chosen)).toEqual([]);
  });

  test("of a runner that has not said hello ends the command, as any other line does", () => {
    const machine = new Machine();
    expect(machine.feed(chosen)).toEqual([
      printError(
        'The runner /bin/runner sent "reload" before "hello"; it does not speak line protocol 1.',
      ),
      ...quitting,
    ]);
  });

  test("starts the state afresh while a refresh is pending, whose answers then count for nothing", () => {
    const refreshed = (refresh: number, result: string) =>
      line({ type: "refreshed", session: 1, refresh, result });
    const counts = JSON.stringify({ refreshed: ["src/a.tsx"], changed: 1 });
    const patch: BuildRefresh = {
      bundle: "/app/patch.2.js",
      base: 1,
      bytes: 100,
      settle: "/app/settle.js",
    };
    for (const [before, late] of [
      [[], refreshed(1, counts)],
      [[refreshed(1, counts)], refreshed(2, "settled")],
    ] as const) {
      const machine = new Machine();
      machine.feed(
        line({ type: "hello", line_protocol: 1, refresh: 1 }),
        windowOpened,
        buildStarted(1),
        buildSucceeded(1, { refresh: { reload: null } }),
        started(1),
        loaded(1),
        buildStarted(2),
        buildSucceeded(2, { refresh: patch }),
        ...before,
      );
      expect(machine.state.refreshing).not.toBeNull();
      // The whole bundle of the build, under a new session: no `refresh` line.
      expect(machine.feed(chosen)).toEqual([load(2, 2)]);
      expect(machine.feed(late)).toEqual([]);
      expect(machine.feed({ type: "refresh_expired", refresh: 1 })).toEqual([]);
      expect(machine.feed(started(2), loaded(2))).toContainEqual(reloadedText);
    }
  });
});

describe.each(WAYS)("asked for many times with %s", (_, ask) => {
  const times = (count: number) => Array.from({ length: count }, () => ask);

  test("one more load at most waits behind the one that runs", () => {
    const machine = running();
    expect(machine.feed(...times(50))).toEqual([load(2, 1), load(3, 1)]);
    // The runner serves the first, then the newest. Its script runs, so one waits again.
    expect(machine.feed(started(2), ...times(50))).toEqual([]);
    expect(machine.feed(started(3), ...times(50))).toEqual([load(4, 1)]);
    expect(machine.feed(started(4), loaded(4))).toContainEqual(reloadedText);
    expect(machine.feed(...times(50))).toEqual([load(5, 1), load(6, 1)]);
  });

  test("a session that blocks at its start is replaced each time it is asked for", () => {
    const machine = new Machine();
    machine.feed(hello, windowOpened, ...built(1), started(1));
    for (const session of [2, 3, 4]) {
      expect(machine.feed(...times(50))).toEqual([load(session, 1)]);
      expect(machine.feed(started(session))).toEqual([]);
    }
  });

  test("a newer build and an error screen that wait are not held back by it", () => {
    const newer = running();
    newer.feed(...times(2), ...built(2));
    expect(newer.feed(...times(2))).toEqual([load(4, 2)]);
    const failing = running();
    failing.feed(...times(2), buildStarted(2), buildFailed(2));
    const outputs: readonly SessionOutput[] = failing.feed(...times(2));
    expect(outputs).toContainEqual(load(4, 1));
    // The screen that was asked for is of no use any more.
    expect(failing.feed(screenBuilt(1))).toEqual([
      { type: "remove", bundle: "/app/error.1.js" },
    ]);
  });

  test("a load that cannot be read makes way for the next", () => {
    const machine = running();
    machine.feed(...times(2));
    machine.feed(line({ type: "load_failed", session: 3, message: "gone" }));
    expect(machine.feed(ask)).toEqual([load(4, 1)]);
  });

  test("files are kept until no load needs them", () => {
    const machine = running();
    machine.feed(...times(9), ...built(2));
    expect(machine.feed(started(3))).toEqual([load(4, 2)]);
    // The session before the one that runs may still fail, which its bundle explains.
    expect(machine.feed(started(4), ask)).toEqual([load(5, 2)]);
    expect(machine.feed(started(5))).toEqual([removed(1)]);
  });
});
