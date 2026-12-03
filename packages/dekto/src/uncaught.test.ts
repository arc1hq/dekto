import { describe, expect, test } from "vitest";
import type { Fatal } from "./host.js";
import {
  compile,
  createRealm,
  type RealmOptions,
} from "./realm.test-helper.js";

const source = `
import { Component, createElement as h, useState } from "react";
import { render, Text, View } from "./src/index.ts";
const state = { thrown: undefined, attempts: 0, failures: 0 };
let setFailing;
function Thrower() { throw state.thrown }
function Flaky() { if (state.attempts++ < state.failures) throw Error("flaky"); return h(Text, null, "steady") }
function Switch() {
  const [failing, set] = useState(false);
  setFailing = set;
  return h(View, null, failing ? h(Thrower) : h(Text, null, "fine"));
}
class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? h(Text, null, "caught") : this.props.children }
}
globalThis.api = {
  error(value) { state.thrown = value; render(h(View, null, h(Thrower))) },
  siblings(value) { state.thrown = value; render(h(View, null, h(Thrower), h(Thrower))) },
  bounded(value) { state.thrown = value; render(h(Boundary, null, h(Thrower))) },
  flaky(failures) { state.failures = failures; render(h(Flaky)) },
  switch() { render(h(Switch)) },
  fail(value) { state.thrown = value; setFailing(true) },
  text(value) { render(h(Text, null, value)) },
  frozen() { return Object.freeze(Error("frozen")) },
  hostile(keys) {
    const error = new TypeError("hostile");
    // V8 makes it of the other two when it is first read.
    void error.stack;
    for (const key of keys)
      Object.defineProperty(error, key, { get() { throw Error("from a getter") } });
    return error;
  },
  unreadable() {
    return new Proxy({ toString() { throw Error("no text") } }, {
      getPrototypeOf() { throw Error("no prototype") },
    });
  },
  Error,
  RangeError,
};`;
const [development, production] = await Promise.all([
  compile(source),
  compile(source, { production: true, minify: true }),
]);

interface Api {
  error(value: unknown): void;
  siblings(value: unknown): void;
  bounded(value: unknown): void;
  flaky(failures: number): void;
  switch(): void;
  fail(value: unknown): void;
  text(value: string): void;
  frozen(): Error;
  /** A `TypeError` whose named properties throw when they are read. */
  hostile(keys: readonly string[]): Error;
  /** A value whose prototype and text cannot be read. */
  unreadable(): unknown;
  Error: ErrorConstructor;
  RangeError: RangeErrorConstructor;
}

/** A realm, and the arguments of every `console.error` in it and of nothing else. */
function start(code = development, options: RealmOptions = {}) {
  const logged: unknown[][] = [];
  const realm = createRealm(code, {
    ...options,
    globals: {
      console: {
        warn() {},
        error(...args: unknown[]) {
          logged.push(args);
        },
      },
    },
  });
  return { realm, logged, api: realm.globals.api as Api };
}

