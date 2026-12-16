import { execFileSync } from "node:child_process";
import { setFlagsFromString } from "node:v8";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { ops, opsOf, textWrites } from "./batch-ops.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import { List } from "./list.js";
import { remapRanges, remapRow } from "./list-diff.js";
import {
  type ListSelection,
  RangeSelection,
  RowSpace,
  resolveSelection,
} from "./list-selection.js";
import type { Batch, Event, Modifiers, SelectionRange } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { normalizeStyle } from "./style.js";

// The real reconciler and emitter run in a bare realm, so these tests see exactly
// the batches native would receive.
const source = `import React, {useState} from 'react';
import {createRoot, Image, List, SectionList, Text, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
globalThis.keyCalls = 0;
const keyExtractor = (item) => { globalThis.keyCalls++; return item; };
const renderItem = ({item}) => h(Text, null, item);
const markItem = ({item, selected}) => h(Text, {selectedStyle: {color: '#ffffff'}}, item + (selected ? '*' : ''));
const header = ({section}) => h(Text, null, 'H:' + section.key);
function Controlled({data, initial, accept, record, extra, sections}) {
  const [selection, setSelection] = useState(initial);
  const onSelectionChange = (next) => { record(next); if (accept(next)) setSelection(next); };
  return sections
    ? h(SectionList, {sections, itemExtent: 20, keyExtractor, renderItem, renderSectionHeader: header,
        selectionMode: 'multiple', selection, onSelectionChange, ...extra})
    : h(List, {data, itemExtent: 20, keyExtractor, renderItem, selectionMode: 'multiple', selection,
        onSelectionChange, ...extra});
}
const reverseKey = item => item === 'a' ? 'b' : 'a';
globalThis.api = {
  pair(props) { root.render(h(View, null,
    h(List, {itemExtent: 20, renderItem, selectionMode: 'multiple', ...props, keyExtractor, onSelectionChange: props.recordFirst}),
    h(List, {itemExtent: 20, renderItem, selectionMode: 'multiple', ...props, keyExtractor: reverseKey, onSelectionChange: props.recordSecond}))); },
  list(props) { root.render(h(List, {itemExtent: 20, keyExtractor, renderItem, ...props})); },
  sized(props) { root.render(h(List, {keyExtractor, renderItem, ...props})); },
  marked(props) { root.render(h(List, {itemExtent: 20, keyExtractor, renderItem: markItem, ...props})); },
  sections(props) { root.render(h(SectionList, {itemExtent: 20, keyExtractor, renderItem,
    renderSectionHeader: header, ...props})); },
  controlled(props) { root.render(h(Controlled, props)); },
  view(props) { root.render(h(View, props, h(Text, {selectedStyle: props.textSelected}, 'x'))); },
  image(props) { root.render(h(Image, {source: {bundle: 'a.png'}, ...props})); },
};`;

const productionScript = await compile(source, { production: true });

type Props = Record<string, unknown>;
interface Api {
  pair(props: Props): void;
  list(props: Props): void;
  /** A List whose props name the extent of its rows. */
  sized(props: Props): void;
  marked(props: Props): void;
  sections(props: Props): void;
  controlled(props: Props): void;
  view(props: Props): void;
  image(props: Props): void;
}

const LIST = 65536;

function realm(script = productionScript) {
  const realm = createRealm(script);
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    caught: realm.caught,
    get keyCalls() {
      return realm.globals.keyCalls as number;
    },
    set keyCalls(value: number) {
      realm.globals.keyCalls = value;
    },
    render(kind: keyof Api, props: Props) {
      api[kind](props);
      realm.drain();
    },
    event(event: Event) {
      realm.event(event);
    },
    /** Posts a native snapshot of the list at LIST. */
    snapshot(
      revision: number,
      rowsRevision: number,
      ranges: SelectionRange[],
      sync = false,
      anchor: number | null = ranges[0]?.start ?? null,
      cursor: number | null = anchor,
    ) {
      realm.event({
        node: LIST,
        kind: "selection_change",
        priority: "discrete",
        revision,
        rows_revision: rowsRevision,
        ranges,
        anchor,
        cursor,
        sync,
      });
    },
  };
}

/** IDs of the row wrappers appended to the list, in order. */
function rowIds(batch: Batch | undefined): number[] {
  return (batch?.ops ?? []).flatMap((op) =>
    op.op === "append" && op.parent === LIST ? [op.child] : [],
  );
}

const ROW_SPACE_REQUIRED = { mode: "multiple" } as const;

