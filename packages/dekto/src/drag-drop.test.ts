import { expect, test } from "vitest";
import {
  accessibilityDeclaration,
  accessibilityEqual,
} from "./accessibility.js";
import type { DroppedFileHandle } from "./events.js";
import { validateDragDropAndContextMenu } from "./host-validate.js";
import { listWindowRuns, requestedListWindow } from "./list.js";
import { mapWindow } from "./list-diff.js";
import {
  rendererRealm as realm,
  rendererScenario as scenario,
  rendererScript as script,
} from "./renderer.test-helper.js";
import { makeElement } from "./shadow-tree.js";

test("dropped Image handles accept only the nonzero u32 range and exact sources", () => {
  for (const dropped of [1, 0xffffffff]) {
    const image = makeElement("Image", { source: { dropped } });
    expect(image.type === "Image" && image.source).toEqual({ dropped });
  }
  for (const dropped of [0, -1, 1.5, NaN, Infinity, 0x100000000])
    expect(() => makeElement("Image", { source: { dropped } })).toThrow(
      /handle/,
    );
  expect(() =>
    makeElement("Image", {
      source: { dropped: 1, file: "x" } as { dropped: number },
    }),
  ).toThrow(/one key/);
});

test("file declarations reject non-Views and drop styles complete edges from the base", () => {
  for (const type of [
    "Text",
    "TextInput",
    "Image",
    "Slider",
    "ActivityIndicator",
  ])
    for (const props of [
      { onFileDrop: () => {} },
      { dropStyle: { opacity: 0.5 } },
    ])
      expect(() => validateDragDropAndContextMenu(type, props)).toThrow(
        /file drops/,
      );
  expect(
    makeElement("View", { style: { padding: 4 }, dropStyle: { paddingTop: 7 } })
      .dropStyle,
  ).toEqual({ padding: [7, 4, 4, 4] });
  expect(() => makeElement("View", { dropStyle: { gap: -1 } })).toThrow(
    /dropStyle/,
  );
});

test("live declarations canonicalize, compare and reject invalid runtime values", () => {
  expect(
    accessibilityDeclaration({ accessibilityLiveRegion: "polite" }),
  ).toEqual({ live: "polite" });
  expect(accessibilityEqual({ live: "polite" }, { live: "assertive" })).toBe(
    false,
  );
  expect(accessibilityEqual({ live: "polite" }, { live: "polite" })).toBe(true);
  expect(() =>
    accessibilityDeclaration({ accessibilityLiveRegion: "off" as "polite" }),
  ).toThrow(/live/);
});

test("drag pins map through inserts and removals and changing only drag requests a new answer", () => {
  const window = { start: 10, end: 12, focus: 2, drag: 20 };
  expect(mapWindow(window, [{ at: 5, remove: 0, insert: 3 }])).toEqual({
    start: 13,
    end: 15,
    focus: 2,
    drag: 23,
  });
  expect(mapWindow(window, [{ at: 20, remove: 1, insert: 0 }]).drag).toBeNull();
  expect(
    requestedListWindow(
      { revision: 1, ...window, drag: 25 },
      { revision: 1, count: 30, window },
    ),
  ).toEqual({ ...window, drag: 25 });
  expect(listWindowRuns({ start: 5, end: 5, focus: 2, drag: 8 }, 4)).toEqual([
    { start: 2, count: 1 },
    { start: 4, count: 1 },
    { start: 8, count: 1 },
  ]);
});

// The public component accepts issued capabilities, while ordinary numbers stay wire-only.
type Reject<Value extends false> = Value;
export type DroppedSourceTypeChecks = [
  Reject<number extends DroppedFileHandle ? true : false>,
  Reject<
    { source: { dropped: number } } extends import("./components.js").ImageProps
      ? true
      : false
  >,
  Reject<
    "onReorder" extends keyof import("./section-list.js").SectionListProps<string>
      ? true
      : false
  >,
];

// List reorder and file drops through the renderer test app (renderer.test-helper.ts).

test("list reorder interest changes once and equal declarations send nothing", () => {
  const runtime = realm(script);
  const list = { axis: "vertical", item_extent: 32 };
  runtime.api.accessible({ view: { list } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.accessible({ view: { list: { ...list, reorder: true } } });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { list: { set: { ...list, reorder: true } } },
    },
  ]);
  runtime.api.accessible({ view: { list: { ...list, reorder: true } } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  runtime.api.accessible({ view: { list } });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { list: { set: list } } },
  ]);
});

