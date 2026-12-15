import { setImmediate } from "node:timers/promises";
import { expect, test } from "vitest";
import { textAfter } from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type { ServiceHost } from "../../../packages/dekto/src/host.js";
import type {
  NativeModuleInfo,
  NativeValue,
} from "../../../packages/dekto/src/native-modules.js";
import type { Batch } from "../../../packages/dekto/src/protocol.js";
import {
  compile,
  createRealm,
} from "../../../packages/dekto/src/realm.test-helper.js";

// The example in a realm whose host serves `greeting` and `ticker` as the example's own
// runner does (native/src), under host interface 5.

const code = await compile(`import '../../examples/native/src/index.tsx';`);

type Request = Parameters<ServiceHost["module"]>[0];

type Message = { module: string; event: string; value: NativeValue };

const REGISTRY: readonly NativeModuleInfo[] = Object.freeze([
  Object.freeze({
    name: "greeting",
    version: 1,
    functions: Object.freeze(["hello", "crash"]),
  }),
  Object.freeze({
    name: "ticker",
    version: 1,
    functions: Object.freeze(["start", "stop", "running"]),
  }),
]);

/** An error as the host builds one: own `code`, and `reason` for `module_failed`. */
function hostError(code: string, message: string, reason?: string): Error {
  return Object.assign(new Error(message), {
    code,
    ...(reason === undefined ? {} : { reason }),
  });
}

const crashed = () =>
  hostError("module_crashed", "native module: module_crashed");

/** What the example's runner does with one call, by the rules of native/src. */
function serve(
  state: { crashed: boolean; running: boolean },
  { module, function: name, arguments: args }: Request,
): NativeValue {
  if (module === "greeting") {
    if (state.crashed) throw crashed();
    if (name === "crash") {
      state.crashed = true;
      throw crashed();
    }
    const person = typeof args[0] === "string" ? args[0].trim() : "";
    if (person === "")
      throw hostError(
        "module_failed",
        "hello needs a name that is not blank",
        "empty_name",
      );
    return `Hello, ${person}!`;
  }
  if (name === "running") return state.running;
  state.running = name === "start";
  return null;
}

/**
 * The example with a host that serves `modules` (the stock runner's are empty) and a
 * ticker that is `running` when the bundle starts.
 */
function app(modules: readonly NativeModuleInfo[] = REGISTRY, running = false) {
  const state = { crashed: false, running };
  const requests: Request[] = [];
  let listener: ((message: Message) => void) | undefined;
  const realm = createRealm(code, {
    settle: true,
    caught: "errors",
    services: () => ({
      modules,
      module(request: Request) {
        requests.push(request);
        try {
          return Promise.resolve(serve(state, request));
        } catch (error) {
          return Promise.reject(error);
        }
      },
      listenModules(callback: (message: Message) => void) {
        listener = callback;
      },
    }),
  });
  /** Every live node's raw text or accessibility label, after the batches so far. */
  const nodes = () => {
    const live = new Map<number, { raw?: string; label?: string }>();
    for (const op of realm.batches.flatMap((batch: Batch) => batch.ops))
      if (op.op === "create") {
        const label = (op.kind.view ?? op.kind.text_input)?.accessibility
          ?.label;
        live.set(
          op.id,
          op.kind.raw !== undefined
            ? { raw: op.kind.raw }
            : label === undefined
              ? {}
              : { label },
        );
      } else if (op.op === "text" || op.op === "append_text")
        live.set(op.id, { raw: textAfter(op, live.get(op.id)?.raw) });
      else if (op.op === "destroy") live.delete(op.id);
      else if (op.op === "patch") {
        const change = op.props.accessibility;
        if (change === "reset") live.set(op.id, {});
        else if (typeof change === "object" && "set" in change)
          live.set(
            op.id,
            change.set.label === undefined ? {} : { label: change.set.label },
          );
      }
    return live;
  };
  const texts = () => [...nodes().values()].flatMap(({ raw }) => raw ?? []);
  /** The id of the live node labelled `label`: a Button, or the TextInput. */
  const labelled = (label: string) => {
    const found = [...nodes()].find(([, node]) => node.label === label);
    if (found === undefined) throw new Error(`Missing ${label}`);
    return found[0];
  };
  /** Lets the host's replies settle, as a later native turn would, then drains. */
  const settled = async () => {
    await setImmediate();
    realm.drain();
  };
  return {
    realm,
    state,
    requests,
    texts,
    async press(label: string) {
      realm.event({
        node: labelled(label),
        kind: "press",
        priority: "discrete",
      });
      await settled();
    },
    type(text: string) {
      realm.event({
        node: labelled("Name"),
        kind: "change_text",
        priority: "discrete",
        text,
        revision: 1,
        selection: { anchor: text.length, head: text.length },
        composing: null,
        sync: false,
      });
    },
    /** One native turn that delivers a module event, then drains. */
    emit(module: string, event: string, value: NativeValue) {
      listener?.({ module, event, value });
      realm.drain();
    },
    settled,
  };
}