describe("an uncaught React error in development", () => {
  test("is rethrown once, with its own stack and React's", () => {
    const { realm, api } = start();
    const error = new api.Error("broken row");
    const { stack } = error;
    api.error(error);
    realm.drain();
    expect(realm.uncaught).toHaveLength(1);
    const [uncaught] = realm.uncaught;
    expect(uncaught?.message).toBe("broken row");
    const [own, components] = uncaught?.stack.split("\ncomponent stack:") ?? [];
    expect(own).toBe(stack);
    expect(components).toMatch(/^\n +at Thrower .*\n +at View/);
    // The app's error is not changed.
    expect(error.stack).toBe(stack);
  });

  test("reaches native at once as in production, and the console not at all", () => {
    const seen = [development, production].map((code) => {
      const { realm, logged, api } = start(code);
      const error = new api.Error("broken row");
      let reported = 0;
      const caught = realm.host.caught;
      realm.host.caught = (value) => {
        reported = realm.uncaught.length + realm.rethrown.length;
        caught(value);
      };
      api.error(error);
      realm.drain();
      expect(realm.caught).toEqual([error]);
      expect(reported).toBe(0);
      return {
        logged,
        uncaught: realm.uncaught,
        rethrown: realm.rethrown,
        batches: realm.batches,
      };
    });
    expect(seen).toEqual([
      {
        logged: [],
        uncaught: [expect.anything()],
        rethrown: [],
        batches: [],
      },
      {
        logged: [
          [
            "Dekto React error",
            expect.objectContaining({ message: "broken row" }),
            { componentStack: expect.any(String) },
          ],
        ],
        uncaught: [],
        rethrown: [expect.objectContaining({ message: "broken row" })],
        batches: [],
      },
    ]);
  });

  test("keeps the name of its error", () => {
    const { realm, api } = start();
    const named = new api.Error("named");
    named.name = "RowError";
    for (const error of [new api.RangeError("range"), named]) {
      api.error(error);
      realm.drain();
    }
    expect(realm.uncaught.map(({ name, message }) => [name, message])).toEqual([
      ["RangeError", "range"],
      ["RowError", "named"],
    ]);
  });

  test.each([
    [["name"], "Error", "hostile"],
    [["message"], "TypeError", ""],
    [["stack"], "TypeError", "hostile"],
    [["name", "message", "stack"], "Error", ""],
  ])("whose %j cannot be read is still reported", (keys, name, message) => {
    const { realm, api } = start();
    api.error(api.hostile(keys));
    realm.drain();
    expect(realm.uncaught).toHaveLength(1);
    expect(realm.uncaught[0]).toMatchObject({ name, message });
    expect(realm.uncaught[0]?.stack).toMatch(
      keys.includes("stack")
        ? /^\ncomponent stack:\n/
        : /\n {4}at .*\ncomponent stack:\n +at Thrower/s,
    );
  });

  test("without a name, a message and a stack is still reported", () => {
    const { realm, api } = start();
    const keys = ["name", "message", "stack"];
    const absent = Object.fromEntries(keys.map((key) => [key, undefined]));
    api.error(Object.assign(new api.Error("absent"), absent));
    realm.drain();
    expect(realm.uncaught).toMatchObject([{ name: "Error", message: "" }]);
    expect(realm.uncaught[0]?.stack).toMatch(/^\ncomponent stack:\n/);
  });

  test("that is nothing anyone can read is still reported", () => {
    const { realm, api } = start();
    api.error(api.unreadable());
    realm.drain();
    expect(realm.uncaught).toMatchObject([
      { name: "", message: "a value without a text" },
    ]);
  });

  test("leaves React and the session working", () => {
    const { realm, api } = start();
    api.switch();
    realm.drain();
    api.fail(new api.Error("update"));
    realm.drain();
    expect(realm.uncaught.map(({ message }) => message)).toEqual(["update"]);
    expect(realm.batches).toHaveLength(2);
    expect(realm.batches[1]?.ops.every(({ op }) => op !== "create")).toBe(true);
    api.text("again");
    realm.drain();
    expect(realm.batches).toHaveLength(3);
  });

  test("is one report for two failing siblings", () => {
    const { realm, api } = start();
    api.siblings(new api.Error("both"));
    realm.drain();
    expect(realm.uncaught).toHaveLength(1);
  });

  test("is reported again when it happens again", () => {
    const { realm, api } = start();
    const error = new api.Error("repeated");
    for (let count = 1; count <= 2; count++) {
      api.error(error);
      realm.drain();
      expect(realm.uncaught).toHaveLength(count);
    }
    expect(realm.uncaught[1]?.stack.split("component stack:")).toHaveLength(2);
  });

  test.each([
    ["a string", "text", "text"],
    ["undefined", undefined, "undefined"],
    ["a number", 7, "7"],
    ["an object", { reason: 1 }, "[object Object]"],
  ])(
    "that is %s is an error with a component stack only",
    (_, value, message) => {
      const { realm, api } = start();
      api.error(value);
      realm.drain();
      expect(realm.uncaught).toHaveLength(1);
      expect(realm.uncaught[0]).toMatchObject({ name: "", message });
      expect(realm.uncaught[0]?.stack).toMatch(
        /^\ncomponent stack:\n +at Thrower/,
      );
    },
  );

  test("that is frozen is still reported", () => {
    const { realm, api } = start();
    api.error(api.frozen());
    realm.drain();
    expect(realm.uncaught.map(({ message }) => message)).toEqual(["frozen"]);
  });
});

