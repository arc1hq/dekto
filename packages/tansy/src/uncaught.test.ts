import { describe, expect, test } from "vitest";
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
  Error,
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
  Error: ErrorConstructor;
}

function start(code = development, options: RealmOptions = {}) {
  const realm = createRealm(code, options);
  return { realm, api: realm.globals.api as Api };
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

  test("still reaches native and the console exactly as in production, and first", () => {
    const seen = [development, production].map((code) => {
      const order: string[] = [];
      const { realm, api } = start(code, {
        services: ({ errors }) => ({
          caught: (value) => order.push(`caught ${value} ${errors.length}`),
        }),
      });
      api.error(new api.Error("broken row"));
      realm.drain();
      return {
        order,
        logged: realm.errors.map(([text, error, info]) => [
          text,
          `${error}`,
          Object.keys(info as object),
        ]),
        batches: realm.batches,
      };
    });
    expect(seen[0]).toEqual({
      order: ["caught Error: broken row 0"],
      logged: [["Tansy React error", "Error: broken row", ["componentStack"]]],
      batches: [],
    });
    expect(seen[1]).toEqual(seen[0]);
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
      expect(realm.uncaught[0]?.message).toBe(message);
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
    const { realm, api } = start();
    api.bounded(new api.Error("bounded"));
    realm.drain();
    expect(realm.uncaught).toEqual([]);
    expect(realm.caught).toHaveLength(1);
    expect(realm.errors).toHaveLength(1);
    expect(realm.batches).toHaveLength(1);
  });

  test("an error React recovers from", () => {
    const { realm, api } = start();
    api.flaky(1);
    realm.drain();
    expect(realm.uncaught).toEqual([]);
    expect(realm.caught).toHaveLength(1);
    expect(realm.errors).toHaveLength(1);
    expect(realm.batches).toHaveLength(1);
  });

  test("null, the engine's heap-exhaustion signal", () => {
    const { realm, api } = start();
    api.error(null);
    realm.drain();
    expect(realm.uncaught).toEqual([]);
    expect(realm.caught).toEqual([null]);
    expect(realm.errors).toHaveLength(1);
  });

  test("a session that stops after the commit but before the task runs", () => {
    const { realm, api } = start(development, {
      services: ({ globals }) => ({
        // Queued ahead of the renderer's own task.
        caught: () =>
          (globals.setImmediate as typeof setImmediate)(() =>
            realm.fatal({ kind: "decode", message: "ops[0]" }),
          ),
      }),
    });
    api.error(new api.Error("broken row"));
    realm.drain();
    expect(realm.errors).toHaveLength(2);
    expect(realm.uncaught).toEqual([]);
  });

  test("a session that stops before the task runs", () => {
    const { realm, api } = start(development, {
      services: () => ({
        caught: () => realm.fatal({ kind: "decode", message: "ops[0]" }),
      }),
    });
    api.error(new api.Error("broken row"));
    realm.drain();
    expect(realm.errors).toHaveLength(2);
    expect(realm.uncaught).toEqual([]);
  });

  test("an uncaught error in production", () => {
    const { realm, api } = start(production);
    api.error(new api.Error("broken row"));
    realm.drain();
    expect(realm.uncaught).toEqual([]);
    expect(realm.caught).toHaveLength(1);
  });
});
