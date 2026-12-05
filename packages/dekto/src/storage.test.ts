import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import type {
  HostApiErrorCode,
  StorageMember,
  StorageRequest,
} from "./host.js";
import { compile, createRealm } from "./realm.test-helper.js";
import type { AsyncStorage, Storage, useAsyncStorage } from "./storage.js";

const code = await compile(`
  import { createElement as h, useState } from "react";
  import {
    AsyncStorage,
    createRoot,
    Storage,
    Text,
    useAsyncStorage,
  } from "./src/index.ts";
  function Greeting() {
    const [name] = useState(() => Storage.getItem("name") ?? "nobody");
    return h(Text, null, "hello " + name);
  }
  globalThis.api = {
    AsyncStorage,
    Storage,
    useAsyncStorage,
    mount() { createRoot(0).render(h(Greeting)); },
  };
`);

interface Api {
  readonly AsyncStorage: typeof AsyncStorage;
  readonly Storage: typeof Storage;
  readonly useAsyncStorage: typeof useAsyncStorage;
  mount(): void;
}

/** The own keys native accepts for each request, in no particular order. */
const REQUEST_KEYS: Readonly<Record<string, readonly string[]>> = {
  get: ["op", "keys"],
  set: ["op", "keys", "values"],
  remove: ["op", "keys"],
  clear: ["op"],
  keys: ["op"],
  persistent: ["op"],
};

function hostError(errorCode: HostApiErrorCode, message: string): Error {
  const error =
    errorCode === "invalid_argument"
      ? new TypeError(message)
      : new Error(message);
  return Object.assign(error, { code: errorCode });
}

function isStringArray(value: unknown): value is readonly string[] {
  return (
    Array.isArray(value) &&
    value.every((element) => typeof element === "string")
  );
}

/** Code point order, which native's map keeps; JS's default sort is UTF-16 order. */
function byCodePoint(left: string, right: string): number {
  const leftPoints = [...left];
  const rightPoints = [...right];
  for (let index = 0; ; index++) {
    const leftPoint = leftPoints[index]?.codePointAt(0);
    const rightPoint = rightPoints[index]?.codePointAt(0);
    if (leftPoint === undefined || rightPoint === undefined)
      return leftPoints.length - rightPoints.length;
    if (leftPoint !== rightPoint) return leftPoint - rightPoint;
  }
}

interface RuntimeOptions {
  /** Whether the host has the `storage` member (a runner built without it lacks it). */
  readonly member?: boolean;
  readonly initial?: Readonly<Record<string, string>>;
}

/**
 * A bundle whose host keeps one store as the runner's member does: synchronous, and
 * refusing a malformed request with a coded error before it changes anything.
 */
function runtime(options: RuntimeOptions = {}) {
  const store = new Map(Object.entries(options.initial ?? {}));
  const requests: StorageRequest[] = [];
  const state: {
    persistent: boolean;
    /** A refusal the next call throws instead of applying. */
    refusal: Error | undefined;
  } = { persistent: true, refusal: undefined };
  // One implementation serves every overload of the member's call signature.
  const storage = ((request: StorageRequest) => {
    requests.push(request);
    const refusal = state.refusal;
    state.refusal = undefined;
    if (refusal !== undefined) throw refusal;
    const expected = REQUEST_KEYS[request.op];
    const own = Reflect.ownKeys(request);
    if (
      expected === undefined ||
      own.length !== expected.length ||
      !own.every((key) => typeof key === "string" && expected.includes(key))
    )
      throw hostError("invalid_argument", "storage: malformed request");
    if ("keys" in request && !isStringArray(request.keys))
      throw hostError("invalid_argument", "storage: keys must be strings");
    switch (request.op) {
      case "get":
        return request.keys.map((key) => store.get(key) ?? null);
      case "set":
        if (
          !isStringArray(request.values) ||
          request.values.length !== request.keys.length
        )
          throw hostError("invalid_argument", "storage: bad values");
        request.keys.forEach((key, index) => {
          store.set(key, request.values[index] ?? "");
        });
        return undefined;
      case "remove":
        for (const key of request.keys) store.delete(key);
        return undefined;
      case "clear":
        store.clear();
        return undefined;
      case "keys":
        return [...store.keys()].sort(byCodePoint);
      case "persistent":
        return state.persistent;
    }
  }) as StorageMember;
  const realm = createRealm(code, {
    services: () => (options.member === false ? {} : { storage }),
  });
  return { api: realm.globals.api as Api, realm, store, requests, state };
}

test("Storage reads and changes the host's store synchronously, one request per call", () => {
  const { api, store, requests } = runtime({ initial: { theme: "dark" } });
  expect(api.Storage.getItem("theme")).toBe("dark");
  expect(api.Storage.getItem("missing")).toBeNull();
  expect(api.Storage.setItem("count", "1")).toBeUndefined();
  expect(api.Storage.getItem("count")).toBe("1");
  expect(api.Storage.removeItem("theme")).toBeUndefined();
  expect(store).toEqual(new Map([["count", "1"]]));
  expect(api.Storage.clear()).toBeUndefined();
  expect(store.size).toBe(0);
  expect(requests).toEqual([
    { op: "get", keys: ["theme"] },
    { op: "get", keys: ["missing"] },
    { op: "set", keys: ["count"], values: ["1"] },
    { op: "get", keys: ["count"] },
    { op: "remove", keys: ["theme"] },
    { op: "clear" },
  ]);
});

