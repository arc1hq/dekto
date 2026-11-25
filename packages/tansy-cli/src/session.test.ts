import { describe, expect, test } from "vitest";
import { buildFailure, type MappedError } from "./mapped-error.js";
import {
  advance,
  initialState,
  type SessionInput,
  type SessionOutput,
  type SessionState,
} from "./session.js";
import type { TansyPackage } from "./tansy-package.js";

/** Feeds inputs to the state machine and keeps what the last one produced. */
class Machine {
  state: SessionState;
  outputs: readonly SessionOutput[] = [];

  constructor(interactive = true, tansy: TansyPackage | null = null) {
    this.state = initialState({
      entry: "src/index.tsx",
      runnerPath: "/bin/runner",
      tansy,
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
    expect(machine.feed(loaded(1))).toEqual([print("Loaded src/index.tsx.")]);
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
    expect(machine.state.running).toEqual({ session: 1, bundle: bundleOf(1) });
    expect(machine.feed(press("r"))).toEqual([load(3, 2)]);
  });
});

describe("builds", () => {
  test("a failing first build waits for a fix", () => {
    const machine = new Machine();
    expect(
      machine.feed(hello, windowOpened, buildStarted(1), buildFailed(1)),
    ).toEqual([
      show(problem),
      printError("The build failed. Waiting for a fix."),
    ]);
    expect(machine.feed(...built(2))).toEqual([builtText, load(1, 2)]);
  });

  test("a later failure keeps the running session", () => {
    const machine = running();
    expect(machine.feed(buildStarted(2), buildFailed(2))).toEqual([
      show(problem),
      printError(
        "The build failed. The window keeps the last working version.",
      ),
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
    expect(running().feed(line(message))).toEqual([
      { type: "show_failure", line: message, bundle: bundleOf(1) },
    ]);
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
  ])("%j passes through and changes nothing", (text) => {
    for (const machine of [new Machine(), running()]) {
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
      outputs.map((output) =>
        output.type === "show_failure" ? output.bundle : output.type,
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

describe("the runner's greeting", () => {
  test("another line protocol ends the command with 1 before any load", () => {
    const machine = new Machine();
    machine.feed(...built(1));
    expect(machine.feed(line({ type: "hello", line_protocol: 2 }))).toEqual([
      printError(
        "The runner /bin/runner speaks line protocol 2, this tansy-cli speaks 1; install matching versions.",
      ),
      ...quitting,
    ]);
    expect(machine.feed(windowOpened)).toEqual([]);
    expect(machine.feed(exited(0))).toEqual([exit(1)]);
  });

  const tansy: TansyPackage = {
    directory: "/app/node_modules/tansy",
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
      const machine = new Machine(true, tansy);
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
          `The runner 0.3.0 at /bin/runner speaks protocol ${protocol} with host interface ${hostInterface}, but tansy 0.4.0 in /app/node_modules/tansy needs protocol 53 with host interface 3; install tansy and tansy-cli of the same release, or pass a matching runner with --runner <path>.`,
        ),
        ...quitting,
      ]);
      expect(machine.feed(windowOpened)).toEqual([]);
      expect(machine.feed(exited(0))).toEqual([exit(1)]);
    },
  );

  test("a runner that does not state its versions ends the command with 1", () => {
    const machine = new Machine(true, tansy);
    expect(machine.feed(greeting({ protocol: 53 }))).toEqual([
      printError(
        "The runner /bin/runner does not say which protocol it speaks, but tansy 0.4.0 in /app/node_modules/tansy needs protocol 53 with host interface 3; install tansy and tansy-cli of the same release, or pass a matching runner with --runner <path>.",
      ),
      ...quitting,
    ]);
  });

  test("another line protocol is named first", () => {
    const machine = new Machine(true, tansy);
    expect(
      machine.feed(line({ type: "hello", line_protocol: 2 }))[0],
    ).toMatchObject({
      text: expect.stringContaining("speaks line protocol 2"),
    });
  });

  test.each([
    ["the app's tansy", tansy, { protocol: 53, host_interface: 3 }],
    ["no tansy", null, { protocol: 99, host_interface: 99 }],
  ])("a runner that matches %s is loaded", (_what, needed, versions) => {
    const machine = new Machine(true, needed);
    machine.feed(...built(1), greeting({ runner: "0.3.0", ...versions }));
    expect(machine.feed(windowOpened)).toEqual([load(1, 1)]);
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
    press("q"),
    exited(0),
  ]) {
    deepFreeze(input);
    state = deepFreeze(advance(state, input).state);
  }
  expect(state.exited).toBe(true);
});
