import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import type { QuitRequestHandler } from "./quit-request.js";
import { quitHost } from "./quit-request.test-helper.js";
import { compile, createRealm } from "./realm.test-helper.js";

const code = await compile(`
  import { Activity, createElement as h, StrictMode, Suspense, use } from "react";
  import { createRoot, Text, useQuitRequest, View } from "./src/index.ts";
  function Doc({ name, handler, child }) {
    useQuitRequest(handler);
    return h(View, null, h(Text, null, name), child && h(Doc, child));
  }
  const never = new Promise(() => {});
  function Lazy({ suspend }) {
    if (suspend) use(never);
    return null;
  }
  const root = createRoot(0);
  globalThis.api = {
    show(docs, { strict = false, suspend = false, inactive = false } = {}) {
      const children = docs.map((doc) => h(Doc, { ...doc, key: doc.name }));
      const tree = h(
        Suspense,
        { fallback: h(Text, null, "Loading") },
        h(Activity, { key: "docs", mode: inactive ? "hidden" : "visible" }, children),
        h(Lazy, { key: "lazy", suspend }),
      );
      root.render(strict ? h(StrictMode, null, tree) : tree);
    },
  };
`);

/** A component that calls `useQuitRequest(handler)`; `name` is its key and its text. */
interface Doc {
  readonly name: string;
  readonly handler: QuitRequestHandler | null;
  readonly child?: Doc;
}

interface ShowOptions {
  readonly strict?: boolean;
  /** Suspends a sibling of the documents, so that Suspense hides them. */
  readonly suspend?: boolean;
  /** Hides the documents as an `Activity` does. */
  readonly inactive?: boolean;
}

/** The app in a realm whose host has the quit listener, or an older runner's that lacks it. */
function runtime(options: { readonly member?: boolean } = {}) {
  const host = quitHost();
  const realm = createRealm(code, {
    ...(options.member === false ? {} : { services: host.services }),
  });
  const api = realm.globals.api as {
    show(docs: readonly Doc[], options?: ShowOptions): void;
  };
  return {
    ...host,
    realm,
    show(docs: readonly Doc[], showOptions?: ShowOptions) {
      api.show(docs, showOptions);
      realm.drain();
    },
  };
}

/** A decision the test makes later, as a person does in an alert. */
function pending() {
  let settle: (quit: boolean) => void = () => {};
  const decision = new Promise<boolean>((resolve) => {
    settle = resolve;
  });
  return { decision, settle };
}

/** Handlers that record their name in `asked`, then answer. */
function recorder() {
  const asked: string[] = [];
  return {
    asked,
    answers:
      (name: string, answer: boolean | Promise<boolean>): QuitRequestHandler =>
      () => {
        asked.push(name);
        return answer;
      },
  };
}

/** Lets the handlers a question has reached run up to the next one that waits. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 8; turn++) await Promise.resolve();
}

/** The listening flags of `host`'s calls, in order. */
const flags = (host: {
  readonly declarations: readonly { readonly listening: boolean }[];
}) => host.declarations.map(({ listening }) => listening);

test("a mounted null tells native nothing, so the app quits without a question", () => {
  const app = runtime();
  app.show([{ name: "a", handler: null }]);
  app.show([{ name: "a", handler: null }]);
  app.show([]);
  expect(app.declarations).toEqual([]);
});

test("the handler decides: only true quits, and a truthy value that is not true keeps the app open", async () => {
  const app = runtime();
  const decides = async (answer: unknown) => {
    // Untyped code can return anything.
    const handler = (() => answer) as QuitRequestHandler;
    app.show([{ name: "a", handler }]);
    return app.ask();
  };
  expect(await decides(true)).toEqual({ quit: true });
  expect(await decides(Promise.resolve(true))).toEqual({ quit: true });
  for (const answer of [false, undefined, 1, "true", {}, Promise.resolve(1)])
    expect(await decides(answer)).toEqual({ quit: false });
});

test("a truthy value that is not true stops before the next handler", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  app.show([
    { name: "a", handler: (() => 1) as unknown as QuitRequestHandler },
    { name: "b", handler: answers("b", true) },
  ]);
  expect(await app.ask()).toEqual({ quit: false });
  expect(asked).toEqual([]);
});

test("a new handler each render tells native nothing more, and the latest is asked", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  for (const round of ["first", "second", "third"])
    app.show([{ name: "a", handler: answers(round, round === "third") }]);
  expect(flags(app)).toEqual([true]);
  expect(await app.ask()).toEqual({ quit: true });
  expect(asked).toEqual(["third"]);
});