test("a non-windowed selectable list declares its row space with every data change", () => {
  const runtime = realm();
  const data = ["a", "b", "c"];
  runtime.render("list", { data, selectionMode: "multiple" });
  const mount = runtime.batches[0];
  const created = mount?.ops[0];
  expect(created).toEqual({
    op: "create",
    id: LIST,
    kind: {
      view: {
        focusable: true,
        list: {
          axis: "vertical",
          item_extent: 20,
          selection: ROW_SPACE_REQUIRED,
        },
      },
    },
  });
  expect(opsOf(mount, "list_rows")).toEqual([
    {
      op: "list_rows",
      id: LIST,
      revision: 1,
      count: 3,
      mounted: [{ start: 0, count: 3 }],
      splices: [{ at: 0, remove: 0, insert: 3 }],
    },
  ]);
  // A move keeps the count, so only the declaration tells native the indices moved.
  runtime.render("list", { data: ["c", "a", "b"], selectionMode: "multiple" });
  const move = runtime.batches[1];
  expect(
    opsOf(move, "insert").length + opsOf(move, "append").length,
  ).toBeGreaterThan(0);
  expect(opsOf(move, "list_rows")).toEqual([
    {
      op: "list_rows",
      id: LIST,
      revision: 2,
      count: 3,
      mounted: [{ start: 0, count: 3 }],
      splices: [
        { at: 0, remove: 0, insert: 1 },
        { at: 3, remove: 1, insert: 0 },
      ],
    },
  ]);
  // Removing every row declares the empty run list.
  runtime.render("list", { data: [], selectionMode: "multiple" });
  expect(opsOf(runtime.batches[2], "list_rows")).toEqual([
    {
      op: "list_rows",
      id: LIST,
      revision: 3,
      count: 0,
      mounted: [],
      splices: [{ at: 0, remove: 3, insert: 0 }],
    },
  ]);
  expect(runtime.batches).toHaveLength(3);
});

test("leaving selection drops the row space and returning restarts it at revision 1", () => {
  const runtime = realm();
  runtime.render("list", { data: ["a", "b"], selectionMode: "single" });
  runtime.render("list", { data: ["a", "b"] });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: LIST,
      props: {
        focusable: { set: false },
        list: { set: { axis: "vertical", item_extent: 20 } },
      },
    },
  ]);
  // Plain lists never declare rows.
  runtime.render("list", { data: ["b", "a"] });
  expect(opsOf(runtime.batches[2], "list_rows")).toEqual([]);
  runtime.render("list", { data: ["b", "a"], selectionMode: "single" });
  expect(opsOf(runtime.batches[3], "list_rows")).toEqual([
    {
      op: "list_rows",
      id: LIST,
      revision: 1,
      count: 2,
      mounted: [{ start: 0, count: 2 }],
      splices: [{ at: 0, remove: 0, insert: 2 }],
    },
  ]);
});

test("defaultSelection is requested once, against revision 0, in the creating batch", () => {
  const runtime = realm();
  const record: unknown[] = [];
  const props = {
    data: ["a", "b", "c"],
    selectionMode: "multiple",
    defaultSelection: ["c", "b"],
    onSelectionChange: (selection: ListSelection) => record.push(selection),
  };
  runtime.render("list", props);
  const ops = runtime.batches[0]?.ops ?? [];
  expect(ops.at(-1)).toEqual({
    op: "set_list_selection",
    id: LIST,
    expected_revision: 0,
    ranges: [{ start: 1, count: 2 }],
    anchor: 1,
    cursor: 1,
  });
  expect(ops.at(-2)?.op).toBe("list_rows");
  // An acknowledgement is bookkeeping, and the default is never requested again.
  runtime.snapshot(1, 1, [{ start: 1, count: 2 }], true, 1, 1);
  runtime.render("list", { ...props, data: ["a", "b", "c", "d"] });
  expect(opsOf(runtime.batches[1], "set_list_selection")).toEqual([]);
  expect(record).toEqual([]);
});

test("a selection mode change starts a new epoch and requests the default again", () => {
  const runtime = realm();
  const props = { data: ["a", "b"], defaultSelection: ["a"] };
  runtime.render("list", { ...props, selectionMode: "multiple" });
  runtime.snapshot(1, 1, [{ start: 0, count: 1 }], true);
  runtime.render("list", { ...props, selectionMode: "single" });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: LIST,
      props: {
        list: {
          set: {
            axis: "vertical",
            item_extent: 20,
            selection: { mode: "single" },
          },
        },
      },
    },
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 0,
      ranges: [{ start: 0, count: 1 }],
      anchor: 0,
      cursor: 0,
    },
  ]);
});

test("a list declared anew keeps its node and its rows, whatever has changed", () => {
  const data = Array.from({ length: 40 }, (_, row) => String(row));
  const single = { selectionMode: "single" };
  const multiple = { selectionMode: "multiple" };
  const declarations: Props[] = [
    single,
    multiple,
    { ...multiple, allowsEmptySelection: false, selectionHighlight: "none" },
    {},
    { onReorder: () => {} },
    { stickyHeaderIndices: [0, 7] },
    { overscan: 400 },
    { stickToEnd: true },
    { style: { gap: 8, padding: 30 } },
    {},
  ];
  for (const windowed of [false, true])
    for (const extent of ["itemExtent", "estimatedItemExtent"]) {
      const runtime = realm();
      const list = { data, windowed, [extent]: 20 };
      runtime.render("sized", list);
      const mounted = runtime.batches.length;
      const created = new Set(
        ops(runtime.batches).flatMap((op) =>
          op.op === "create" ? [op.id] : [],
        ),
      );
      for (const declaration of declarations)
        runtime.render("sized", { ...list, ...declaration });
      runtime.render("sized", { ...list, [extent]: 30 });
      const changes = runtime.batches.slice(mounted);
      expect(changes).toHaveLength(declarations.length + 1);
      // A list that can be reordered has an announcement beside it. The rest stays.
      const moved = ops(changes).filter(
        (op) =>
          ("parent" in op && op.parent === LIST) ||
          (op.op === "destroy" && created.has(op.id)),
      );
      expect(moved).toEqual([]);
    }
});