test("getAllKeys returns native's code point order untouched", () => {
  // UTF-16 order puts the astral key first; code point order puts it last.
  const astral = "\u{1F600}";
  const { api } = runtime({ initial: { [astral]: "", "！": "", a: "" } });
  const keys = api.Storage.getAllKeys();
  expect(keys).toEqual(["a", "！", astral]);
  expect([...keys].sort()).not.toEqual(keys);
});

test("persistent asks native on every read", () => {
  const { api, state, requests } = runtime();
  expect(api.Storage.persistent).toBe(true);
  state.persistent = false;
  expect(api.Storage.persistent).toBe(false);
  expect(requests).toEqual([{ op: "persistent" }, { op: "persistent" }]);
});

test("every function works without its object as receiver", async () => {
  const { api } = runtime({ initial: { a: "1" } });
  const { getItem, setItem } = api.Storage;
  setItem("b", "2");
  expect(getItem("b")).toBe("2");
  const { multiGet, getAllKeys } = api.AsyncStorage;
  await expect(multiGet(["a", "b"])).resolves.toEqual([
    ["a", "1"],
    ["b", "2"],
  ]);
  await expect(getAllKeys()).resolves.toEqual(["a", "b"]);
});

test("AsyncStorage resolves what the same Storage call returns", async () => {
  const { api, store, requests } = runtime({ initial: { a: "1" } });
  await expect(api.AsyncStorage.getItem("a")).resolves.toBe("1");
  await expect(api.AsyncStorage.getItem("b")).resolves.toBeNull();
  await expect(api.AsyncStorage.setItem("b", "2")).resolves.toBeUndefined();
  await expect(api.AsyncStorage.getAllKeys()).resolves.toEqual(["a", "b"]);
  await expect(api.AsyncStorage.removeItem("a")).resolves.toBeUndefined();
  expect(store).toEqual(new Map([["b", "2"]]));
  await expect(api.AsyncStorage.clear()).resolves.toBeUndefined();
  expect(store.size).toBe(0);
  expect(requests.map((request) => request.op)).toEqual([
    "get",
    "get",
    "set",
    "keys",
    "remove",
    "clear",
  ]);
});

test("multiGet pairs each asked key with its value, in the order asked, duplicates kept", async () => {
  const { api, requests } = runtime({ initial: { a: "1", b: "2" } });
  await expect(
    api.AsyncStorage.multiGet(["b", "missing", "a", "b"]),
  ).resolves.toEqual([
    ["b", "2"],
    ["missing", null],
    ["a", "1"],
    ["b", "2"],
  ]);
  await expect(api.AsyncStorage.multiGet([])).resolves.toEqual([]);
  expect(requests).toEqual([
    { op: "get", keys: ["b", "missing", "a", "b"] },
    { op: "get", keys: [] },
  ]);
});

test("multiSet sends one request of parallel keys and values; multiRemove one of keys", async () => {
  const { api, store, requests } = runtime({ initial: { c: "3" } });
  await expect(
    api.AsyncStorage.multiSet([
      ["a", "1"],
      ["b", "2"],
      ["a", "3"],
    ]),
  ).resolves.toBeUndefined();
  expect(store).toEqual(
    new Map([
      ["c", "3"],
      ["a", "3"],
      ["b", "2"],
    ]),
  );
  await expect(
    api.AsyncStorage.multiRemove(["a", "c", "missing"]),
  ).resolves.toBeUndefined();
  expect(store).toEqual(new Map([["b", "2"]]));
  expect(requests).toEqual([
    { op: "set", keys: ["a", "b", "a"], values: ["1", "2", "3"] },
    { op: "remove", keys: ["a", "c", "missing"] },
  ]);
});

test.each([
  ["not an array", "pairs"],
  ["a pair that is not an array", [["a", "1"], "b2"]],
  ["a null pair", [null]],
])(
  "multiSet rejects invalid_argument for %s and sends nothing",
  async (_case, pairs) => {
    const { api, requests } = runtime();
    const multiSet = api.AsyncStorage.multiSet as (
      pairs: unknown,
    ) => Promise<void>;
    let completion: Promise<void> | undefined;
    expect(() => {
      completion = multiSet(pairs);
    }).not.toThrow();
    await expect(completion).rejects.toThrow(
      expect.objectContaining({ name: "TypeError", code: "invalid_argument" }),
    );
    expect(requests).toEqual([]);
  },
);

