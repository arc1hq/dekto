import { expect, test } from "vitest";
import { textAfter } from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type { Props } from "../../../packages/dekto/src/protocol.js";
import {
  compile,
  createRealm,
} from "../../../packages/dekto/src/realm.test-helper.js";
import type { UpdateStatus } from "../../../packages/dekto/src/updates.js";

// The example's entries in a realm whose host serves an update status and answers
// applyUpdate, as host.js does under host interface 4.

const first = await compile(`import '../../examples/updates/src/index.tsx';`);
const next = await compile(`import '../../examples/updates/src/next.tsx';`);

const BUTTON = "Apply update now";

function status(
  running: UpdateStatus["running"],
  pending: number | null,
  check: UpdateStatus["check"],
): UpdateStatus {
  return Object.freeze({ running: Object.freeze(running), pending, check });
}

const embedded = (sequence: number) =>
  ({ kind: "embedded", sequence, trial: false }) as const;

/** An entry running with `initial`; each apply is answered with the next of `answers`. */
function app(initial: UpdateStatus, answers: boolean[] = [], code = first) {
  let cache = initial;
  let listener: ((status: UpdateStatus) => void) | undefined;
  let applies = 0;
  const realm = createRealm(code, {
    settle: true,
    caught: "errors",
    services: () => ({
      getUpdates: () => cache,
      listenUpdates(callback) {
        listener = callback;
      },
      applyUpdate: () => answers[applies++] ?? false,
    }),
  });
  /** Every node attached under the root, with its props or raw text, after the batches so far. */
  const nodes = () => {
    const live = new Map<number, { props?: Props; raw?: string }>();
    const parents = new Map<number, number>();
    for (const op of realm.batches.flatMap((batch) => batch.ops)) {
      if (op.op === "create")
        live.set(
          op.id,
          op.kind.raw === undefined
            ? { props: { ...(op.kind.view ?? op.kind.text) } }
            : { raw: op.kind.raw },
        );
      else if (op.op === "text" || op.op === "append_text")
        live.set(op.id, { raw: textAfter(op, live.get(op.id)?.raw) });
      else if (op.op === "destroy") live.delete(op.id);
      else if (op.op === "append" || op.op === "insert")
        parents.set(op.child, op.parent);
      else if (op.op === "remove") parents.delete(op.child);
      else if (op.op === "patch") {
        const props = live.get(op.id)?.props ?? {};
        for (const [key, change] of Object.entries(op.props))
          if (change === "reset") Reflect.deleteProperty(props, key);
          else if (change && typeof change === "object" && "set" in change)
            Object.assign(props, { [key]: change.set });
      }
    }
    const attached = (id: number): boolean => {
      const parent = parents.get(id);
      return parent === 0 || (parent !== undefined && attached(parent));
    };
    return new Map([...live].filter(([id]) => attached(id)));
  };
  const button = () => {
    const found = [...nodes()].find(
      ([, node]) => node.props?.accessibility?.label === BUTTON,
    );
    if (!found) throw new Error("Missing Apply button");
    return { id: found[0], props: found[1].props ?? {} };
  };
  return {
    realm,
    applies: () => applies,
    texts: () => [...nodes().values()].flatMap(({ raw }) => raw ?? []),
    button,
    press() {
      realm.event({ node: button().id, kind: "press", priority: "discrete" });
    },
    /** One native turn: the cache, then the listener, then the queue. */
    publish(change: UpdateStatus) {
      cache = change;
      listener?.(change);
      realm.drain();
    },
  };
}

/** The button declares no press handler, and a press that reaches it asks nothing. */
function expectInert(runtime: ReturnType<typeof app>) {
  const { props } = runtime.button();
  expect(props.press).toBeUndefined();
  expect(props.accessibility?.state?.disabled).toBe(true);
  runtime.press();
  expect(runtime.applies()).toBe(0);
}

test("the embedded package with nothing pending says so and its Apply button is inert", () => {
  const runtime = app(status(embedded(1), null, "nothing_newer"));
  expect(runtime.texts()).toEqual(
    expect.arrayContaining([
      "Updates: the first release",
      "Running: the embedded package 1",
      "Pending: nothing",
      "Update source: nothing newer",
      "Nothing is pending.",
    ]),
  );
  expectInert(runtime);
  expect(runtime.realm.errors).toEqual([]);
});

test("with package 2 pending the button asks native to apply it, once per press", () => {
  const runtime = app(status(embedded(1), 2, "installed"), [true]);
  expect(runtime.texts()).toEqual(
    expect.arrayContaining([
      "Pending: package 2, which the next launch tries",
      "Update source: installed a newer package",
    ]),
  );
  expect(runtime.button().props.press).toBe(true);
  expect(runtime.applies()).toBe(0);
  runtime.press();
  expect(runtime.applies()).toBe(1);
  expect(runtime.texts()).toContain("Asked to apply package 2…");
  expect(runtime.realm.errors).toEqual([]);
});