test("policy props patch the list config without a new epoch", () => {
  const runtime = realm();
  const props = {
    data: ["a"],
    selectionMode: "multiple",
    defaultSelection: ["a"],
  };
  runtime.render("list", props);
  runtime.render("list", {
    ...props,
    allowsEmptySelection: false,
    selectionHighlight: "none",
  });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: LIST,
      props: {
        list: {
          set: {
            axis: "vertical",
            item_extent: 20,
            selection: {
              mode: "multiple",
              allow_empty: false,
              highlight: "none",
            },
          },
        },
      },
    },
  ]);
});

test("controlled selection follows the echo rule: one request per observed revision", () => {
  const runtime = realm();
  const record: ListSelection[] = [];
  const props = {
    data: ["a", "b", "c"],
    initial: ["a"],
    accept: () => false,
    record: (selection: ListSelection) => record.push(selection),
  };
  runtime.render("controlled", props);
  expect(opsOf(runtime.batches[0], "set_list_selection")).toEqual([
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 0,
      ranges: [{ start: 0, count: 1 }],
      anchor: 0,
      cursor: 0,
    },
  ]);
  // The acknowledgement matches, calls nothing and owes nothing.
  runtime.snapshot(1, 1, [{ start: 0, count: 1 }], true);
  expect(record).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  // A user change the application rejects is reasserted once, against its revision.
  runtime.snapshot(2, 1, [{ start: 2, count: 1 }]);
  expect(record.map((selection) => [...selection.keys()])).toEqual([["c"]]);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 2,
      ranges: [{ start: 0, count: 1 }],
      anchor: 0,
      cursor: 0,
    },
  ]);
  // Until native answers, later commits never repeat a request against revision 2.
  runtime.render("controlled", { ...props, extra: { style: { gap: 1 } } });
  expect(opsOf(runtime.batches[2], "set_list_selection")).toEqual([]);
  // A Resync (the user moved on to revision 3) is answered against revision 3.
  runtime.snapshot(3, 1, [{ start: 1, count: 1 }], true);
  expect(record).toHaveLength(1);
  expect(opsOf(runtime.batches[3], "set_list_selection")).toEqual([
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 3,
      ranges: [{ start: 0, count: 1 }],
      anchor: 0,
      cursor: 0,
    },
  ]);
  runtime.snapshot(4, 1, [{ start: 0, count: 1 }], true);
  expect(runtime.batches).toHaveLength(4);
});

test("an accepted ListSelection is the native value and owes no request", () => {
  const runtime = realm();
  const record: ListSelection[] = [];
  runtime.render("controlled", {
    data: ["a", "b", "c"],
    initial: [],
    accept: () => true,
    record: (selection: ListSelection) => record.push(selection),
  });
  expect(opsOf(runtime.batches[0], "set_list_selection")).toEqual([]);
  runtime.snapshot(1, 1, [{ start: 0, count: 2 }], false, 0, 1);
  expect(record[0]?.size).toBe(2);
  expect(record[0]?.anchor).toBe("a");
  expect(record[0]?.cursor).toBe("b");
  expect(
    runtime.batches.flatMap((batch) => opsOf(batch, "set_list_selection")),
  ).toEqual([]);
});

test("snapshots of another row space are skipped", () => {
  const runtime = realm();
  const record: ListSelection[] = [];
  const props = {
    data: ["a", "b", "c"],
    initial: [],
    accept: () => true,
    record: (selection: ListSelection) => record.push(selection),
  };
  runtime.render("controlled", props);
  runtime.render("controlled", { ...props, data: ["x", "a", "b", "c"] });
  expect(opsOf(runtime.batches[1], "list_rows")[0]?.revision).toBe(2);
  // Computed before the insert: index 0 meant "a" then, "x" now.
  runtime.snapshot(1, 1, [{ start: 0, count: 1 }]);
  expect(record).toEqual([]);
  runtime.snapshot(1, 2, [{ start: 1, count: 1 }]);
  expect(record.map((selection) => [...selection.keys()])).toEqual([["a"]]);
});

test("JS moves its mirror through its own row edits as native remaps it", () => {
  const runtime = realm();
  runtime.render("marked", { data: ["a", "b"], selectionMode: "multiple" });
  runtime.snapshot(1, 1, [{ start: 0, count: 1 }]);
  // `selected` was read, so the snapshot re-rendered the marked row.
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "append_text", id: LIST + 3, text: "*" },
  ]);
  runtime.render("marked", {
    data: ["x", "a", "b"],
    selectionMode: "multiple",
  });
  const texts = (runtime.batches[2]?.ops ?? []).flatMap((op) =>
    op.op === "create" && "raw" in op.kind ? [op.kind.raw] : [],
  );
  // The inserted row is unselected; "a" keeps its mark at its new index.
  expect(texts).toEqual(["x"]);
  expect(textWrites(runtime.batches[2])).toEqual([]);
});

