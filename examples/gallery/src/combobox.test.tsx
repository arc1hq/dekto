import { expect, test } from "vitest";
import type { Batch, Event, Op } from "../../../packages/tansy/src/protocol.js";
import { compileGallery, createGalleryRealm } from "./gallery.test-helper.js";

const script = await compileGallery();

function realm(now: () => number = () => 0) {
  const realm = createGalleryRealm(script, { now });
  return { batches: realm.batches, caught: realm.caught, event: realm.event };
}

function opsOf<K extends Op["op"]>(
  batch: Batch | undefined,
  kind: K,
): Extract<Op, { op: K }>[] {
  return (batch?.ops ?? []).filter(
    (op): op is Extract<Op, { op: K }> => op.op === kind,
  );
}

const NONE = {
  control: false,
  alt: false,
  shift: false,
  platform: false,
  function: false,
};

function creates(runtime: ReturnType<typeof realm>) {
  return runtime.batches.flatMap((batch) => opsOf(batch, "create"));
}

function field(runtime: ReturnType<typeof realm>, label: string): number {
  const found = creates(runtime).find(
    (op) => op.kind.text_input?.accessibility?.label === label,
  );
  if (!found) throw new Error(`Missing ${label} field`);
  return found.id;
}

/** The popup list created in the latest batch. */
function popupList(runtime: ReturnType<typeof realm>) {
  const list = opsOf(runtime.batches.at(-1), "create").find(
    (op) => op.kind.view?.list?.selection !== undefined,
  );
  if (!list) throw new Error("Missing popup list");
  return list;
}

function typed(node: number, text: string, revision: number): Event {
  return {
    node,
    kind: "change_text",
    priority: "discrete",
    text,
    revision,
    selection: { anchor: text.length, head: text.length },
    composing: null,
    sync: false,
  };
}

test("ComboBox card: Down opens the fruit popup and a click commits", () => {
  const runtime = realm();
  expect(JSON.stringify(runtime.batches[0])).toContain("41 · ComboBox");
  const fruit = field(runtime, "Fruit");
  runtime.event({ node: fruit, kind: "focus", priority: "discrete" });
  const before = runtime.batches.length;
  runtime.event({
    node: fruit,
    kind: "key_down",
    priority: "discrete",
    key: "down",
    modifiers: NONE,
    repeat: false,
  });
  expect(runtime.batches).toHaveLength(before + 1);
  const list = popupList(runtime);
  expect(list.kind.view?.focusable).toBeUndefined();
  const rows = opsOf(runtime.batches.at(-1), "append").filter(
    (op) => op.parent === list.id,
  );
  expect(rows).toHaveLength(10);
  const row = rows[1];
  if (!row) throw new Error("Missing row");
  runtime.event({
    node: list.id,
    kind: "row_action",
    priority: "discrete",
    row: row.child,
    index: 1,
  });
  expect(runtime.batches).toHaveLength(before + 2);
  const commit = runtime.batches.at(-1);
  expect(opsOf(commit, "set_input_state")).toEqual([
    {
      op: "set_input_state",
      id: fruit,
      expected_revision: 0,
      text: "Apricot",
      selection: { anchor: 0, head: 7 },
    },
  ]);
  expect(opsOf(commit, "destroy")).toHaveLength(1);
  expect(JSON.stringify(commit)).toContain("Fruit: selected Apricot");
  expect(runtime.caught).toEqual([]);
});

test("ComboBox card: the 1,000-entry catalogue filters in one batch per keystroke", () => {
  const runtime = realm();
  const catalogue = field(runtime, "Catalogue");
  runtime.event({ node: catalogue, kind: "focus", priority: "discrete" });
  let revision = 0;
  const added: number[] = [];
  for (const text of ["r", "re", "red", "red ", "red b"]) {
    const before = runtime.batches.length;
    runtime.event(typed(catalogue, text, ++revision));
    added.push(runtime.batches.length - before);
  }
  // "red " matches the same 40 entries as "red": nothing changes, nothing is sent.
  expect(added).toEqual([1, 1, 1, 0, 1]);
  // The first edit opened the popup (openOnType) with a windowed list of the
  // matches, capped at 200 of the 1,000 entries.
  const opened = runtime.batches.at(-4);
  const list = opsOf(opened, "create").find(
    (op) => op.kind.view?.list?.windowed === true,
  );
  if (!list) throw new Error("Missing windowed popup list");
  expect(opsOf(opened, "list_rows")[0]?.count).toBe(200);
  // An empty query already shows the first 200, so the count text is unchanged.
  expect(JSON.stringify(runtime.batches[0])).toContain(
    "Catalogue: 200 matches",
  );
  // "red b": Red badge, banner, basket, beacon, bell, bottle, bucket, button.
  const last = runtime.batches.at(-1);
  expect(opsOf(last, "list_rows").at(-1)?.count).toBe(8);
  expect(JSON.stringify(last)).toContain("Catalogue: 8 matches");
  expect(runtime.caught).toEqual([]);
});

test("ComboBox card: the completes-off field keeps typed text and commits its own status", () => {
  const runtime = realm();
  const plain = field(runtime, "Fruit, no completion");
  expect(plain).not.toBe(field(runtime, "Fruit"));
  runtime.event({ node: plain, kind: "focus", priority: "discrete" });
  const before = runtime.batches.length;
  // "B" stays "B": no completion request, and the popup stays closed.
  runtime.event(typed(plain, "B", 1));
  expect(runtime.batches).toHaveLength(before);
  runtime.event({ node: plain, kind: "submit", priority: "discrete" });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "No completion: submitted B",
  );
  // The completing field next to it completes the same keystroke.
  const fruit = field(runtime, "Fruit");
  runtime.event({ node: fruit, kind: "focus", priority: "discrete" });
  runtime.event(typed(fruit, "B", 1));
  expect(opsOf(runtime.batches.at(-1), "set_input_state")).toMatchObject([
    { id: fruit, text: "Banana" },
  ]);
  expect(runtime.caught).toEqual([]);
});