test.each([
  [
    "a running trial",
    status({ kind: "stored", sequence: 2, trial: true }, null, "none"),
    "A package on trial cannot apply another.",
  ],
  [
    "a check still running",
    status(embedded(1), 2, "checking"),
    "Wait for the check to end.",
  ],
])("%s leaves the button inert and says why", (_, initial, reason) => {
  const runtime = app(initial, [true]);
  expect(runtime.texts()).toContain(reason);
  expectInert(runtime);
});

test("a refused apply shows one line and the app goes on, as does a second press", () => {
  const runtime = app(status(embedded(1), 2, "installed"), [true, false]);
  runtime.press();
  expect(runtime.texts()).toContain("Asked to apply package 2…");
  runtime.press();
  expect(runtime.applies()).toBe(2);
  expect(runtime.texts()).toContain(
    "The update cannot be applied now (unavailable).",
  );
  expect(runtime.texts()).not.toContain("Asked to apply package 2…");
  expect(runtime.realm.errors).toEqual([]);
  expect(runtime.realm.uncaught).toEqual([]);
});

test("the check ending with an install re-renders the status and enables the button", () => {
  const runtime = app(status(embedded(1), null, "checking"), [true]);
  expectInert(runtime);
  runtime.publish(status(embedded(1), 2, "installed"));
  expect(runtime.texts()).toEqual(
    expect.arrayContaining([
      "Pending: package 2, which the next launch tries",
      "Update source: installed a newer package",
    ]),
  );
  expect(runtime.texts()).not.toContain("Wait for the check to end.");
  runtime.press();
  expect(runtime.applies()).toBe(1);
});

test("a trial that commits re-renders as the stored package, still with nothing to apply", () => {
  const trial = { kind: "stored", sequence: 2, trial: true } as const;
  const runtime = app(status(trial, null, "installed"), [true], next);
  expect(runtime.texts()).toContain(
    "Running: stored package 2, on trial: it is kept 10 s after it first draws",
  );
  runtime.publish(status({ ...trial, trial: false }, null, "installed"));
  expect(runtime.texts()).toContain("Running: stored package 2");
  expect(runtime.texts()).toContain("Pending: nothing");
  expectInert(runtime);
});

test("the next release is different code: its own heading, accent and news line", () => {
  expect(next).not.toBe(first);
  const initial = status(embedded(1), 2, "installed");
  const heading = (runtime: ReturnType<typeof app>) =>
    runtime.realm.batches[0]?.ops.find(
      (op) => op.op === "create" && op.kind.text?.style?.font_size === 24,
    );
  const before = app(initial);
  const after = app(initial, [], next);
  expect(after.texts()).toEqual(
    expect.arrayContaining([
      "Updates: the next release",
      "New in this release: a green accent and this line.",
    ]),
  );
  expect(before.texts()).not.toContain(
    "New in this release: a green accent and this line.",
  );
  expect(heading(after)).not.toEqual(heading(before));
  expect(after.button().props.style?.background).not.toEqual(
    before.button().props.style?.background,
  );
});

const TRIAL_CHECK =
  "Update source: not checked, because this launch tries a package or has no source";

const REJECTED =
  "The installed package was tried and rejected; the runner's [update] lines say why.";

test("a trial launch says why the source was not checked, and still does once it is kept", () => {
  const trial = { kind: "stored", sequence: 2, trial: true } as const;
  const runtime = app(status(trial, null, "none"));
  expect(runtime.texts()).toContain(TRIAL_CHECK);
  runtime.publish(status({ ...trial, trial: false }, null, "none"));
  expect(runtime.texts()).toContain("Running: stored package 2");
  expect(runtime.texts()).toContain(TRIAL_CHECK);
  expect(runtime.texts()).not.toContain(
    "Update source: not checked in this launch",
  );
});

test("a launch that is not a trial and checks nothing claims no reason", () => {
  const runtime = app(status(embedded(1), null, "none"));
  expect(runtime.texts()).toContain(
    "Update source: not checked in this launch",
  );
  expect(runtime.texts()).not.toContain(TRIAL_CHECK);
});

test.each([
  ["the current package", { kind: "stored", sequence: 2, trial: false }],
  ["the embedded package", embedded(1)],
] as const)(
  "%s replacing a rejected applied trial says it was rejected",
  (_, running) => {
    const runtime = app(status(running, null, "installed"));
    expect(runtime.texts()).toEqual(
      expect.arrayContaining([
        "Pending: nothing",
        "Update source: installed a newer package",
        REJECTED,
      ]),
    );
    expect(runtime.realm.errors).toEqual([]);
  },
);

test("neither the session that installed a package nor a kept applied trial says it was rejected", () => {
  const installing = app(status(embedded(1), 2, "installed"));
  expect(installing.texts()).toContain(
    "Update source: installed a newer package",
  );
  expect(installing.texts()).not.toContain(REJECTED);
  const trial = { kind: "stored", sequence: 2, trial: true } as const;
  const applied = app(status(trial, null, "installed"), [], next);
  expect(applied.texts()).not.toContain(REJECTED);
  applied.publish(status({ ...trial, trial: false }, null, "installed"));
  expect(applied.texts()).toContain("Running: stored package 2");
  expect(applied.texts()).not.toContain(REJECTED);
});