test("a controlled change committed with a data edit is requested in that batch", () => {
  const runtime = realm();
  const props = {
    data: ["a", "b", "c"],
    initial: ["a"],
    accept: () => true,
    record: () => {},
  };
  runtime.render("controlled", props);
  runtime.snapshot(1, 1, [{ start: 0, count: 1 }], true);
  // Same key set after the insert: the remapped mirror already matches.
  runtime.render("controlled", { ...props, data: ["x", "a", "b", "c"] });
  expect(opsOf(runtime.batches[1], "set_list_selection")).toEqual([]);
  // A keyed selection that changes with the data is requested in the row edit's batch.
  runtime.render("controlled", {
    ...props,
    data: ["x", "a", "b", "c", "d"],
    extra: { selection: ["d"] },
  });
  const ops = runtime.batches[2]?.ops ?? [];
  expect(ops.map((op) => op.op).slice(-2)).toEqual([
    "list_rows",
    "set_list_selection",
  ]);
  expect(ops.at(-1)).toEqual({
    op: "set_list_selection",
    id: LIST,
    expected_revision: 1,
    ranges: [{ start: 4, count: 1 }],
    anchor: 4,
    cursor: 4,
  });
});

// Rows: 0 H:A, 1 a1, 2 a2, 3 H:B, 4 b1, 5 H:C, 6 c1, 7 c2.
const sections = [
  { key: "A", data: ["a1", "a2"] },
  { key: "B", data: ["b1"] },
  { key: "C", data: ["c1", "c2"] },
];

test("ListSelection reads ranges that span section headers", () => {
  const runtime = realm();
  const record: ListSelection[] = [];
  runtime.render("sections", {
    sections,
    selectionMode: "multiple",
    onSelectionChange: (selection: ListSelection) => record.push(selection),
  });
  expect(opsOf(runtime.batches[0], "list_rows")[0]?.count).toBe(8);
  runtime.snapshot(1, 1, [{ start: 0, count: 8 }], false, 1, 7);
  runtime.snapshot(2, 1, [{ start: 2, count: 3 }], false, 2, 4);
  runtime.snapshot(3, 1, [{ start: 3, count: 1 }], false, null, null);
  const [all, across, headerOnly] = record;
  expect(all?.size).toBe(5);
  expect([...(all?.keys() ?? [])]).toEqual(["a1", "a2", "b1", "c1", "c2"]);
  expect(all?.anchor).toBe("a1");
  expect(all?.cursor).toBe("c2");
  expect(all?.has("b1")).toBe(true);
  expect(all?.has("B")).toBe(false);
  expect(across?.size).toBe(2);
  expect([...(across?.keys() ?? [])]).toEqual(["a2", "b1"]);
  expect(across?.has("a1")).toBe(false);
  expect(headerOnly?.size).toBe(0);
  expect([...(headerOnly?.keys() ?? [])]).toEqual([]);
});

test("a SectionList selection request covers headers between selected items", () => {
  const runtime = realm();
  runtime.render("controlled", {
    sections,
    initial: ["b1", "a2", "c1", "c2"],
    accept: () => true,
    record: () => {},
  });
  expect(opsOf(runtime.batches[0], "set_list_selection")).toEqual([
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 0,
      // One range from a2 to c2: headers in it stay unselected natively.
      ranges: [{ start: 2, count: 6 }],
      anchor: 7,
      cursor: 7,
    },
  ]);
  // The user's Cmd+A, accepted: native's form [0, 8) is the value, so no request.
  runtime.snapshot(1, 1, [{ start: 0, count: 8 }], false, 7, 7);
  runtime.render("controlled", {
    sections,
    initial: [],
    accept: () => true,
    record: () => {},
    extra: { selection: ["a1", "a2", "b1", "c1", "c2"] },
  });
  expect(
    runtime.batches
      .slice(1)
      .flatMap((batch) => opsOf(batch, "set_list_selection")),
  ).toEqual([]);
});

test("a snapshot never reads keys: Cmd+A over 100k rows allocates no key per row", () => {
  setFlagsFromString("--expose-gc");
  const gc = runInNewContext("gc") as () => void;
  const runtime = realm();
  const data = Array.from({ length: 100_000 }, (_, index) => `row-${index}`);
  const kept: ListSelection[] = [];
  runtime.render("list", {
    data,
    windowed: true,
    selectionMode: "multiple",
    onSelectionChange: (selection: ListSelection) => {
      kept.push(selection);
      expect(selection.size).toBe(100_000);
    },
  });
  runtime.keyCalls = 0;
  gc();
  const before = process.memoryUsage().heapUsed;
  for (let revision = 1; revision <= 20; revision++)
    runtime.snapshot(
      revision,
      1,
      [{ start: 0, count: 100_000 }],
      false,
      0,
      99_999,
    );
  gc();
  const growth = process.memoryUsage().heapUsed - before;
  expect(kept).toHaveLength(20);
  expect(runtime.keyCalls).toBe(0);
  // Twenty retained snapshots of keyed rows would hold two million strings (>64 MiB).
  expect(growth).toBeLessThan(4 * 1024 * 1024);
  // Keys are read lazily, in row order.
  const iterator = kept[0]?.keys();
  expect([iterator?.next().value, iterator?.next().value]).toEqual([
    "row-0",
    "row-1",
  ]);
  expect(runtime.keyCalls).toBe(2);
});