test("Greet calls greeting.hello with the field's text and shows the result", async () => {
  const runtime = app();
  await runtime.settled();
  runtime.type("Grace");
  await runtime.press("Greet");
  expect(runtime.requests).toContainEqual({
    module: "greeting",
    function: "hello",
    arguments: ["Grace"],
  });
  expect(runtime.texts()).toContain("greeting.hello: Hello, Grace!");
  expect(runtime.realm.errors).toEqual([]);
});

test("a blank name shows the module's own error with its reason", async () => {
  const runtime = app();
  runtime.type("  ");
  await runtime.press("Greet");
  expect(runtime.texts()).toContain(
    "greeting.hello failed with module_failed, reason empty_name: hello needs a name that is not blank",
  );
  expect(runtime.realm.errors).toEqual([]);
});

test("each tick event shows its count, and stopping the ticker keeps the last one", async () => {
  const runtime = app();
  await runtime.settled();
  expect(runtime.texts()).toContain("Ticks: 0");
  await runtime.press("Start ticker");
  expect(runtime.state.running).toBe(true);
  runtime.emit("ticker", "tick", 1);
  runtime.emit("ticker", "tick", 2);
  expect(runtime.texts()).toContain("Ticks: 2");
  // Another module's event of the same name is not the ticker's.
  runtime.emit("greeting", "tick", 9);
  expect(runtime.texts()).toContain("Ticks: 2");
  await runtime.press("Stop ticker");
  expect(runtime.state.running).toBe(false);
  expect(runtime.texts()).toContain("Ticks: 2");
  expect(runtime.texts()).toContain("Start ticker");
  expect(runtime.requests.map((request) => request.function)).toEqual([
    "running",
    "start",
    "stop",
  ]);
});

test("a ticker that already runs when the bundle starts, as after a reload, shows Stop", async () => {
  const runtime = app(REGISTRY, true);
  await runtime.settled();
  expect(runtime.texts()).toContain("Stop ticker");
  runtime.emit("ticker", "tick", 41);
  expect(runtime.texts()).toContain("Ticks: 41");
});

test("after the panic every greeting call shows module_crashed, and the ticker goes on", async () => {
  const runtime = app();
  await runtime.settled();
  await runtime.press("Panic in greeting");
  expect(runtime.texts()).toContain(
    "greeting.crash failed with module_crashed",
  );
  await runtime.press("Greet");
  expect(runtime.texts()).toContain(
    "greeting.hello failed with module_crashed",
  );
  await runtime.press("Start ticker");
  runtime.emit("ticker", "tick", 1);
  expect(runtime.texts()).toContain("Ticks: 1");
  expect(runtime.texts()).toContain("Stop ticker");
  expect(runtime.realm.errors).toEqual([]);
  expect(runtime.realm.uncaught).toEqual([]);
});

test("on the stock runner, which has no modules, each part says so and nothing is called", async () => {
  const runtime = app(Object.freeze([]));
  await runtime.settled();
  const missing = (name: string) =>
    `This runner has no ${name} module: run the example with dekto dev in examples/native, which builds the app's own runner.`;
  expect(runtime.texts()).toContain(missing("ticker"));
  await runtime.press("Greet");
  await runtime.press("Start ticker");
  expect(runtime.texts()).toContain(missing("greeting"));
  expect(runtime.requests).toEqual([]);
  expect(runtime.realm.errors).toEqual([]);
});