test("the facade checks no value itself: native refuses what it must", async () => {
  const { api, requests } = runtime();
  const setItem = api.Storage.setItem as (key: unknown, value: unknown) => void;
  expect(() => setItem("a", 1)).toThrow(
    expect.objectContaining({ code: "invalid_argument" }),
  );
  const multiSet = api.AsyncStorage.multiSet as (
    pairs: unknown,
  ) => Promise<void>;
  await expect(multiSet([["a"]])).rejects.toHaveProperty(
    "code",
    "invalid_argument",
  );
  expect(requests).toEqual([
    { op: "set", keys: ["a"], values: [1] },
    { op: "set", keys: ["a"], values: [undefined] },
  ]);
});

const CODES: readonly HostApiErrorCode[] = [
  "invalid_argument",
  "too_large",
  "storage_full",
  "reentrant",
  "stopped",
];

for (const errorCode of CODES)
  test(`a host refusal of ${errorCode} is thrown by Storage and rejected by AsyncStorage, the host's own error`, async () => {
    const { api, state } = runtime();
    const refusal = hostError(errorCode, `storage: ${errorCode}`);
    state.refusal = refusal;
    expect(() => api.Storage.setItem("a", "1")).toThrow(refusal);
    state.refusal = refusal;
    let completion: Promise<void> | undefined;
    expect(() => {
      completion = api.AsyncStorage.multiSet([["a", "1"]]);
    }).not.toThrow();
    await expect(completion).rejects.toBe(refusal);
    await expect(completion).rejects.toHaveProperty("code", errorCode);
  });

test("without the host member every Storage call throws unavailable", () => {
  const { api } = runtime({ member: false });
  const calls: readonly (() => unknown)[] = [
    () => api.Storage.getItem("a"),
    () => api.Storage.setItem("a", "1"),
    () => api.Storage.removeItem("a"),
    () => api.Storage.getAllKeys(),
    () => api.Storage.clear(),
    () => api.Storage.persistent,
  ];
  for (const call of calls)
    expect(call).toThrow(
      expect.objectContaining({ name: "Error", code: "unavailable" }),
    );
});

test("without the host member every AsyncStorage call rejects unavailable and none throws", async () => {
  const { api } = runtime({ member: false });
  const bound = api.useAsyncStorage("a");
  const calls: readonly (() => Promise<unknown>)[] = [
    () => api.AsyncStorage.getItem("a"),
    () => api.AsyncStorage.setItem("a", "1"),
    () => api.AsyncStorage.removeItem("a"),
    () => api.AsyncStorage.getAllKeys(),
    () => api.AsyncStorage.clear(),
    () => api.AsyncStorage.multiGet(["a"]),
    () => api.AsyncStorage.multiSet([["a", "1"]]),
    () => api.AsyncStorage.multiRemove(["a"]),
    () => bound.getItem(),
    () => bound.setItem("1"),
    () => bound.removeItem(),
  ];
  for (const call of calls) {
    let completion: Promise<unknown> | undefined;
    expect(() => {
      completion = call();
    }).not.toThrow();
    await expect(completion).rejects.toThrow(
      expect.objectContaining({ name: "Error", code: "unavailable" }),
    );
  }
});

test("useAsyncStorage binds the three single-key functions to its key and calls nothing itself", async () => {
  const { api, store, requests } = runtime({ initial: { other: "x" } });
  const draft = api.useAsyncStorage("draft");
  expect(Object.keys(draft).sort()).toEqual([
    "getItem",
    "removeItem",
    "setItem",
  ]);
  expect(requests).toEqual([]);
  await expect(draft.getItem()).resolves.toBeNull();
  await expect(draft.setItem("hello")).resolves.toBeUndefined();
  await expect(draft.getItem()).resolves.toBe("hello");
  await expect(draft.removeItem()).resolves.toBeUndefined();
  expect(store).toEqual(new Map([["other", "x"]]));
  expect(requests).toEqual([
    { op: "get", keys: ["draft"] },
    { op: "set", keys: ["draft"], values: ["hello"] },
    { op: "get", keys: ["draft"] },
    { op: "remove", keys: ["draft"] },
  ]);
});

test("a component reads a stored value during its first render", () => {
  const { api, realm, requests } = runtime({ initial: { name: "Ada" } });
  api.mount();
  realm.drain();
  expect(requests).toEqual([{ op: "get", keys: ["name"] }]);
  expect(JSON.stringify(realm.batches)).toContain('"hello Ada"');
});

test("the Storage facade stays within its gzip budget and is dropped when unused", async () => {
  const fixed =
    "export { View } from './components.ts'; export { render } from './renderer.ts';";
  const baseline = await measure(fixed, { hostPlugins: false });
  const full = await measure(
    `${fixed}\nexport { AsyncStorage, Storage, useAsyncStorage } from './storage.ts';`,
    { hostPlugins: false },
  );
  expect(baseline.code).not.toContain("__dekto.storage");
  expectWithinBudget(
    "storageFacade",
    full.gzip - baseline.gzip,
    `gzip with=${full.gzip} without=${baseline.gzip}`,
  );
  await expectUnused(full, ["storage.ts"], "__dekto.storage");
  await expectUnused(full, ["storage.ts"], '"persistent"');
});