test("row_action reaches onRowAction only for a list row at its committed index", () => {
  const runtime = realm();
  const actions: unknown[] = [];
  runtime.render("list", {
    data: ["a", "b", "c"],
    selectionMode: "single",
    onRowAction: (info: unknown) => actions.push(info),
  });
  const [, rowB] = rowIds(runtime.batches[0]);
  if (rowB === undefined) throw new Error("Missing rows");
  const action = (row: number, index: number) =>
    runtime.event({
      node: LIST,
      kind: "row_action",
      row,
      index,
      priority: "discrete",
    });
  action(rowB, 1);
  action(rowB, 2);
  // The Text inside the row is not a row of the list.
  action(rowB + 1, 1);
  expect(actions).toEqual([{ item: "b", index: 1 }]);
  // After a move, the old index is stale for that row.
  runtime.render("list", {
    data: ["b", "a", "c"],
    selectionMode: "single",
    onRowAction: (info: unknown) => actions.push(info),
  });
  action(rowB, 1);
  action(rowB, 0);
  expect(actions).toEqual([
    { item: "b", index: 1 },
    { item: "b", index: 0 },
  ]);
});

test("Enter on the list reaches onRowAction for the cursor's row", () => {
  const runtime = realm();
  const actions: unknown[] = [];
  const render = (data: readonly string[]) =>
    runtime.render("list", {
      data,
      selectionMode: "multiple",
      onRowAction: (info: unknown) => actions.push(info),
    });
  const press = (key: string, held: Partial<Modifiers> = {}, repeat = false) =>
    runtime.event({
      node: LIST,
      kind: "key_down",
      key,
      modifiers: {
        control: false,
        alt: false,
        shift: false,
        platform: false,
        function: false,
        ...held,
      },
      repeat,
      priority: "discrete",
    });
  render(["a", "b", "c"]);
  // Nothing has the cursor yet.
  press("enter");
  expect(actions).toEqual([]);
  // The cursor, and not the whole selection.
  runtime.snapshot(1, 1, [{ start: 0, count: 2 }], false, 0, 1);
  press("enter");
  expect(actions).toEqual([{ item: "b", index: 1 }]);
  for (const held of ["control", "alt", "shift", "platform", "function"])
    press("enter", { [held]: true });
  press("enter", {}, true);
  press("space");
  expect(actions).toHaveLength(1);
  // An edit of the data takes the cursor along, before native says so.
  render(["new", "a", "b", "c"]);
  press("enter");
  expect(actions.at(-1)).toEqual({ item: "b", index: 2 });
  expect(actions).toHaveLength(2);
});

test("SectionList row actions carry the section item and ignore headers", () => {
  const runtime = realm();
  const actions: { item: unknown; index: number; section: { key: string } }[] =
    [];
  runtime.render("sections", {
    sections,
    selectionMode: "single",
    onRowAction: (info: (typeof actions)[number]) => actions.push(info),
  });
  const rows = rowIds(runtime.batches[0]);
  const action = (row: number, index: number) =>
    runtime.event({
      node: LIST,
      kind: "row_action",
      row,
      index,
      priority: "discrete",
    });
  action(rows[3] ?? 0, 3);
  action(rows[4] ?? 0, 4);
  expect(
    actions.map(({ item, index, section }) => [item, index, section.key]),
  ).toEqual([["b1", 0, "B"]]);
});

test("selection props are validated in render", () => {
  const base = {
    data: ["a"],
    keyExtractor: (item: string) => item,
    renderItem: () => null,
    itemExtent: 20,
  };
  expect(() =>
    List({
      ...base,
      selectionMode: "multiple",
      selection: ["a"],
      defaultSelection: ["a"],
    }),
  ).toThrow(TypeError);
  expect(() => List({ ...base, selection: ["a"] })).toThrow(/selectionMode/);
  expect(() => List({ ...base, selectionMode: "many" as "single" })).toThrow(
    TypeError,
  );
});

