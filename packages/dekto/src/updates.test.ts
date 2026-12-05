import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import { compile, createRealm } from "./realm.test-helper.js";
import type { UpdateStatus } from "./updates.js";

const code = await compile(`
  import { createElement as h } from "react";
  import { createRoot, Text, Updates, useUpdateStatus } from "./src/index.ts";
  const renders = [];
  function Status() {
    const status = useUpdateStatus();
    renders.push(status);
    return h(Text, null, status.check);
  }
  globalThis.api = {
    Updates,
    renders,
    mount() { createRoot(0).render(h(Status)); },
  };
`);

interface Api {
  readonly Updates: {
    getStatus(): UpdateStatus;
    addChangeListener(listener: unknown): { remove(): void };
    applyPending(): void;
  };
  readonly renders: UpdateStatus[];
  mount(): void;
}

function status(change: Partial<UpdateStatus> = {}): UpdateStatus {
  return Object.freeze({
    running: Object.freeze({ kind: "stored", sequence: 4, trial: false }),
    pending: null,
    check: "checking",
    ...change,
  } as const);
}

/** A bundle whose host serves the update status as host.js does, and answers each apply with the next of `answers`. */
function runtime(initial: UpdateStatus = status(), answers: boolean[] = []) {
  let cache = initial;
  let listener: ((status: UpdateStatus) => void) | undefined;
  let registrations = 0;
  let applies = 0;
  const realm = createRealm(code, {
    settle: true,
    services: () => ({
      getUpdates: () => cache,
      listenUpdates(callback) {
        registrations++;
        listener = callback;
      },
      applyUpdate: () => answers[applies++] ?? false,
    }),
  });
  return {
    api: realm.globals.api as Api,
    realm,
    registrations: () => registrations,
    applies: () => applies,
    /** One native turn: cache first, then the callback, then the queue. */
    publish(next: UpdateStatus) {
      cache = next;
      listener?.(next);
      realm.drain();
    },
  };
}

const installed = status({ pending: 5, check: "installed" });

test("getStatus reads the host cache, which native fills before the bundle runs", () => {
  const initial = status({
    running: Object.freeze({ kind: "stored", sequence: 7, trial: true }),
    check: "none",
  });
  const { api, registrations } = runtime(initial);
  expect(api.Updates.getStatus()).toBe(initial);
  // Reading subscribes nothing.
  expect(registrations()).toBe(0);
});

test("a listener hears each later status once, and nothing after remove", () => {
  const { api, publish, registrations } = runtime();
  const heard: UpdateStatus[] = [];
  const subscription = api.Updates.addChangeListener((next: UpdateStatus) =>
    heard.push(next),
  );
  expect(heard).toEqual([]);
  expect(registrations()).toBe(1);
  publish(installed);
  expect(heard).toEqual([installed]);
  expect(api.Updates.getStatus()).toBe(installed);
  subscription.remove();
  subscription.remove();
  publish(status({ check: "failed" }));
  expect(heard).toEqual([installed]);
  // The facade owns the host's one callback: a second subscriber does not register again.
  api.Updates.addChangeListener(() => {});
  expect(registrations()).toBe(1);
});

test("each subscription is separate, even for the same function", () => {
  const { api, publish } = runtime();
  const heard: string[] = [];
  const listener = (next: UpdateStatus) => heard.push(next.check);
  const first = api.Updates.addChangeListener(listener);
  api.Updates.addChangeListener(listener);
  publish(installed);
  first.remove();
  publish(status({ check: "nothing_newer" }));
  expect(heard).toEqual(["installed", "installed", "nothing_newer"]);
});

test.each([[undefined], [null], [{}], ["listener"]])(
  "a listener that is not a function (%j) throws invalid_argument",
  (value) => {
    const { api, registrations } = runtime();
    expect(() => api.Updates.addChangeListener(value)).toThrow(
      expect.objectContaining({ name: "TypeError", code: "invalid_argument" }),
    );
    expect(registrations()).toBe(0);
  },
);

test("a throwing listener is reported and the others still hear the change", () => {
  const { api, publish, realm } = runtime();
  const failure = new Error("listener failed");
  const heard: string[] = [];
  api.Updates.addChangeListener(() => {
    throw failure;
  });
  api.Updates.addChangeListener((next: UpdateStatus) => heard.push(next.check));
  publish(installed);
  expect(heard).toEqual(["installed"]);
  expect(realm.caught).toEqual([failure]);
  expect(realm.errors).toEqual([["Dekto Updates listener failed", failure]]);
});

test("useUpdateStatus renders the cache at once and again on each change", () => {
  const { api, publish, realm } = runtime();
  api.mount();
  realm.drain();
  expect(api.renders).toEqual([status()]);
  const batches = realm.batches.length;
  publish(installed);
  expect(api.renders.at(-1)).toBe(installed);
  expect(realm.batches.length).toBe(batches + 1);
  expect(JSON.stringify(realm.batches.at(-1))).toContain('"installed"');
});

test("the Updates facade stays within its gzip budget and is dropped when unused", async () => {
  const fixed =
    "export { View } from './components.ts'; export { render } from './renderer.ts';";
  const baseline = await measure(fixed, { hostPlugins: false });
  const full = await measure(
    `${fixed}\nexport { Updates, useUpdateStatus } from './updates.ts';`,
    { hostPlugins: false },
  );
  expect(baseline.code).not.toContain("listenUpdates");
  expectWithinBudget(
    "updatesFacade",
    full.gzip - baseline.gzip,
    `gzip with=${full.gzip} without=${baseline.gzip}`,
  );
  await expectUnused(full, ["updates.ts"], "listenUpdates");
  await expectUnused(full, ["updates.ts"], "getUpdates");
  await expectUnused(full, ["updates.ts"], "applyUpdate");
});

test("applyPending only asks native, and returns once native takes the request", () => {
  const { api, applies } = runtime(installed, [true]);
  expect(api.Updates.applyPending()).toBeUndefined();
  expect(applies()).toBe(1);
  // Nothing changes until native posts the applied session's status.
  expect(api.Updates.getStatus()).toBe(installed);
});

test("applyPending throws unavailable when native refuses, and asks again each call", () => {
  const { api, applies } = runtime(installed, [true, false]);
  api.Updates.applyPending();
  for (const call of [1, 2]) {
    expect(() => api.Updates.applyPending()).toThrow(
      expect.objectContaining({ name: "Error", code: "unavailable" }),
    );
    expect(applies()).toBe(call + 1);
  }
});