describe("nothing is rethrown for", () => {
  test("an error a boundary catches", () => {
    const { realm, logged, api } = start();
    api.bounded(new api.Error("bounded"));
    realm.drain();
    expect(realm.uncaught).toEqual([]);
    expect(realm.caught).toHaveLength(1);
    expect(logged).toHaveLength(1);
    expect(realm.batches).toHaveLength(1);
  });

  test("an error React recovers from", () => {
    const { realm, logged, api } = start();
    api.flaky(1);
    realm.drain();
    expect(realm.uncaught).toEqual([]);
    expect(realm.caught).toHaveLength(1);
    expect(logged).toHaveLength(1);
    expect(realm.batches).toHaveLength(1);
  });

  test("null, the engine's heap-exhaustion signal", () => {
    const { realm, logged, api } = start();
    api.error(null);
    realm.drain();
    expect(realm.uncaught).toEqual([]);
    expect(realm.caught).toEqual([null]);
    expect(logged).toEqual([
      [
        "Dekto React error: out of memory (JS heap exhausted; engine threw null)",
      ],
    ]);
  });

  const stop: Fatal = { kind: "decode", message: "ops[0]" };
  const line = (message: string) => [
    "Dekto React error",
    expect.objectContaining({ message }),
    { componentStack: expect.stringContaining("at Thrower") },
  ];
  const fatal = [expect.stringContaining("malformed commit at ops[0]")];

  test("errors of a session that stops before their tasks run; they are console lines", () => {
    const { realm, logged, api } = start();
    // Only the task the renderer queues after each `caught` waits, as behind a busy loop.
    const rethrows: (() => void)[] = [];
    const { setImmediate } = realm.globals;
    realm.host.caught = () => {
      realm.globals.setImmediate = (task: () => void) => {
        rethrows.push(task);
        realm.globals.setImmediate = setImmediate;
      };
    };
    for (const message of ["first", "second"]) {
      api.error(new api.Error(message));
      realm.drain();
    }
    expect(rethrows).toHaveLength(2);
    expect(logged).toEqual([]);
    realm.fatal(stop);
    expect(logged).toEqual([line("first"), line("second"), fatal]);
    for (const task of rethrows) task();
    expect(logged).toHaveLength(3);
  });

  test("an error that itself stops the session; it is a console line", () => {
    const { realm, logged, api } = start(development, {
      services: () => ({ caught: () => realm.fatal(stop) }),
    });
    api.error(new api.Error("broken row"));
    realm.drain();
    expect(logged).toEqual([fatal, line("broken row")]);
    expect(realm.uncaught).toEqual([]);
  });

  test("an error of a session that has stopped; it is a console line", () => {
    const { realm, logged, api } = start();
    api.switch();
    realm.drain();
    api.fail(new api.Error("too late"));
    realm.fatal(stop);
    realm.drain();
    expect(logged).toEqual([fatal, line("too late")]);
    expect(realm.uncaught).toEqual([]);
  });
});

describe("an uncaught React error in production", () => {
  const line = (error: unknown) => [
    "Dekto React error",
    error,
    { componentStack: expect.any(String) },
  ];

  test("is logged and thrown again, as it is, from a task of its own", () => {
    const { realm, logged, api } = start(production);
    const error = new api.Error("broken row");
    api.error(error);
    realm.drain();
    expect(realm.rethrown).toEqual([error]);
    expect(realm.caught).toEqual([error]);
    expect(logged).toEqual([line(error)]);
    expect(realm.uncaught).toEqual([]);
  });

  test.each([
    ["a string", () => "text"],
    ["undefined", () => undefined],
    ["a frozen error", (api: Api) => api.frozen()],
    [
      "an error none of whose properties can be read",
      (api: Api) => api.hostile(["name", "message", "stack"]),
    ],
    ["a value nobody can read", (api: Api) => api.unreadable()],
  ])("that is %s is thrown again as it is", (_, make) => {
    const { realm, logged, api } = start(production);
    const value = make(api);
    api.error(value);
    realm.drain();
    expect(realm.rethrown).toHaveLength(1);
    expect(realm.rethrown[0]).toBe(value);
    expect(logged).toHaveLength(1);
  });

  test("is logged at once, so a session that stops before the task runs still says it", () => {
    const { realm, logged, api } = start(production);
    const rethrows: (() => void)[] = [];
    const { setImmediate } = realm.globals;
    realm.host.caught = () => {
      realm.globals.setImmediate = (task: () => void) => {
        rethrows.push(task);
        realm.globals.setImmediate = setImmediate;
      };
    };
    const error = new api.Error("first");
    api.error(error);
    realm.drain();
    expect(rethrows).toHaveLength(1);
    expect(logged).toEqual([line(error)]);
  });

  test.each([
    [
      "an error a boundary catches",
      (api: Api) => api.bounded(new api.Error("bounded")),
    ],
    ["an error React recovers from", (api: Api) => api.flaky(1)],
  ])("is not, and nothing is thrown again for %s", (_, run) => {
    const { realm, logged, api } = start(production);
    run(api);
    realm.drain();
    expect(realm.rethrown).toEqual([]);
    expect(realm.caught).toHaveLength(1);
    expect(logged).toHaveLength(1);
    expect(realm.batches).toHaveLength(1);
  });

  test("is not thrown again when it is null, the engine's heap-exhaustion signal", () => {
    const { realm, logged, api } = start(production);
    api.error(null);
    realm.drain();
    expect(realm.rethrown).toEqual([]);
    expect(realm.caught).toEqual([null]);
    expect(logged).toEqual([
      [
        "Dekto React error: out of memory (JS heap exhausted; engine threw null)",
      ],
    ]);
  });
});