test("keyed selections resolve to covering ranges and reject what native cannot hold", () => {
  const space = new RowSpace(
    5,
    [{ index: 2, kind: "header" }],
    (index) => `k${index}`,
  );
  const none = { ranges: [], anchor: null, cursor: null };
  expect(
    resolveSelection(["k3", "k1", "k4"], space, {}, 1, none, "multiple"),
  ).toEqual({ ranges: [{ start: 1, count: 4 }], anchor: 4, cursor: 4 });
  // A mirror cursor that stays selected keeps the anchor and cursor.
  expect(
    resolveSelection(
      ["k1", "k3"],
      space,
      {},
      1,
      { ranges: [], anchor: 1, cursor: 3 },
      "multiple",
    ),
  ).toEqual({ ranges: [{ start: 1, count: 3 }], anchor: 1, cursor: 3 });
  // A key with no row (one the app just deleted) is ignored in every build.
  expect(
    resolveSelection(["missing", "k1"], space, {}, 1, none, "multiple"),
  ).toEqual({ ranges: [{ start: 1, count: 1 }], anchor: 1, cursor: 1 });
  expect(() =>
    resolveSelection(["k0", "k1"], space, {}, 1, none, "single"),
  ).toThrow(TypeError);
  // Every other row selected needs one range per row; past the cap is an error.
  const wide = new RowSpace(9000, undefined, (index) => `k${index}`);
  const alternate = Array.from({ length: 4097 }, (_, index) => `k${index * 2}`);
  expect(() =>
    resolveSelection(alternate, wide, {}, 1, none, "multiple"),
  ).toThrow(RangeError);
});

test("remapping follows native: removals leave, insertions split, gaps merge", () => {
  const ranges = [
    { start: 0, count: 2 },
    { start: 3, count: 4 },
  ];
  // Insert 2 rows at 4: splits [3, 7) into [3, 4) and [6, 9).
  expect(remapRanges(ranges, [{ at: 4, remove: 0, insert: 2 }])).toEqual([
    { start: 0, count: 2 },
    { start: 3, count: 1 },
    { start: 6, count: 3 },
  ]);
  // Removing the unselected row 2 makes the ranges adjacent: they merge.
  expect(remapRanges(ranges, [{ at: 2, remove: 1, insert: 0 }])).toEqual([
    { start: 0, count: 6 },
  ]);
  // Two splices in final coordinates: remove row 0, then replace old rows 4..5.
  expect(
    remapRanges(ranges, [
      { at: 0, remove: 1, insert: 0 },
      { at: 3, remove: 2, insert: 1 },
    ]),
  ).toEqual([
    { start: 0, count: 1 },
    { start: 2, count: 1 },
    { start: 4, count: 1 },
  ]);
  expect(remapRow(4, [{ at: 3, remove: 2, insert: 0 }])).toBeNull();
  expect(remapRow(6, [{ at: 3, remove: 2, insert: 1 }])).toBe(5);
  expect(remapRow(3, [{ at: 3, remove: 0, insert: 2 }])).toBe(5);
  expect(remapRow(null, [])).toBeNull();
});

test("selectedStyle is a View and Text overlay with set and reset patches", () => {
  const runtime = realm();
  runtime.render("view", {
    selectedStyle: { opacity: 0.5 },
    textSelected: { color: "#ffffff" },
  });
  const [view, text] = runtime.batches[0]?.ops ?? [];
  expect(view).toMatchObject({
    op: "create",
    kind: {
      view: { selected_style: normalizeStyle({ opacity: 0.5 }, "View") },
    },
  });
  expect(text).toMatchObject({
    op: "create",
    kind: {
      text: { selected_style: normalizeStyle({ color: "#ffffff" }, "Text") },
    },
  });
  runtime.render("view", {
    selectedStyle: { opacity: 0.25 },
    textSelected: { color: "#ffffff" },
  });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: LIST,
      props: {
        selected_style: { set: normalizeStyle({ opacity: 0.25 }, "View") },
      },
    },
  ]);
  runtime.render("view", { textSelected: { color: "#ffffff" } });
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: LIST, props: { selected_style: "reset" } },
  ]);
  const image = realm();
  image.render("image", { selectedStyle: { opacity: 0.5 } });
  expect(image.batches).toEqual([]);
  expect(String(image.caught[0])).toMatch(
    /Image does not support selectedStyle/,
  );
});

test("golden: list-selection", () => {
  const runtime = realm();
  const props = {
    selectionMode: "multiple",
    defaultSelection: ["b"],
  };
  runtime.render("marked", { ...props, data: ["a", "b", "c"] });
  runtime.snapshot(1, 1, [{ start: 1, count: 1 }], true);
  runtime.render("marked", { ...props, data: ["c", "a", "b"] });
  runtime.render("marked", { data: ["c", "a", "b"] });
  runtime.render("marked", { ...props, data: ["c", "a", "b", "d"] });
  expectGolden("list-selection", runtime.batches);
});

test("a controlled key array scans once per identity and data version, not per render", () => {
  const runtime = realm();
  const data = Array.from({ length: 10_000 }, (_, index) => `row-${index}`);
  const props = {
    data,
    windowed: true,
    selectionMode: "multiple",
    selection: ["row-9999"],
  };
  runtime.render("list", props);
  runtime.keyCalls = 0;
  for (let render = 0; render < 3; render++)
    runtime.render("list", { ...props, style: { gap: render } });
  // Mounted rows and diff edges only: far below one key per row per render.
  expect(runtime.keyCalls).toBeLessThan(200);
  runtime.render("list", { ...props, data: [...data, "row-new"] });
  expect(runtime.keyCalls).toBeGreaterThan(10_000);
});

