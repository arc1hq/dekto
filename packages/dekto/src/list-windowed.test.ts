import { expect, test } from "vitest";
import { textWrites } from "./batch-ops.test-helper.js";
import type { Batch } from "./protocol.js";
import {
  rendererRealm as realm,
  rendererScenario as scenario,
  rendererScript as script,
} from "./renderer.test-helper.js";

// Windowed List through the renderer test app (renderer.test-helper.ts): the mounted
// window, range requests from native, edits inside and outside the window, and the
// bounded reservoir a large change mounts.

function rowsOps(runtime: ReturnType<typeof realm>, batch: number) {
  return runtime.batches[batch]?.ops.filter((op) => op.op === "list_rows");
}

scenario("list-windowed-mount", (runtime) => {
  const data = Array.from({ length: 20 }, (_, index) => String(index));
  runtime.api.windowList(data);
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(rowsOps(runtime, 0)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 1,
      count: 20,
      mounted: [{ start: 0, count: 10 }],
      splices: [{ at: 0, remove: 0, insert: 20 }],
    },
  ]);
  runtime.api.windowList(data);
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

scenario("list-windowed-prepend", (runtime) => {
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  runtime.api.rowPress();
  runtime.drain();
  const before = runtime.batches.length;
  runtime.api.windowList(["z", "a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before + 1);
  const operations = runtime.batches.at(-1)?.ops ?? [];
  expect(
    operations.some((op) => op.op === "create" || op.op === "destroy"),
  ).toBe(false);
  expect(textWrites(runtime.batches.at(-1)).map((op) => op.text)).toContain(
    ":1:1",
  );
  expect(rowsOps(runtime, before)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 4,
      mounted: [{ start: 1, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 1 }],
    },
  ]);
  runtime.api.windowList(["z", "a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before + 1);
});

scenario("list-windowed-remove-all", (runtime) => {
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  runtime.api.windowList([]);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 0,
      mounted: [],
      splices: [{ at: 0, remove: 3, insert: 0 }],
    },
  ]);
});

scenario("list-windowed-range", (runtime) => {
  runtime.api.windowList(["a", "b", "c", "d"], { initialNumToRender: 1 });
  runtime.drain();
  runtime.api.listRange({ revision: 0, start: 2, end: 4, focus: null });
  runtime.drain();
  runtime.api.listRange({ revision: 1, start: 0, end: 1, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.listRange({ revision: 1, start: 2, end: 4, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 1,
      count: 4,
      mounted: [
        { start: 0, count: 1 },
        { start: 2, count: 2 },
      ],
    },
  ]);
  runtime.api.listRange({ revision: 1, start: 2, end: 4, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
});

scenario("list-windowed-toggle", (runtime) => {
  const data = ["a", "b", "c"];
  runtime.api.windowList(data, { windowed: false, initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 0)).toEqual([]);
  runtime.api.windowList(data, { initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 1)?.[0]).toMatchObject({
    revision: 1,
    count: 3,
    splices: [{ at: 0, remove: 0, insert: 3 }],
  });
  runtime.api.windowList(data, { windowed: false, initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 2)).toEqual([]);
  runtime.api.windowList(data, { initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 3)?.[0]).toMatchObject({ revision: 1, count: 3 });
  expect(runtime.batches).toHaveLength(4);
});

test("windowed data edits without a key-order change send text only", () => {
  const runtime = realm(script);
  runtime.api.windowList([{ id: "a", label: "before" }]);
  runtime.drain();
  runtime.api.windowList([{ id: "a", label: "after" }]);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "text", id: 65540, text: "after" },
  ]);
});

test("non-windowed output ignores initialNumToRender", () => {
  const ordinary = realm(script);
  const configured = realm(script);
  ordinary.api.windowList(["a", "b"], { windowed: false });
  configured.api.windowList(["a", "b"], {
    windowed: false,
    initialNumToRender: 0,
  });
  ordinary.drain();
  configured.drain();
  expect(configured.batches).toEqual(ordinary.batches);
});

test("windowed zero initial reservoir and empty data emit canonical declarations", () => {
  for (const data of [[], ["a"]]) {
    const runtime = realm(script);
    runtime.api.windowList(data, { initialNumToRender: 0 });
    runtime.drain();
    expect(rowsOps(runtime, 0)?.[0]).toMatchObject({
      count: data.length,
      revision: data.length === 0 ? 0 : 1,
      mounted: [],
    });
  }
});

test("data that arrives after an empty windowed mount mounts the initial reservoir", () => {
  const runtime = realm(script);
  runtime.api.windowList([], { initialNumToRender: 2 });
  runtime.drain();
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 2 });
  runtime.drain();
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 1,
      count: 3,
      mounted: [{ start: 0, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 3 }],
    },
  ]);
});

