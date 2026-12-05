import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import type { HostApiErrorCode, ServiceHost } from "./host.js";
import type {
  NativeModule,
  NativeModuleInfo,
  NativeModules,
  NativeValue,
} from "./native-modules.js";
import { compile, createRealm } from "./realm.test-helper.js";

const code = await compile(`
  import { NativeModules } from "./src/index.ts";
  globalThis.api = { NativeModules };
`);

interface Api {
  readonly NativeModules: typeof NativeModules;
}

type Request = Parameters<ServiceHost["module"]>[0];

type Message = { module: string; event: string; value: NativeValue };

const registry: readonly NativeModuleInfo[] = Object.freeze([
  Object.freeze({
    name: "files",
    version: 2,
    functions: Object.freeze(["readText", "watch"]),
  }),
  Object.freeze({ name: "clock", version: 1, functions: Object.freeze([]) }),
]);

interface RuntimeOptions {
  /** The host's `modules`; absent on a runner before host interface 5. */
  readonly modules?: readonly NativeModuleInfo[];
  /** Whether the host has `listenModules` (a runner from before module events lacks it). */
  readonly events?: boolean;
  /** What the host's `module` does with each request; resolves `null` when absent. */
  readonly answer?: (request: Request) => Promise<NativeValue>;
}

/** A bundle whose host serves native modules as host.js does. */
function runtime(options: RuntimeOptions = {}) {
  const requests: Request[] = [];
  let listener: ((message: Message) => void) | undefined;
  let registrations = 0;
  const answer = options.answer ?? (() => Promise.resolve(null));
  const realm = createRealm(code, {
    services: () => ({
      ...(options.modules === undefined ? {} : { modules: options.modules }),
      module(request: Request) {
        requests.push(request);
        return answer(request);
      },
      ...(options.events === false
        ? {}
        : {
            listenModules(callback: (message: Message) => void) {
              registrations++;
              listener = callback;
            },
          }),
    }),
  });
  return {
    api: realm.globals.api as Api,
    realm,
    requests,
    registrations: () => registrations,
    /** One native turn that delivers an event, then drains. */
    emit(module: string, event: string, value: NativeValue) {
      listener?.({ module, event, value });
      realm.drain();
    },
  };
}

function files(api: Api): NativeModule {
  const module = api.NativeModules.get("files");
  if (module === null) throw new Error("files is not registered");
  return module;
}

function hostError(code: HostApiErrorCode, reason?: string): Error {
  return Object.assign(new Error(`native module: ${code}`), {
    code,
    ...(reason === undefined ? {} : { reason }),
  });
}

test("list is the registry as the host gives it, and get finds each module in it", () => {
  const { api } = runtime({ modules: registry });
  expect(api.NativeModules.list()).toBe(registry);
  const module = files(api);
  expect(module).toMatchObject({
    name: "files",
    version: 2,
    functions: ["readText", "watch"],
  });
  expect(module.functions).toBe(registry[0]?.functions);
  expect(api.NativeModules.get("clock")).toMatchObject({
    name: "clock",
    version: 1,
  });
});

test("get returns the same object for a name each time", () => {
  const { api } = runtime({ modules: registry });
  expect(api.NativeModules.get("files")).toBe(api.NativeModules.get("files"));
  expect(api.NativeModules.get("files")).not.toBe(
    api.NativeModules.get("clock"),
  );
});

test.each([["missing"], ["Files"], [""], ["__proto__"], ["constructor"]])(
  "get(%j) is null for a name the runner did not register",
  (name) => {
    const { api } = runtime({ modules: registry });
    expect(api.NativeModules.get(name)).toBeNull();
  },
);

test("the stock runner's empty registry has no module", () => {
  const empty = Object.freeze([]);
  const { api } = runtime({ modules: empty });
  expect(api.NativeModules.list()).toBe(empty);
  expect(api.NativeModules.get("files")).toBeNull();
});