test("overflow remaps extend insertion gaps identically to native", () => {
  const ranges = Array.from({ length: 4096 }, (_, index) => ({
    start: index * 4,
    count: 2,
  }));
  const splices = [{ at: 1, remove: 0, insert: 1 }];
  const mapped = remapRanges(ranges, splices);
  expect(mapped).toHaveLength(4096);
  expect(mapped[0]).toEqual({ start: 0, count: 3 });
  // Same paired core case: 4095 local ranges, no aggregate space for a split.
  const aggregate = remapRanges(ranges.slice(0, 4095), splices, 4095);
  expect(aggregate).toHaveLength(4095);
  expect(aggregate[0]).toEqual({ start: 0, count: 3 });
  // Budget pressure alone triggers bridging; ordinary inserts stay unselected.
  expect(remapRanges(ranges.slice(0, 4095), splices)).toHaveLength(4096);
  // Rightmost insertion gaps are bridged first, preserving earlier normal splits.
  expect(
    remapRanges(
      [{ start: 0, count: 10 }],
      [
        { at: 2, remove: 0, insert: 1 },
        { at: 5, remove: 0, insert: 1 },
      ],
      2,
    ),
  ).toEqual([
    { start: 0, count: 2 },
    { start: 3, count: 9 },
  ]);
});

test("the mirror adopts native aggregate-pressure extension at equal revision", () => {
  const runtime = realm();
  const callbacks: ListSelection[] = [];
  const props = {
    selectionMode: "multiple",
    onSelectionChange: (selection: ListSelection) => callbacks.push(selection),
  };
  runtime.render("marked", { ...props, data: ["a", "b"] });
  runtime.snapshot(1, 1, [{ start: 0, count: 2 }]);
  runtime.render("marked", { ...props, data: ["a", "x", "b"] });
  const inserted = runtime.batches
    .at(-1)
    ?.ops.flatMap((op) =>
      op.op === "create" && "raw" in op.kind ? [op.kind.raw] : [],
    );
  expect(inserted).toEqual(["x"]);
  const count = runtime.batches.length;
  // Native had no aggregate room to split, so its remap selected the insert.
  runtime.snapshot(1, 2, [{ start: 0, count: 3 }]);
  expect(runtime.batches).toHaveLength(count + 1);
  expect(textWrites(runtime.batches.at(-1))).toMatchObject([
    { op: "append_text", text: "*" },
  ]);
  expect(callbacks).toHaveLength(1);
});