test("a List that stays at its end mounts the rows there, and those that come", () => {
  const runtime = realm(script);
  const options = { initialNumToRender: 3, stickToEnd: true };
  const data = Array.from({ length: 400 }, (_, index) => String(index));
  const mounted = () => {
    const declared = rowsOps(runtime, runtime.batches.length - 1)?.[0];
    return declared?.op === "list_rows" ? declared.mounted : undefined;
  };
  const show = (rows: string[]) => {
    runtime.api.windowList(rows, options);
    runtime.drain();
    return mounted();
  };
  // The usual load-then-show: nothing, then everything at once.
  expect(show([])).toEqual([]);
  expect(show([...data])).toEqual([{ start: 397, count: 3 }]);
  data.push("one more");
  expect(show([...data])).toEqual([{ start: 397, count: 4 }]);
  data.unshift("older");
  expect(show([...data])).toEqual([{ start: 398, count: 4 }]);
  // Native takes it away from the end, and then rows that come are not mounted.
  runtime.api.listRange({ revision: 3, start: 100, end: 120, focus: null });
  runtime.drain();
  expect(mounted()).toEqual([{ start: 100, count: 20 }]);
  data.push("and one more");
  expect(show([...data])).toEqual([{ start: 100, count: 20 }]);
  expect(runtime.errors).toEqual([]);
});

test("stickToEnd mounts an initial row that the app names instead of the end", () => {
  const runtime = realm(script);
  runtime.api.windowList(
    Array.from({ length: 50 }, (_, index) => String(index)),
    { initialNumToRender: 3, stickToEnd: true, initialScrollIndex: 20 },
  );
  runtime.drain();
  expect(rowsOps(runtime, 0)?.[0]).toMatchObject({
    mounted: [{ start: 20, count: 3 }],
  });
});