function listDeclaration(runtime: ReturnType<typeof realm>): {
  list: number;
  rows: number[];
} {
  const batch = runtime.batches.at(-1);
  const list = batch?.ops.find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view.list,
  );
  if (list?.op !== "create") throw new Error("Missing list declaration");
  const rows =
    batch?.ops.flatMap((op) =>
      op.op === "append" && op.parent === list.id ? [op.child] : [],
    ) ?? [];
  return { list: list.id, rows };
}

scenario("drag-drop-api", (runtime) => {
  const dropped: unknown[] = [];
  runtime.api.dndView({
    onFileDrop: (event: unknown) => dropped.push(event),
    dropStyle: { borderColor: "#123456" },
  });
  runtime.drain();
  const target = runtime.batches[0]?.ops.find((op) => op.op === "create");
  if (target?.op !== "create") throw new Error("Missing drop target");
  expect("view" in target.kind && target.kind.view).toMatchObject({
    drop: { files: true },
    drop_style: { border_color: [18, 52, 86, 255] },
  });
  runtime.event({
    node: target.id,
    kind: "drop_files",
    x: 5,
    y: 6,
    files: [{ name: "photo.png", handle: 7, path: null }],
    total: 2,
    priority: "discrete",
  });
  expect(dropped).toEqual([
    {
      x: 5,
      y: 6,
      files: [{ name: "photo.png", handle: 7, path: null }],
      total: 2,
    },
  ]);
  runtime.api.image({ source: { dropped: 7 } });
  runtime.drain();
  const data = ["a", "b", "c"];
  runtime.api.dndList(data, {
    onReorder: () => {},
    getReorderAnnouncement: (item: string, to: number) =>
      `${item} at ${to + 1}`,
  });
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const row = rows[0];
  if (row === undefined) throw new Error("Missing row");
  runtime.event({
    node: list,
    kind: "reorder",
    row,
    from: 0,
    to: 1,
    input: "keyboard",
    priority: "discrete",
  });
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain("a at 2");
  runtime.api.dndList(["b", "a", "c"], {
    onReorder: () => {},
    getReorderAnnouncement: (item: string, to: number) =>
      `${item} at ${to + 1}`,
  });
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("a at 2");
});

test("file-drop callbacks use committed handlers, reset interest, and ignore hidden or unmounted targets", () => {
  const runtime = realm(script);
  const first: unknown[] = [],
    latest: unknown[] = [];
  const props = {
    onFileDrop: (event: unknown) => first.push(event),
    dropStyle: { paddingTop: 3 },
    style: { padding: 2 },
  };
  runtime.api.dndView(props);
  runtime.drain();
  const before = runtime.batches.length;
  runtime.api.dndView({
    ...props,
    onFileDrop: (event: unknown) => latest.push(event),
    dropStyle: { paddingTop: 3 },
    style: { padding: 2 },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before);
  const event = {
    node: 65536,
    kind: "drop_files" as const,
    x: 0,
    y: 0,
    files: [],
    total: 1,
    priority: "discrete" as const,
  };
  runtime.event(event);
  expect(first).toEqual([]);
  expect(latest).toHaveLength(1);
  runtime.api.dndView({ ...props, hidden: true });
  runtime.drain();
  runtime.event(event);
  expect(first).toEqual([]);
  runtime.api.dndView({});
  runtime.drain();
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: {
      style: "reset",
      drop: "reset",
      drop_style: "reset",
      hidden: { set: false },
    },
  });
  runtime.event(event);
  expect(latest).toHaveLength(1);
  runtime.api.unmount();
  runtime.drain();
  runtime.event(event);
  expect(latest).toHaveLength(1);
});