test("one default key on 100k rows retains less than 1 MiB and builds no index", async () => {
  const runtime = realm();
  runtime.render("list", {
    data: Array.from({ length: 100_000 }, (_, index) => `row-${index}`),
    windowed: true,
    selectionMode: "multiple",
    defaultSelection: ["row-0"],
  });
  expect(runtime.caught).toEqual([]);
  expect(runtime.keyCalls).toBeLessThan(100);
  expect(opsOf(runtime.batches[0], "set_list_selection")[0]).toMatchObject({
    expected_revision: 0,
    ranges: [{ start: 0, count: 1 }],
  });
  // Isolate the allocator probe so collection of earlier test realms cannot mask
  // an index allocation with a negative heap delta.
  const probe = await build({
    stdin: {
      contents: `import {RowSpace, resolveSelection} from './list-selection.ts';
        const index = {};
        let reads = 0;
        const space = new RowSpace(100000, undefined, row => { reads++; return 'row-' + row; }, index);
        const none = {ranges: [], anchor: null, cursor: null};
        globalThis.gc();
        const before = process.memoryUsage().heapUsed;
        const resolved = resolveSelection(['row-0'], space, {}, 1, none, 'multiple');
        globalThis.gc();
        console.log(JSON.stringify({growth: process.memoryUsage().heapUsed - before,
          indexed: index.rows !== undefined, reads, resolved, count: space.count}));`,
      resolveDir: new URL(".", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    platform: "node",
    define: { "process.env.NODE_ENV": '"production"' },
  });
  const code = probe.outputFiles[0]?.text;
  if (code === undefined) throw new Error("Missing heap probe bundle");
  const result = JSON.parse(
    execFileSync(process.execPath, ["--expose-gc", "--eval", code], {
      encoding: "utf8",
    }),
  ) as {
    growth: number;
    indexed: boolean;
    reads: number;
  };
  console.info(
    `One-key 100k resolution retained heap growth: ${result.growth} bytes`,
  );
  expect(result.indexed).toBe(false);
  expect(result.reads).toBe(1);
  expect(result.growth).toBeLessThan(1024 * 1024);
});

test("array resolution scans once, stops early and leaves the full index for has", () => {
  let reads = 0;
  const index = {};
  const keyAt = (row: number) => {
    reads++;
    return `k${row}`;
  };
  const space = new RowSpace(100_000, undefined, keyAt, index);
  const none = { ranges: [], anchor: null, cursor: null };
  const keys = ["k9", "k1", "k9", "k3"];
  expect(resolveSelection(keys, space, {}, 1, none, "multiple")).toEqual({
    ranges: [
      { start: 1, count: 1 },
      { start: 3, count: 1 },
      { start: 9, count: 1 },
    ],
    anchor: 3,
    cursor: 3,
  });
  expect(reads).toBe(10);
  const rerender = new RowSpace(100_000, undefined, keyAt, index);
  expect(
    resolveSelection(
      keys,
      rerender,
      {},
      1,
      { ...none, anchor: 9, cursor: 1 },
      "multiple",
    ).cursor,
  ).toBe(1);
  expect(reads).toBe(10);
  expect(index).not.toHaveProperty("rows");
  resolveSelection([...keys], rerender, {}, 1, none, "multiple");
  expect(reads).toBe(20);
  const snapshot = new RangeSelection(
    {},
    space,
    1,
    [{ start: 1, count: 1 }],
    1,
    1,
  );
  expect(snapshot.has("k1")).toBe(true);
  expect(reads).toBe(100_020);
  expect(snapshot.has("missing")).toBe(false);
  expect(reads).toBe(100_020);
});

for (const kind of ["list", "sections"] as const) {
  test(`${kind} emits and patches its list-level accessibilityLabel`, () => {
    const runtime = realm();
    const props = kind === "list" ? { data: ["a"] } : { sections };
    runtime.render(kind, { ...props, accessibilityLabel: "Mail" });
    expect(opsOf(runtime.batches[0], "create")[0]).toMatchObject({
      id: LIST,
      kind: { view: { accessibility: { label: "Mail" } } },
    });
    runtime.render(kind, { ...props, accessibilityLabel: "Inbox" });
    expect(opsOf(runtime.batches.at(-1), "patch")).toContainEqual({
      op: "patch",
      id: LIST,
      props: { accessibility: { set: { label: "Inbox" } } },
    });
    runtime.render(kind, props);
    expect(opsOf(runtime.batches.at(-1), "patch")).toContainEqual({
      op: "patch",
      id: LIST,
      props: { accessibility: "reset" },
    });
  });
}

test("older snapshots resolve remaining keys without building a full index", () => {
  const owner = {};
  const old = new RowSpace(
    3,
    undefined,
    (row) => ["deleted", "b", "c"][row] ?? "",
  );
  const snapshot = new RangeSelection(
    owner,
    old,
    1,
    [{ start: 0, count: 2 }],
    0,
    1,
  );
  const index = {};
  let reads = 0;
  const current = new RowSpace(
    100_000,
    undefined,
    (row) => {
      reads++;
      return row === 0 ? "b" : `other-${row}`;
    },
    index,
  );
  expect(
    resolveSelection(
      snapshot,
      current,
      owner,
      2,
      { ranges: [], anchor: null, cursor: null },
      "multiple",
    ),
  ).toEqual({
    ranges: [{ start: 0, count: 1 }],
    anchor: null,
    cursor: 0,
  });
  expect(reads).toBe(100_000);
  expect(index).not.toHaveProperty("rows");
});

test("review: lists sharing data have independent key resolution", () => {
  const runtime = realm();
  runtime.render("pair", { data: ["a", "b"], selection: ["a"] });
  expect(runtime.caught).toEqual([]);
  const requests = opsOf(runtime.batches[0], "set_list_selection");
  expect(requests.map((request) => request.ranges)).toEqual([
    [{ start: 0, count: 1 }],
    [{ start: 1, count: 1 }],
  ]);
});

test("lists sharing data have independent lazy has indexes", () => {
  const runtime = realm();
  const first: ListSelection[] = [];
  const second: ListSelection[] = [];
  runtime.render("pair", {
    data: ["a", "b"],
    recordFirst: (value: ListSelection) => first.push(value),
    recordSecond: (value: ListSelection) => second.push(value),
  });
  const lists = opsOf(runtime.batches[0], "list_rows").map((op) => op.id);
  expect(lists).toHaveLength(2);
  for (const node of lists)
    runtime.event({
      node,
      kind: "selection_change",
      priority: "discrete",
      revision: 1,
      rows_revision: 1,
      ranges: [{ start: 0, count: 1 }],
      anchor: 0,
      cursor: 0,
      sync: false,
    });
  expect(first[0]?.has("a")).toBe(true);
  expect(first[0]?.has("b")).toBe(false);
  expect(second[0]?.has("a")).toBe(false);
  expect(second[0]?.has("b")).toBe(true);
});

test("a list invalidates controlled key resolution when its extractor changes", () => {
  const runtime = realm();
  const data = ["a", "b"];
  const selection = ["a"];
  runtime.render("list", { data, selectionMode: "multiple", selection });
  runtime.snapshot(1, 1, [{ start: 0, count: 1 }], true);
  runtime.render("list", {
    data,
    selectionMode: "multiple",
    selection,
    keyExtractor: (item: string) => (item === "a" ? "b" : "a"),
  });
  expect(
    opsOf(runtime.batches.at(-1), "set_list_selection")[0]?.ranges,
  ).toEqual([{ start: 1, count: 1 }]);
});