test("a runner without a registry has no module and an empty list", () => {
  const { api, requests } = runtime();
  expect(api.NativeModules.list()).toEqual([]);
  expect(api.NativeModules.get("files")).toBeNull();
  expect(requests).toEqual([]);
});

test("call passes its arguments to the host as one array, unchecked, and resolves its result", async () => {
  const result = { text: "hello", bytes: new Uint8Array([1, 2]) };
  const { api, requests } = runtime({
    modules: registry,
    answer: () => Promise.resolve(result),
  });
  const object = { nested: [1, "two", null] };
  await expect(
    files(api).call("readText", "/tmp/a.txt", object, true),
  ).resolves.toBe(result);
  // The host validates names and values, so JS forwards even what it would refuse.
  await files(api).call("absent", -0);
  await files(api).call("watch");
  expect(requests).toHaveLength(3);
  const [first, second, third] = requests;
  expect(Object.keys(first ?? {})).toEqual(["module", "function", "arguments"]);
  expect(first).toEqual({
    module: "files",
    function: "readText",
    arguments: ["/tmp/a.txt", object, true],
  });
  expect(Array.isArray(first?.arguments)).toBe(true);
  expect(first?.arguments[1]).toBe(object);
  expect(second).toEqual({
    module: "files",
    function: "absent",
    arguments: [-0],
  });
  expect(Object.is(second?.arguments[0], -0)).toBe(true);
  expect(third?.arguments).toEqual([]);
});

const CODES: readonly HostApiErrorCode[] = [
  "no_module",
  "module_failed",
  "module_crashed",
  "invalid_argument",
  "too_large",
  "busy",
  "not_ready",
  "reentrant",
  "stopped",
  "token_exhausted",
];

for (const errorCode of CODES)
  for (const synchronous of [true, false])
    test(`${synchronous ? "a synchronous host throw" : "a host rejection"} of ${errorCode} rejects the call with the host's error`, async () => {
      const error = hostError(
        errorCode,
        errorCode === "module_failed" ? "io" : undefined,
      );
      const { api } = runtime({
        modules: registry,
        answer: () => {
          if (synchronous) throw error;
          return Promise.reject(error);
        },
      });
      let completion: Promise<NativeValue> | undefined;
      expect(() => {
        completion = files(api).call("readText", "/tmp/a.txt");
      }).not.toThrow();
      await expect(completion).rejects.toBe(error);
      await expect(completion).rejects.toHaveProperty("code", errorCode);
      if (errorCode === "module_failed")
        await expect(completion).rejects.toHaveProperty("reason", "io");
    });

test("a listener hears its module's event with its value, and nothing after remove", () => {
  const { api, emit } = runtime({ modules: registry });
  const heard: NativeValue[] = [];
  const remove = files(api).addListener("changed", (value) =>
    heard.push(value),
  );
  emit("files", "changed", "/tmp/a.txt");
  emit("files", "renamed", "/tmp/b.txt");
  expect(heard).toEqual(["/tmp/a.txt"]);
  expect(remove()).toBeUndefined();
  emit("files", "changed", "/tmp/c.txt");
  expect(heard).toEqual(["/tmp/a.txt"]);
});

test("two modules' events of the same name reach only their own listeners", () => {
  const { api, emit } = runtime({ modules: registry });
  const heard: string[] = [];
  files(api).addListener("tick", (value) => heard.push(`files ${value}`));
  api.NativeModules.get("clock")?.addListener("tick", (value) =>
    heard.push(`clock ${value}`),
  );
  emit("clock", "tick", 1);
  emit("files", "tick", 2);
  emit("other", "tick", 3);
  expect(heard).toEqual(["clock 1", "files 2"]);
});

test("every subscriber hears an event in subscription order, the same function once per subscription", () => {
  const { api, emit } = runtime({ modules: registry });
  const heard: string[] = [];
  const twice = () => heard.push("twice");
  files(api).addListener("changed", () => heard.push("first"));
  files(api).addListener("changed", twice);
  files(api).addListener("changed", () => heard.push("last"));
  files(api).addListener("changed", twice);
  emit("files", "changed", null);
  expect(heard).toEqual(["first", "twice", "last", "twice"]);
});