test("reorder interest is presence-only and stale row identities cannot move a different item", () => {
  const runtime = realm(script);
  const calls: unknown[] = [];
  const data = ["a", "b", "c"];
  const options = { onReorder: (info: unknown) => calls.push(info) };
  runtime.api.dndList(data, options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const row = rows[0];
  if (row === undefined) throw new Error("Missing row");
  const before = runtime.batches.length;
  runtime.api.dndList(data, { ...options });
  runtime.drain();
  expect(runtime.batches).toHaveLength(before);
  const event = {
    node: list,
    kind: "reorder" as const,
    row,
    from: 0,
    to: 2,
    input: "pointer" as const,
    priority: "discrete" as const,
  };
  runtime.event(event);
  expect(calls).toEqual([{ from: 0, to: 2, item: "a", input: "pointer" }]);
  runtime.api.dndList(["b", "a", "c"], options);
  runtime.drain();
  runtime.event(event);
  expect(calls).toHaveLength(1);
  runtime.event({ ...event, row: rows[1] ?? 0 });
  expect(calls).toHaveLength(2);
  runtime.api.dndList(["b", "c"], options);
  runtime.drain();
  runtime.event(event);
  expect(calls).toHaveLength(2);
  runtime.api.dndList(["b", "c"]);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain(
    '"reorder":true',
  );
});

test("windowed List mounts four ascending runs and deduplicates drag, focus and sticky pins", () => {
  const runtime = realm(script);
  const data = Array.from({ length: 30 }, (_, index) => String(index));
  runtime.api.dndList(data, {
    windowed: true,
    initialNumToRender: 2,
    stickyHeaderIndices: [5],
  });
  runtime.drain();
  const request = (drag: number | null, focus: number | null = 2) => {
    runtime.event({
      node: 65536,
      kind: "list_range",
      revision: 1,
      start: 10,
      end: 12,
      focus,
      drag,
      priority: "continuous",
    });
    runtime.drain();
  };
  request(20);
  const runs = () =>
    runtime.batches.at(-1)?.ops.find((op) => op.op === "list_rows");
  expect(runs()).toMatchObject({
    mounted: [
      { start: 2, count: 1 },
      { start: 5, count: 1 },
      { start: 10, count: 2 },
      { start: 20, count: 1 },
    ],
  });
  request(5);
  expect(runs()).toMatchObject({
    mounted: [
      { start: 2, count: 1 },
      { start: 5, count: 1 },
      { start: 10, count: 2 },
    ],
  });
  request(11, 5);
  expect(runs()).toMatchObject({
    mounted: [
      { start: 5, count: 1 },
      { start: 10, count: 2 },
    ],
  });
  const before = runtime.batches.length;
  request(30);
  expect(runtime.batches).toHaveLength(before);
  request(null);
  expect(runs()).toMatchObject({
    mounted: [
      { start: 2, count: 1 },
      { start: 5, count: 1 },
      { start: 10, count: 2 },
    ],
  });
});

test("pointer moves and rejected keyboard moves announce nothing; accepted keyboard moves use default text", () => {
  const runtime = realm(script);
  const data = ["a", "b", "c"];
  const options = { onReorder: () => {} };
  runtime.api.dndList(data, options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const row = rows[0];
  if (row === undefined) throw new Error("Missing row");
  const event = {
    node: list,
    kind: "reorder" as const,
    row,
    from: 0,
    to: 2,
    input: "pointer" as const,
    priority: "discrete" as const,
  };
  runtime.event(event);
  runtime.api.dndList(["b", "c", "a"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain(
    "Moved to position",
  );
  runtime.event({ ...event, from: 2, to: 1, input: "keyboard" });
  runtime.api.dndList(["b", "c", "a"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain(
    "Moved to position",
  );
  runtime.event({ ...event, from: 2, to: 1, input: "keyboard" });
  runtime.api.dndList(["b", "a", "c"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Moved to position 2 of 3",
  );
});

test.each([
  { from: 0, to: 2, next: ["hidden", "b", "a"] },
  { from: 2, to: 0, next: ["b", "a", "hidden"] },
])(
  "keyboard move $from → $to across a hidden row announces the accepted destination",
  ({ from, to, next }) => {
    const runtime = realm(script);
    const options = { onReorder: () => {} };
    runtime.api.dndHiddenList(["a", "hidden", "b"], options);
    runtime.drain();
    const { list, rows } = listDeclaration(runtime);
    const row = rows[from];
    if (row === undefined) throw new Error("Missing source row");
    runtime.event({
      node: list,
      kind: "reorder",
      row,
      from,
      to,
      input: "keyboard",
      priority: "discrete",
    });
    const before = runtime.batches.length;
    runtime.api.dndHiddenList(next, options);
    runtime.drain();
    expect(JSON.stringify(runtime.batches.slice(before))).toContain(
      `Moved to position ${to + 1} of 3`,
    );
  },
);

test.each([
  { from: 0, to: 2 },
  { from: 2, to: 0 },
])("keyboard move $from → $to rejects a non-adjacent swap", ({ from, to }) => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  runtime.api.dndHiddenList(["a", "hidden", "b"], options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const row = rows[from];
  if (row === undefined) throw new Error("Missing source row");
  runtime.event({
    node: list,
    kind: "reorder",
    row,
    from,
    to,
    input: "keyboard",
    priority: "discrete",
  });
  const before = runtime.batches.length;
  // A swap puts the source at `to`, but does not shift the destination neighbour.
  runtime.api.dndHiddenList(["b", "hidden", "a"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
    "Moved to position",
  );
});

test("Pressable forwards file declarations and a drop style alone declares no interest", () => {
  const runtime = realm(script);
  const files: unknown[] = [];
  runtime.api.pressable({
    onFileDrop: (event: unknown) => files.push(event),
    dropStyle: { opacity: 0.5 },
  });
  runtime.drain();
  const target = runtime.batches[0]?.ops.find((op) => op.op === "create");
  expect(target?.op === "create" && target.kind).toMatchObject({
    view: { drop: { files: true }, drop_style: { opacity: 0.5 } },
  });
  runtime.event({
    node: 65536,
    kind: "drop_files",
    x: 1,
    y: 2,
    files: [],
    total: 3,
    priority: "discrete",
  });
  expect(files).toHaveLength(1);
  runtime.api.pressable({ dropStyle: { opacity: 0.5 } });
  runtime.drain();
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: { drop: "reset" },
  });
});

test("reorder hints follow the axis and preserve application hints without adding focus", () => {
  const runtime = realm(script);
  runtime.api.dndList(["a", "b"], {
    onReorder: () => {},
    horizontal: true,
    getItemAccessibility: (item: string) =>
      item === "a" ? { accessibilityHint: "Move this entry" } : {},
  });
  runtime.drain();
  const declarations = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && "view" in op.kind ? [op.kind.view] : [],
  );
  expect(declarations?.[1]).toMatchObject({
    accessibility: { hint: "Move this entry" },
  });
  expect(declarations?.[2]).toMatchObject({
    accessibility: { hint: "Option-Left or Option-Right to move" },
  });
  expect(declarations?.[1]).not.toHaveProperty("focusable");
  expect(declarations?.[2]).not.toHaveProperty("focusable");
});

test("review_repeated_keyboard_destination_announces_each_accepted_move", () => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  runtime.api.dndList(["a", "b", "c"], options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const send = (row: number | undefined) =>
    runtime.event({
      node: list,
      kind: "reorder",
      row: row ?? 0,
      from: 1,
      to: 0,
      input: "keyboard",
      priority: "discrete",
    });
  send(rows[1]);
  runtime.api.dndList(["b", "a", "c"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Moved to position 1 of 3",
  );
  const before = runtime.batches.length;
  send(rows[0]);
  runtime.api.dndList(["a", "b", "c"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.slice(before))).toContain(
    "Moved to position 1 of 3",
  );
});

test("review_rejected_keyboard_move_does_not_announce_a_later_prepend", () => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  runtime.api.dndList(["a", "b", "c"], options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  runtime.event({
    node: list,
    kind: "reorder",
    row: rows[0] ?? 0,
    from: 0,
    to: 1,
    input: "keyboard",
    priority: "discrete",
  });
  // Handler rejected the move. Later an independent data update prepends a row.
  const before = runtime.batches.length;
  runtime.api.dndList(["x", "a", "b", "c"], options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
    "Moved to position",
  );
});

test("accepted keyboard moves replace only the status node; pointer and idle commits preserve it", () => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  const initial = ["a", "b", "c"];
  runtime.api.dndList(initial, options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  const status = runtime.batches[0]?.ops.find(
    (op) =>
      op.op === "create" &&
      "view" in op.kind &&
      op.kind.view.accessibility?.live === "polite",
  );
  if (status?.op !== "create") throw new Error("Missing status node");
  let statusId = status.id;
  const move = (row: number | undefined, input: "pointer" | "keyboard") => {
    const beforeEvent = runtime.batches.length;
    runtime.event({
      node: list,
      kind: "reorder",
      row: row ?? 0,
      from: 1,
      to: 0,
      input,
      priority: "discrete",
    });
    runtime.drain();
    expect(runtime.batches).toHaveLength(beforeEvent);
  };
  for (const [row, data] of [
    [rows[1], ["b", "a", "c"]],
    [rows[0], initial],
  ] as const) {
    move(row, "keyboard");
    const before = runtime.batches.length;
    runtime.api.dndList(data, options);
    runtime.drain();
    expect(runtime.batches).toHaveLength(before + 1);
    const operations = runtime.batches.at(-1)?.ops ?? [];
    const created = operations.filter((op) => op.op === "create");
    expect(created).toHaveLength(1);
    const freshStatus = created[0];
    if (freshStatus?.op !== "create") throw new Error("Missing fresh status");
    expect(freshStatus.id).not.toBe(statusId);
    expect(freshStatus.kind).toEqual({
      view: {
        style: { width: { points: 0 }, height: { points: 0 } },
        accessibility: {
          live: "polite",
          value: { text: "Moved to position 1 of 3" },
        },
      },
    });
    expect(operations.filter((op) => op.op === "destroy")).toEqual([
      { op: "destroy", id: statusId },
    ]);
    expect(operations.filter((op) => op.op === "patch")).toEqual([]);
    expect(operations).toContainEqual({
      op: "remove",
      parent: 0,
      child: statusId,
    });
    expect(operations).toContainEqual({
      op: "append",
      parent: 0,
      child: freshStatus.id,
    });
    expect(operations).toHaveLength(6);
    statusId = freshStatus.id;
    runtime.api.dndList([...data], options);
    runtime.drain();
    expect(runtime.batches).toHaveLength(before + 1);
  }
  move(rows[1], "pointer");
  runtime.api.dndList(["b", "a", "c"], options);
  runtime.drain();
  expect(runtime.batches.at(-1)?.ops.map((op) => op.op)).toEqual([
    "remove",
    "insert",
  ]);
});

test.each([
  ["swap elsewhere", ["a", "b", "d", "c"]],
  ["same-count shift", ["x", "a", "b", "c"]],
])(
  "a rejected handler drops its pending move on an unrelated %s",
  (_, nextData) => {
    const runtime = realm(script);
    const announcements: string[] = [];
    const options = {
      onReorder: () => {},
      getReorderAnnouncement: (item: string) => {
        announcements.push(item);
        return `Moved ${item}`;
      },
    };
    runtime.api.dndList(["a", "b", "c", "d"], options);
    runtime.drain();
    const { list, rows } = listDeclaration(runtime);
    runtime.event({
      node: list,
      kind: "reorder",
      row: rows[1] ?? 0,
      from: 1,
      to: 2,
      input: "keyboard",
      priority: "discrete",
    });
    runtime.drain();
    const before = runtime.batches.length;
    runtime.api.dndList(nextData, options);
    runtime.drain();
    // Even a later snapshot matching the original swap cannot revive the request.
    runtime.api.dndList(["a", "c", "b", "d"], options);
    runtime.drain();
    expect(announcements).toEqual([]);
    expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
      "Moved",
    );
  },
);

test.each(["pointer", "keyboard"] as const)(
  "a newer %s request replaces the pending keyboard move",
  (input) => {
    const runtime = realm(script);
    const options = { onReorder: () => {} };
    runtime.api.dndList(["a", "b", "c", "d"], options);
    runtime.drain();
    const { list, rows } = listDeclaration(runtime);
    runtime.event({
      node: list,
      kind: "reorder",
      row: rows[0] ?? 0,
      from: 0,
      to: 1,
      input: "keyboard",
      priority: "discrete",
    });
    runtime.event({
      node: list,
      kind: "reorder",
      row: rows[2] ?? 0,
      from: 2,
      to: 3,
      input,
      priority: "discrete",
    });
    const before = runtime.batches.length;
    runtime.api.dndList(["b", "a", "c", "d"], options);
    runtime.drain();
    expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
      "Moved to position",
    );
  },
);

test.each([
  ["b", "a"],
  ["b", "a", "c", "x"],
])("a keyboard swap with changed count is rejected: %j", (...data) => {
  const runtime = realm(script);
  const options = { onReorder: () => {} };
  runtime.api.dndList(["a", "b", "c"], options);
  runtime.drain();
  const { list, rows } = listDeclaration(runtime);
  runtime.event({
    node: list,
    kind: "reorder",
    row: rows[0] ?? 0,
    from: 0,
    to: 1,
    input: "keyboard",
    priority: "discrete",
  });
  const before = runtime.batches.length;
  runtime.api.dndList(data, options);
  runtime.drain();
  expect(JSON.stringify(runtime.batches.slice(before))).not.toContain(
    "Moved to position",
  );
});