test("null to a function and back sets the listener and takes it away", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  app.show([{ name: "a", handler: null }]);
  app.show([{ name: "a", handler: answers("a", false) }]);
  expect(flags(app)).toEqual([true]);
  expect(await app.ask()).toEqual({ quit: false });
  app.show([{ name: "a", handler: null }]);
  expect(flags(app)).toEqual([true, false]);
  app.show([{ name: "a", handler: answers("again", true) }]);
  expect(flags(app)).toEqual([true, false, true]);
  expect(await app.ask()).toEqual({ quit: true });
  app.show([]);
  expect(flags(app)).toEqual([true, false, true, false]);
  expect(asked).toEqual(["a", "again"]);
});

test("several handlers are asked in mount order, a child before its parent, until one refuses", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  const docs = (third: boolean): Doc[] => [
    {
      name: "parent",
      handler: answers("parent", true),
      child: { name: "child", handler: answers("child", true) },
    },
    { name: "third", handler: answers("third", third) },
    { name: "fourth", handler: answers("fourth", true) },
  ];
  app.show(docs(false));
  expect(await app.ask()).toEqual({ quit: false });
  expect(asked.splice(0)).toEqual(["child", "parent", "third"]);
  app.show(docs(true));
  expect(await app.ask()).toEqual({ quit: true });
  expect(asked).toEqual(["child", "parent", "third", "fourth"]);
});

test("a hook keeps its place in the order while it has nothing to ask", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  app.show([
    { name: "a", handler: null },
    { name: "b", handler: answers("b", true) },
  ]);
  app.show([
    { name: "a", handler: answers("a", true) },
    { name: "b", handler: answers("b", true) },
  ]);
  expect(await app.ask()).toEqual({ quit: true });
  expect(asked).toEqual(["a", "b"]);
});

test("native is told once for all handlers, and hears of none only after the last", () => {
  const app = runtime();
  const doc = (name: string): Doc => ({ name, handler: () => true });
  app.show([doc("a"), doc("b")]);
  app.show([doc("a"), doc("b"), doc("c")]);
  app.show([doc("b"), doc("c")]);
  app.show([{ name: "b", handler: null }, doc("c")]);
  expect(flags(app)).toEqual([true]);
  app.show([]);
  expect(flags(app)).toEqual([true, false]);
});

test("replacing the only handler's component sets the next listener in the same commit", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  app.show([{ name: "a", handler: answers("a", true) }]);
  app.show([{ name: "b", handler: answers("b", true) }]);
  // The engine tells native of a lost listener only when the task ends (host.md, "The
  // flag"), so a call that takes it away may come only where its successor follows at once.
  const [first, ...swap] = app.declarations;
  expect(first).toEqual({ listening: true, batches: 0 });
  expect(swap.at(-1)?.listening).toBe(true);
  expect(new Set(swap.map(({ batches }) => batches))).toEqual(new Set([1]));
  expect(app.realm.batches).toHaveLength(2);
  expect(await app.ask()).toEqual({ quit: true });
  expect(asked).toEqual(["b"]);
});

test("while one handler decides, a later one that went is skipped and one that came is asked", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  const alert = pending();
  const deciding: Doc = { name: "a", handler: answers("a", alert.decision) };
  app.show([deciding, { name: "gone", handler: answers("gone", false) }]);
  const answer = app.ask();
  app.show([deciding, { name: "new", handler: answers("new", false) }]);
  alert.settle(true);
  expect(await answer).toEqual({ quit: false });
  expect(asked).toEqual(["a", "new"]);
});

test("a handler that comes at an earlier place while a later one decides is still asked, and none twice", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  const alert = pending();
  const deciding: Doc = { name: "b", handler: answers("b", alert.decision) };
  app.show([{ name: "a", handler: null }, deciding]);
  const answer = app.ask();
  app.show([{ name: "a", handler: answers("a", true) }, deciding]);
  alert.settle(true);
  expect(await answer).toEqual({ quit: true });
  expect(asked).toEqual(["b", "a"]);
});

test("the handler a waiting hook has at its turn is the one asked", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  const alert = pending();
  const deciding: Doc = { name: "a", handler: answers("a", alert.decision) };
  app.show([deciding, { name: "b", handler: answers("old", false) }]);
  const answer = app.ask();
  app.show([deciding, { name: "b", handler: answers("new", true) }]);
  alert.settle(true);
  expect(await answer).toEqual({ quit: true });
  expect(asked).toEqual(["a", "new"]);
});