test("a remover is idempotent and removes only its own subscription", () => {
  const { api, emit } = runtime({ modules: registry });
  const heard: string[] = [];
  const listener = (value: NativeValue) => heard.push(String(value));
  const first = files(api).addListener("changed", listener);
  files(api).addListener("changed", listener);
  first();
  first();
  emit("files", "changed", "a");
  expect(heard).toEqual(["a"]);
});

test("a listener added during delivery waits for the next event; one removed before its turn is skipped", () => {
  const { api, emit } = runtime({ modules: registry });
  const heard: string[] = [];
  let removeLater = () => {};
  files(api).addListener("changed", (value) => {
    heard.push(`first ${value}`);
    removeLater();
    files(api).addListener("changed", (next) => heard.push(`added ${next}`));
  });
  removeLater = files(api).addListener("changed", (value) =>
    heard.push(`removed ${value}`),
  );
  emit("files", "changed", 1);
  expect(heard).toEqual(["first 1"]);
  removeLater = () => {};
  emit("files", "changed", 2);
  expect(heard).toEqual(["first 1", "first 2", "added 2"]);
});

test("the facade installs the host's one module listener on the first addListener, once", () => {
  const { api, registrations } = runtime({ modules: registry });
  files(api);
  api.NativeModules.list();
  expect(registrations()).toBe(0);
  const remove = files(api).addListener("changed", () => {});
  expect(registrations()).toBe(1);
  remove();
  files(api).addListener("changed", () => {});
  api.NativeModules.get("clock")?.addListener("tick", () => {});
  expect(registrations()).toBe(1);
});

test("a throwing listener is reported and the others still hear the event", () => {
  const { api, emit, realm } = runtime({ modules: registry });
  const failure = new Error("listener failed");
  const heard: NativeValue[] = [];
  files(api).addListener("changed", () => {
    throw failure;
  });
  files(api).addListener("changed", (value) => heard.push(value));
  emit("files", "changed", "a");
  expect(heard).toEqual(["a"]);
  expect(realm.caught).toEqual([failure]);
  expect(realm.errors).toEqual([
    ["Dekto native module listener failed", failure],
  ]);
});

test("on a runner without module events, addListener subscribes nothing and its remover does nothing", () => {
  const { api } = runtime({ modules: registry, events: false });
  let remove: (() => void) | undefined;
  expect(() => {
    remove = files(api).addListener("changed", () => {});
  }).not.toThrow();
  expect(remove).toBeTypeOf("function");
  expect(() => remove?.()).not.toThrow();
});

test("an event the module emits before its call returns reaches the listener before the call settles", async () => {
  let settle: (value: NativeValue) => void = () => {};
  const { api, emit } = runtime({
    modules: registry,
    answer: () =>
      new Promise((resolve) => {
        settle = resolve;
      }),
  });
  const order: string[] = [];
  files(api).addListener("progress", (value) => order.push(`event ${value}`));
  const completion = files(api)
    .call("readText", "/tmp/a.txt")
    .then((value) => order.push(`settled ${value}`));
  // The host delivers the event in one native turn and the completion in a later one.
  emit("files", "progress", 50);
  settle("done");
  await completion;
  expect(order).toEqual(["event 50", "settled done"]);
});

test("the NativeModules facade stays within its gzip budget and is dropped when unused", async () => {
  const fixed =
    "export { View } from './components.ts'; export { render } from './renderer.ts';";
  const baseline = await measure(fixed, { hostPlugins: false });
  const full = await measure(
    `${fixed}\nexport { NativeModules } from './native-modules.ts';`,
    { hostPlugins: false },
  );
  expect(baseline.code).not.toContain("listenModules");
  expectWithinBudget(
    "nativeModulesFacade",
    full.gzip - baseline.gzip,
    `gzip with=${full.gzip} without=${baseline.gzip}`,
  );
  await expectUnused(full, ["native-modules.ts"], "listenModules");
});
