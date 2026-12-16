import { describe, expect, test } from "vitest";
import { buildFailure } from "./mapped-error.js";
import type { BuildRefresh, SessionInput, SessionOutput } from "./session.js";
import {
  buildFailed,
  buildScreen,
  buildStarted,
  buildSucceeded,
  built,
  line,
  load,
  loaded,
  Machine,
  press,
  problem,
  problems,
  quitting,
  screenBuilt,
  screenFailed,
  show,
  started,
  windowOpened,
} from "./session-machine.test-helper.js";

// When the window says that the build fails, one input at a time.

const TEXT = "Build failed: Expected expression";
const FIRST: BuildRefresh = { reload: null };

const notice = (session: number, text?: string): SessionOutput => ({
  type: "send",
  command: { type: "notice", session, ...(text === undefined ? {} : { text }) },
});
const helloWith = (members: object) =>
  line({ type: "hello", line_protocol: 1, ...members });
const failed = (build: number): SessionInput[] => [
  buildStarted(build),
  buildFailed(build),
];
const patched = (build: number): SessionInput[] => [
  buildStarted(build),
  buildSucceeded(build, {
    refresh: {
      bundle: `/app/patch.${build}.js`,
      base: 1,
      bytes: 1,
      settle: "/app/settle.js",
    },
  }),
];
const exception = (session: number, rejection: boolean) =>
  line({ type: "exception", session, message: "no", stack: "", rejection });

/** What the outputs tell the runner to show. */
const notices = (outputs: readonly SessionOutput[]) =>
  outputs.filter(
    (output) => output.type === "send" && output.command.type === "notice",
  );

/** A machine whose app runs in session 1 and can be refreshed. */
function running(hello: object = { refresh: 1, notice: 1 }): Machine {
  const machine = new Machine();
  machine.feed(
    helloWith(hello),
    windowOpened,
    buildStarted(1),
    buildSucceeded(1, { refresh: FIRST }),
    started(1),
    loaded(1),
  );
  return machine;
}

/** The same with the build failed and the notice up. */
function failing(): Machine {
  const machine = running();
  machine.feed(...failed(2));
  return machine;
}

describe("the notice of a build that failed", () => {
  test("is over an app that keeps running", () => {
    expect(notices(running().feed(...failed(2)))).toEqual([notice(1, TEXT)]);
  });

  test("goes with the next good build, before the app has run it", () => {
    expect(notices(failing().feed(...patched(3)))).toEqual([notice(1)]);
  });

  test("is sent once for one text and again for another", () => {
    const machine = failing();
    expect(notices(machine.feed(...failed(3)))).toEqual([]);
    const other: SessionInput = {
      type: "build_failed",
      build: 4,
      errors: [buildFailure("Unexpected end of file"), problem],
    };
    expect(notices(machine.feed(buildStarted(4), other))).toEqual([
      notice(1, "Build failed: Unexpected end of file"),
    ]);
  });

  test("names an error and not a warning before it", () => {
    const warning = { ...buildFailure("odd"), kind: "warning" } as const;
    expect(
      notices(
        running().feed(buildStarted(2), {
          type: "build_failed",
          build: 2,
          errors: [warning, problem],
        }),
      ),
    ).toEqual([notice(1, TEXT)]);
  });

  test("is up without an error to name", () => {
    const warning = { ...problem, kind: "warning" } as const;
    const machine = running({ notice: 1 });
    expect(
      machine.feed(buildStarted(2), {
        type: "build_failed",
        build: 2,
        errors: [warning],
      }),
    ).toEqual([
      show(warning),
      expect.objectContaining({ type: "print_error" }),
      notice(1, "Build failed"),
    ]);
  });

  test("is not sent to a runner that does not take it", () => {
    for (const hello of [{ refresh: 1 }, { refresh: 1, notice: 2 }]) {
      const machine = running(hello);
      expect(notices(machine.feed(...failed(2), ...patched(3)))).toEqual([]);
    }
  });

  test("a load takes it away with its session, and the next session gets its own", () => {
    const machine = failing();
    expect(machine.feed(press("r"))).toContainEqual(load(2, 1));
    expect(notices(machine.feed(started(2)))).toEqual([]);
    expect(notices(machine.feed(loaded(2)))).toEqual([notice(2, TEXT)]);
  });

  test("a good build that is loaded whole needs no line", () => {
    const machine = failing();
    const outputs = machine.feed(...built(3), started(2), loaded(2));
    expect(outputs).toContainEqual(load(2, 3));
    expect(notices(outputs)).toEqual([]);
  });

  test("goes when the good build could not be loaded", () => {
    const machine = failing();
    machine.feed(...built(3));
    expect(
      notices(
        machine.feed(
          line({ type: "load_failed", session: 2, message: "gone" }),
        ),
      ),
    ).toEqual([notice(1)]);
  });

  test("an app that failed has the error screen instead", () => {
    for (const rejection of [true, false]) {
      const machine = failing();
      expect(notices(machine.feed(exception(1, rejection)))).toEqual([
        notice(1),
      ]);
      const outputs = machine.feed(screenBuilt(1), started(2), loaded(2));
      expect(notices(outputs)).toEqual([]);
    }
  });

  test("an app that is replaced by the error screen gets none", () => {
    const machine = running({ notice: 1 });
    const outputs = machine.feed(
      ...failed(2),
      screenBuilt(1),
      started(2),
      loaded(2),
    );
    expect(outputs).toContainEqual(buildScreen(1, problems));
    expect(notices(outputs)).toEqual([]);
  });

  test("is up when the error screen cannot be built", () => {
    const machine = running({ notice: 1 });
    expect(notices(machine.feed(...failed(2)))).toEqual([]);
    expect(notices(machine.feed(screenFailed(1)))).toEqual([notice(1, TEXT)]);
  });

  test("waits for the script of the app that starts", () => {
    const machine = new Machine();
    machine.feed(
      helloWith({ refresh: 1, notice: 1 }),
      windowOpened,
      buildStarted(1),
      buildSucceeded(1, { refresh: FIRST }),
    );
    machine.feed(buildStarted(2), {
      type: "build_failed",
      build: 2,
      errors: [],
    });
    expect(notices(machine.feed(started(1)))).toEqual([]);
    expect(notices(machine.feed(loaded(1)))).toEqual([
      notice(1, "Build failed"),
    ]);
  });

  test("nothing is sent once the command is ending", () => {
    const machine = failing();
    expect(machine.feed(press("q"))).toEqual(quitting);
    expect(notices(machine.feed(...failed(3), exception(1, true)))).toEqual([]);
  });
});