test("a handler that never answers holds its question open, and a new question asks again", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  const first = pending();
  app.show([
    { name: "a", handler: answers("a", first.decision) },
    { name: "b", handler: answers("b", true) },
  ]);
  let dropped: unknown;
  const old = app.ask().then((answer) => {
    dropped = answer;
  });
  await settle();
  expect(dropped).toBeUndefined();
  expect(asked).toEqual(["a"]);
  // Native has dropped the first question by now: what its handler says later must not put
  // "b", which the second question asks, in front of the person twice.
  app.show([
    { name: "a", handler: answers("a", true) },
    { name: "b", handler: answers("b", true) },
  ]);
  expect(await app.ask()).toEqual({ quit: true });
  expect(asked).toEqual(["a", "a", "b"]);
  first.settle(true);
  await old;
  expect(dropped).toEqual({ quit: false });
  expect(asked).toEqual(["a", "a", "b"]);
});

test.each([
  [
    "throws",
    (error: Error) => () => {
      throw error;
    },
  ],
  ["rejects", (error: Error) => () => Promise.reject(error)],
] as const)(
  "a handler that %s keeps the app open with its own error, asks no other, and is asked again next time",
  async (_, fails) => {
    const app = runtime();
    const { asked, answers } = recorder();
    const error = new Error("disk full");
    app.show([
      { name: "a", handler: fails(error) },
      { name: "b", handler: answers("b", true) },
    ]);
    // The error reaches native as the answer's rejection, which the engine reports.
    expect(await app.ask()).toEqual({ quit: false, error });
    expect(await app.ask()).toEqual({ quit: false, error });
    expect(asked).toEqual([]);
    expect(flags(app)).toEqual([true]);
  },
);

test("under StrictMode one hook sets one listener and is asked once", async () => {
  const app = runtime();
  const { asked, answers } = recorder();
  const strict = { strict: true };
  app.show([{ name: "a", handler: answers("a", true) }], strict);
  app.show([{ name: "a", handler: answers("b", true) }], strict);
  expect(flags(app)).toEqual([true]);
  expect(await app.ask()).toEqual({ quit: true });
  expect(asked).toEqual(["b"]);
  app.show([], strict);
  expect(flags(app)).toEqual([true, false]);
  expect(app.realm.errors).toEqual([]);
});

test.each([
  ["Suspense", { suspend: true }],
  ["Activity", { inactive: true }],
] satisfies [string, ShowOptions][])(
  "a tree that %s hides is still asked: its work is still unsaved",
  async (_, hidden) => {
    const app = runtime();
    const { asked, answers } = recorder();
    const docs = [{ name: "a", handler: answers("a", false) }];
    app.show(docs);
    app.show(docs, hidden);
    expect(JSON.stringify(app.realm.batches.at(-1))).toContain('"hidden"');
    expect(flags(app)).toEqual([true]);
    expect(await app.ask()).toEqual({ quit: false });
    expect(asked).toEqual(["a"]);
  },
);

test("on a runner before host interface 10 the hook does nothing", () => {
  const app = runtime({ member: false });
  app.show([{ name: "a", handler: () => false }]);
  app.show([]);
  expect(app.realm.batches).toHaveLength(2);
  expect(app.realm.errors).toEqual([]);
  expect(app.realm.caught).toEqual([]);
});

test.each([undefined, false, true, {}])(
  "a handler of %s, which untyped code can pass, throws at render",
  (handler) => {
    const app = runtime();
    app.show([
      { name: "a", handler: handler as unknown as QuitRequestHandler },
    ]);
    expect(
      app.realm.uncaught.map(({ name, message }) => [name, message]),
    ).toEqual([
      ["TypeError", "useQuitRequest: handler must be a function or null"],
    ]);
    expect(app.declarations).toEqual([]);
  },
);

test("useQuitRequest stays within its gzip budget and is dropped when unused", async () => {
  const fixed =
    "export { View } from './components.ts'; export { render } from './renderer.ts';";
  const baseline = await measure(fixed, { hostPlugins: false });
  const full = await measure(
    `${fixed}\nexport { useQuitRequest } from './quit-request.ts';`,
    { hostPlugins: false },
  );
  expectWithinBudget(
    "quitRequest",
    full.gzip - baseline.gzip,
    `gzip with=${full.gzip} without=${baseline.gzip}`,
  );
  await expectUnused(full, ["quit-request.ts"], "quitRequests");
});