test("a discarded windowed render diffs against the last committed data", () => {
  const runtime = realm(script);
  runtime.api.windowList(["a", "b"], { initialNumToRender: 2 });
  runtime.drain();
  runtime.api.windowList([{ id: "a", label: "blocked" }, "b", "extra"], {
    initialNumToRender: 2,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.windowList(["z", "a", "b"], { initialNumToRender: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 3,
      mounted: [{ start: 1, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 1 }],
    },
  ]);
});

test("successive edits and a later request use the latest mapped window", () => {
  const runtime = realm(script);
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  runtime.api.windowList(["x", "a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  runtime.api.windowList(["y", "x", "a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  expect(rowsOps(runtime, 2)?.[0]).toMatchObject({
    revision: 3,
    mounted: [{ start: 2, count: 1 }],
  });
  runtime.api.listRange({ revision: 2, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  runtime.api.listRange({ revision: 3, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(rowsOps(runtime, 3)?.[0]).toEqual({
    op: "list_rows",
    id: 65536,
    revision: 3,
    count: 5,
    mounted: [{ start: 3, count: 2 }],
  });
  runtime.api.windowList(["y", "x", "a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(4);
});

test("the latest queued range can cancel a pending change before commit", () => {
  const runtime = realm(script);
  runtime.api.windowList(["a", "b", "c"], { initialNumToRender: 1 });
  runtime.drain();
  runtime.api.listRange({ revision: 1, start: 1, end: 3, focus: null });
  runtime.api.listRange({ revision: 1, start: 0, end: 1, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
});

/** The id of the session's windowed list View, from its create op. */
function windowedListId(runtime: ReturnType<typeof realm>): number {
  for (const batch of runtime.batches)
    for (const op of batch.ops)
      if (
        op.op === "create" &&
        "view" in op.kind &&
        op.kind.view.list?.windowed
      )
        return op.id;
  throw new Error("No windowed list was created");
}

function listRange(
  runtime: ReturnType<typeof realm>,
  node: number,
  request: {
    revision: number;
    start: number;
    end: number;
    focus: number | null;
    drag?: number | null;
  },
) {
  runtime.event({
    node,
    kind: "list_range",
    priority: "continuous",
    drag: null,
    ...request,
  });
}

const sixRows = ["a", "b", "c", "d", "e", "f"];

/** Row labels a batch creates, in op order. */
function createdRows(batch: Batch | undefined) {
  return (batch?.ops ?? []).flatMap((op) =>
    op.op === "create" && "raw" in op.kind && /^[a-z]$/.test(op.kind.raw)
      ? [op.kind.raw]
      : [],
  );
}

scenario("list-windowed-dispatch", (runtime) => {
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  const list = windowedListId(runtime);
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  const moved = runtime.batches[1]?.ops ?? [];
  expect(moved.filter((op) => op.op === "destroy")).toHaveLength(2);
  expect(createdRows(runtime.batches[1])).toEqual(["d", "e"]);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 1,
      count: 6,
      mounted: [{ start: 3, count: 2 }],
    },
  ]);
  // A focus pin outside the requested range mounts one extra row as its own run.
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops.some((op) => op.op === "destroy")).toBe(false);
  expect(createdRows(runtime.batches[2])).toEqual(["a"]);
  expect(rowsOps(runtime, 2)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 1,
      count: 6,
      mounted: [
        { start: 0, count: 1 },
        { start: 3, count: 2 },
      ],
    },
  ]);
  listRange(runtime, list, { revision: 0, start: 0, end: 2, focus: null });
  runtime.drain();
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("a range request neither flushes synchronously nor waits behind default work", () => {
  const runtime = realm(script, { roots: [0, 1] });
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  // React 19 renders sync, continuous and default lanes of one root together, so
  // priorities are told apart across roots: another root's default render is
  // scheduled first. A discrete dispatch would commit during the event, a default
  // one after that render; continuous work is scheduled ahead of it.
  runtime.api.second();
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  expect(runtime.batches).toHaveLength(1);
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 1,
      count: 6,
      mounted: [{ start: 3, count: 2 }],
    },
  ]);
  expect(runtime.batches[2]?.ops.at(-1)).toMatchObject({
    op: "append",
    parent: 1,
  });
});

test.each([
  ["the List's own hidden prop", { hidden: true }, {}],
  ["a hidden ancestor View", {}, { hidden: true }],
] as const)(
  "a range request on a List hidden by %s is applied",
  (_, options, wrap) => {
    const runtime = realm(script);
    runtime.api.sessionList(
      sixRows,
      { initialNumToRender: 2, ...options },
      wrap,
    );
    runtime.drain();
    const list = windowedListId(runtime);
    listRange(runtime, list, { revision: 1, start: 4, end: 6, focus: null });
    runtime.drain();
    expect(runtime.batches).toHaveLength(2);
    expect(createdRows(runtime.batches[1])).toEqual(["e", "f"]);
    expect(rowsOps(runtime, 1)?.[0]).toMatchObject({
      revision: 1,
      mounted: [{ start: 4, count: 2 }],
    });
  },
);

scenario("list-windowed-activity", (runtime) => {
  // Mounted visible, so its effects connect before the Activity hides it.
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  runtime.api.sessionList(
    sixRows,
    { initialNumToRender: 2 },
    { mode: "hidden" },
  );
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(createdRows(runtime.batches[2])).toEqual(["d", "e"]);
  // Each edit committed while hidden diffs against the previous hidden commit.
  runtime.api.sessionList(
    ["z", ...sixRows],
    { initialNumToRender: 2 },
    { mode: "hidden" },
  );
  runtime.drain();
  runtime.api.sessionList(
    ["y", "z", ...sixRows],
    { initialNumToRender: 2 },
    { mode: "hidden" },
  );
  runtime.drain();
  expect([rowsOps(runtime, 3), rowsOps(runtime, 4)]).toEqual([
    [
      {
        op: "list_rows",
        id: list,
        revision: 2,
        count: 7,
        mounted: [{ start: 4, count: 2 }],
        splices: [{ at: 0, remove: 0, insert: 1 }],
      },
    ],
    [
      {
        op: "list_rows",
        id: list,
        revision: 3,
        count: 8,
        mounted: [{ start: 5, count: 2 }],
        splices: [{ at: 0, remove: 0, insert: 1 }],
      },
    ],
  ]);
  // Showing reconnects effects without re-declaring rows; a stale request after the
  // edits is still rejected and a current one applies once.
  runtime.api.sessionList(["y", "z", ...sixRows], { initialNumToRender: 2 });
  runtime.drain();
  expect(rowsOps(runtime, 5)).toEqual([]);
  listRange(runtime, list, { revision: 1, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(6);
  listRange(runtime, list, { revision: 3, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(7);
  expect(createdRows(runtime.batches[6])).toEqual(["y", "z"]);
  expect(rowsOps(runtime, 6)?.[0]).toMatchObject({
    revision: 3,
    mounted: [{ start: 0, count: 2 }],
  });
  listRange(runtime, list, { revision: 3, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(7);
  expect(runtime.errors).toEqual([]);
});

test("a List first mounted inside a hidden Activity accepts range requests and edits", () => {
  const runtime = realm(script);
  const hidden = { mode: "hidden" } as const;
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 }, hidden);
  runtime.drain();
  const list = windowedListId(runtime);
  const before = runtime.batches.length;
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before + 1);
  expect(createdRows(runtime.batches[before])).toEqual(["d", "e"]);
  runtime.api.sessionList(["z", ...sixRows], { initialNumToRender: 2 }, hidden);
  runtime.drain();
  expect(rowsOps(runtime, before + 1)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 2,
      count: 7,
      mounted: [{ start: 4, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 1 }],
    },
  ]);
});

test("range requests for a destroyed List or a View without a handler are dropped", () => {
  const runtime = realm(script);
  runtime.api.sessionList(sixRows, { initialNumToRender: 2, windowed: false });
  runtime.drain();
  // The ordinary list View is the only `list` View; it installs no handler.
  const ordinary = runtime.batches[0]?.ops.find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view.list,
  );
  if (ordinary?.op !== "create") throw new Error("Missing ordinary list");
  listRange(runtime, ordinary.id, {
    revision: 0,
    start: 0,
    end: 2,
    drag: null,
    focus: null,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  runtime.api.text("gone");
  runtime.drain();
  const count = runtime.batches.length;
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(count);
  expect(runtime.errors).toEqual([]);
});

test("a later range request replaces an earlier one before commit", () => {
  const runtime = realm(script);
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  listRange(runtime, list, { revision: 1, start: 0, end: 2, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: null });
  listRange(runtime, list, { revision: 1, start: 1, end: 3, focus: null });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(createdRows(runtime.batches[1])).toEqual(["c"]);
  expect(rowsOps(runtime, 1)?.[0]).toMatchObject({
    revision: 1,
    mounted: [{ start: 1, count: 2 }],
  });
});

/** Core's per-batch op limit (`dekto_core::MAX_OPS`); a larger batch is fatal. */
const CORE_MAX_OPS = 100_000;

test("a large insertion inside the mounted window mounts a bounded reservoir", () => {
  const runtime = realm(script);
  const data = Array.from({ length: 200 }, (_, index) => `r${index}`);
  runtime.api.windowList(data, { initialNumToRender: 50 });
  runtime.drain();
  const inserted = Array.from({ length: 100_000 }, (_, index) => `n${index}`);
  runtime.api.windowList(
    [...data.slice(0, 20), ...inserted, ...data.slice(20)],
    { initialNumToRender: 50 },
  );
  runtime.drain();
  expect(runtime.errors).toEqual([]);
  // Every committed batch has passed the wire schema in `realm`.
  expect(runtime.batches).toHaveLength(2);
  const batch = runtime.batches[1];
  expect(batch?.ops.length).toBeLessThan(CORE_MAX_OPS);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 100_200,
      mounted: [{ start: 0, count: 512 }],
      splices: [{ at: 20, remove: 0, insert: 100_000 }],
    },
  ]);
  // Rows 20..49 left the reservoir; 492 inserted rows joined it.
  const ops = batch?.ops ?? [];
  expect(ops.filter((op) => op.op === "destroy")).toHaveLength(30);
  expect(
    ops.filter((op) => op.op === "create" && "view" in op.kind),
  ).toHaveLength(2 * 492);
});

test("a coarse 10 to 1M data replacement mounts a bounded reservoir", () => {
  const runtime = realm(script);
  const data = Array.from({ length: 10 }, (_, index) => `r${index}`);
  runtime.api.windowList(data);
  runtime.drain();
  const next = Array.from({ length: 1_000_000 }, (_, index) =>
    index === 0 ? "r0" : `n${index}`,
  );
  runtime.api.windowList(next);
  runtime.drain();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops.length).toBeLessThan(CORE_MAX_OPS);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: 65536,
      revision: 2,
      count: 1_000_000,
      mounted: [{ start: 0, count: 512 }],
      splices: [{ at: 1, remove: 9, insert: 999_999 }],
    },
  ]);
});

test("range requests past the committed count are ignored and valid ones still apply", () => {
  const runtime = realm(script);
  runtime.api.sessionList(sixRows, { initialNumToRender: 2 });
  runtime.drain();
  const list = windowedListId(runtime);
  listRange(runtime, list, { revision: 1, start: 4, end: 7, focus: null });
  runtime.drain();
  listRange(runtime, list, { revision: 1, start: 3, end: 5, focus: 6 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
  listRange(runtime, list, { revision: 1, start: 4, end: 6, focus: 0 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(rowsOps(runtime, 1)).toEqual([
    {
      op: "list_rows",
      id: list,
      revision: 1,
      count: 6,
      mounted: [
        { start: 0, count: 1 },
        { start: 4, count: 2 },
      ],
    },
  ]);
});
