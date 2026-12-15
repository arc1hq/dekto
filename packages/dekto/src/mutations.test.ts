import { expect, test } from "vitest";
import { dispatchAtPriority } from "./events.js";
import { fatalMessage } from "./fatal.js";
import type { Host } from "./host.js";
import { createHostConfig } from "./host-config.js";
import { createEmitter } from "./op-emitter.js";
import type { Batch, Op } from "./protocol.js";
import { MAX_TEXT_BYTES, PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema, reasonSchema } from "./protocol.schema.js";
import { startupEnvironment } from "./realm.test-helper.js";
import { link, makeElement, makeRaw, type RootNode } from "./shadow-tree.js";
import { normalizeStyle, StyleSheet } from "./style.js";

function harness() {
  const batches: Batch[] = [];
  const host: Host = {
    startup: {
      environment: startupEnvironment(),
      version: PROTOCOL_VERSION,
      roots: [0],
      fonts: [],
    },
    acknowledge() {},
    caught() {},
    listen() {},
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(batch);
    },
  };
  const emitter = createEmitter(
    host,
    (error) => {
      throw error;
    },
    () => false,
  );
  const root: RootNode = { type: "Root", id: 0, first: null, last: null };
  return { batches, emitter, root };
}
test("mutation hooks never scan existing siblings on append, insert, move, hide or remove", () => {
  const { emitter, root, batches } = harness();
  const parent = makeElement("View", {});
  const children = Array.from({ length: 1000 }, () => makeElement("Text", {}));
  for (const child of children) link(parent, child);
  emitter.place(root, parent);
  emitter.flush();
  const first = children[0];
  const last = children.at(-1);
  if (!first || !last) throw Error("Missing children");
  let reads = 0;
  for (const child of children) {
    let next = child.next;
    let previous = child.previous;
    Object.defineProperties(child, {
      next: {
        get() {
          reads++;
          return next;
        },
        set(value) {
          next = value;
        },
      },
      previous: {
        get() {
          reads++;
          return previous;
        },
        set(value) {
          previous = value;
        },
      },
    });
  }
  const extra = makeElement("Text", {});
  emitter.place(parent, extra);
  emitter.flush();
  emitter.place(parent, extra, first);
  emitter.flush();
  emitter.visibility(parent, true);
  emitter.flush();
  emitter.remove(parent, last);
  emitter.flush();
  expect(reads).toBeLessThan(20);
  expect(batches.slice(1).map((batch) => batch.ops.length)).toEqual([
    2, 2, 1, 2,
  ]);
});
test("raw text hides without detaching and restores updates received while hidden", () => {
  const { emitter, root, batches } = harness();
  const parent = makeElement("Text", {});
  const raw = makeRaw("old");
  link(parent, raw);
  emitter.place(root, parent);
  emitter.flush();
  emitter.visibility(raw, true);
  emitter.flush();
  emitter.updateText(raw, "latest");
  emitter.flush();
  expect(batches).toHaveLength(2);
  emitter.visibility(raw, false);
  emitter.flush();
  expect(batches.slice(1).map((batch) => batch.ops)).toEqual([
    [{ op: "text", id: raw.id, text: "" }],
    [{ op: "text", id: raw.id, text: "latest" }],
  ]);
});
/** The ops that one raw text sends as it goes through `values`, after its creation. */
function textOps(...values: [string, ...string[]]): Op[] {
  const { emitter, root, batches } = harness();
  const parent = makeElement("Text", {});
  const raw = makeRaw(values[0]);
  link(parent, raw);
  emitter.place(root, parent);
  emitter.flush();
  for (const value of values.slice(1)) {
    emitter.updateText(raw, value);
    emitter.flush();
  }
  return batches.slice(1).flatMap((batch) => batch.ops);
}
test("raw text that grows at its end sends the new piece, and any other change the whole", () => {
  const id = 65537;
  expect(textOps("a", "ab", "abcd")).toEqual([
    { op: "append_text", id, text: "b" },
    { op: "append_text", id, text: "cd" },
  ]);
  expect(textOps("", "a")).toEqual([{ op: "text", id, text: "a" }]);
  // Shorter, changed before its end, and grown at its start.
  expect(textOps("abc", "ab", "xbc", "axbc")).toEqual([
    { op: "text", id, text: "ab" },
    { op: "text", id, text: "xbc" },
    { op: "text", id, text: "axbc" },
  ]);
});
test("a surrogate pair cut between two strings comes out whole", () => {
  const id = 65537;
  const [high, low] = ["\ud83d", "\ude00"];
  // The half is held as U+FFFD, which the whole pair does not begin with.
  expect(textOps("a", `a${high}`, `a${high}${low}`, `a${high}${low}b`)).toEqual(
    [
      { op: "append_text", id, text: "\ufffd" },
      { op: "text", id, text: "a😀" },
      { op: "append_text", id, text: "b" },
    ],
  );
  // Two emoji that share their high half are no prefix of each other.
  expect(textOps("a😀", "a😁")).toEqual([{ op: "text", id, text: "a😁" }]);
  // A half that stays a half is held, so only what follows it travels.
  expect(textOps("a", `a${high}`, `a${high}b`)).toEqual([
    { op: "append_text", id, text: "\ufffd" },
    { op: "append_text", id, text: "b" },
  ]);
});
test("text that grows twice before a flush sends both pieces in order", () => {
  const { emitter, root, batches } = harness();
  const parent = makeElement("Text", {});
  const raw = makeRaw("a");
  link(parent, raw);
  emitter.place(root, parent);
  emitter.flush();
  emitter.updateText(raw, "ab");
  emitter.updateText(raw, "abc");
  emitter.flush();
  expect(batches[1]?.ops).toEqual([
    { op: "append_text", id: raw.id, text: "b" },
    { op: "append_text", id: raw.id, text: "c" },
  ]);
});
test("text that grew while hidden is sent whole when it shows, and grows by pieces after", () => {
  const { emitter, root, batches } = harness();
  const parent = makeElement("Text", {});
  const raw = makeRaw("a");
  link(parent, raw);
  emitter.place(root, parent);
  emitter.visibility(raw, true);
  emitter.flush();
  emitter.updateText(raw, "ab");
  emitter.visibility(raw, false);
  emitter.updateText(raw, "abc");
  emitter.flush();
  expect(batches[1]?.ops).toEqual([
    { op: "text", id: raw.id, text: "ab" },
    { op: "append_text", id: raw.id, text: "c" },
  ]);
});
test("text that grows over the cap throws, sends nothing and leaves what is held", () => {
  const { emitter, root, batches } = harness();
  const parent = makeElement("Text", {});
  const nearly = "x".repeat(MAX_TEXT_BYTES - 1);
  const raw = makeRaw(nearly);
  link(parent, raw);
  emitter.place(root, parent);
  emitter.flush();
  // The piece is two bytes, and the text it makes is one too long.
  expect(() => emitter.updateText(raw, `${nearly}é`)).toThrow(
    `Text exceeds ${MAX_TEXT_BYTES} UTF-8 bytes`,
  );
  emitter.flush();
  expect(batches).toHaveLength(1);
  emitter.updateText(raw, `${nearly}y`);
  emitter.flush();
  expect(batches[1]?.ops).toEqual([
    { op: "append_text", id: raw.id, text: "y" },
  ]);
});
test("public instances expose no mutable renderer state, and leave none on the node", () => {
  const { emitter, root } = harness();
  const instance = makeElement("View", { focusable: true, autoFocus: true });
  const plain = makeElement("View", {});
  emitter.place(root, instance);
  emitter.place(root, plain);
  const { getPublicInstance } = createHostConfig(emitter, { current: 0 });
  const handle = getPublicInstance(instance);
  expect(getPublicInstance(instance)).toBe(handle);
  // Callers get closures only: nothing of the instance, its ID or its props.
  expect(
    Object.values(handle).every((value) => typeof value === "function"),
  ).toBe(true);
  if (!("focus" in handle)) throw new Error("a View's handle is no ViewHandle");
  handle.focus();
  emitter.flush();
  // An element without a ref pays nothing, so one with a ref keeps its state elsewhere too.
  expect(Object.keys(instance)).toEqual(Object.keys(plain));
});
test.each(["discrete", "continuous", "default"] as const)(
  "%s input restores priority and only discrete flushes",
  (kind) => {
    const priority = { current: 123 };
    let flushes = 0;
    let observed = 0;
    dispatchAtPriority(
      kind,
      priority,
      () => {
        observed = priority.current;
      },
      (callback) => {
        flushes++;
        callback();
      },
    );
    expect(observed).not.toBe(123);
    expect(priority.current).toBe(123);
    expect(flushes).toBe(kind === "discrete" ? 1 : 0);
  },
);
test("registered styles reuse identity by component and reject development mutation", () => {
  const styles = StyleSheet.create({ box: { gap: 2 } });
  expect(() => {
    styles.box.gap = 3;
  }).toThrow();
  const view = normalizeStyle(styles.box, "View");
  expect(normalizeStyle(styles.box, "View")).toBe(view);
  expect(normalizeStyle(styles.box, "Text")).not.toBe(view);
});
test.each([
  "gap",
  "padding",
  "margin",
  "borderRadius",
  "borderWidth",
  "fontSize",
  "lineHeight",
  "flex",
  "flexGrow",
  "flexShrink",
  "width",
])("%s enforces v4 numeric magnitude", (key) => {
  expect(() => normalizeStyle({ [key]: 16777217 }, "Text")).toThrow(
    `Text style.${key}: invalid value 16777217`,
  );
});
test("percentage and signed edge bounds retain the source key and value", () => {
  expect(() => normalizeStyle({ width: "16777217%" }, "View")).toThrow(
    "View style.width",
  );
  expect(() => normalizeStyle({ margin: -16777217 }, "View")).toThrow(
    "View style.margin: invalid value -16777217",
  );
  expect(
    normalizeStyle({ margin: -16777216, width: 16777216 }, "View").margin,
  ).toEqual([-16777216, -16777216, -16777216, -16777216]);
  expect(
    batchSchema.safeParse({
      version: PROTOCOL_VERSION,
      ops: [
        {
          op: "create",
          id: 65536,
          kind: { view: { style: { gap: 16777217 } } },
        },
      ],
    }).success,
  ).toBe(false);
  expect(
    reasonSchema.safeParse({
      code: "limit",
      resource: "depth",
      limit: 4,
      value: 5,
    }).success,
  ).toBe(true);
});
test("fatal diagnostics explain decode paths, version rebuilds and tree depth", () => {
  expect(
    fatalMessage({
      kind: "decode",
      message: "ops[2].props.style.gap: out of range",
    }),
  ).toContain("ops[2].props.style.gap");
  expect(fatalMessage({ kind: "version", expected: 4, actual: 3 })).toContain(
    "Rebuild",
  );
  expect(
    fatalMessage({
      kind: "apply",
      error: {
        level: "op",
        op: 2,
        reason: { code: "limit", resource: "depth", limit: 10, value: 11 },
      },
    }),
  ).toContain("tree is nested deeper");
});

test("edge and flex overrides survive reversed key order and invalid overwritten array entries", () => {
  expect(normalizeStyle([{ gap: -1 }, { gap: 2 }], "View")).toEqual({ gap: 2 });
  expect(
    normalizeStyle(
      { flexGrow: 3, flexBasis: "auto", flexShrink: 4, flex: 2 },
      "View",
    ),
  ).toEqual({ grow: 3, shrink: 4, basis: "auto" });
  expect(() =>
    normalizeStyle(
      StyleSheet.create({ label: { color: "#fff" } }).label,
      "View",
    ),
  ).toThrow("View style.color");
});

test("indicator host emits one create and one patch per changed commit", () => {
  const { emitter, root, batches } = harness();
  const indicator = makeElement("ActivityIndicator", {});
  emitter.place(root, indicator);
  emitter.flush();
  expect(batches[0]?.ops).toEqual([
    { op: "create", id: 65536, kind: { activity_indicator: {} } },
    { op: "append", parent: 0, child: 65536 },
  ]);
  emitter.update(
    indicator,
    "ActivityIndicator",
    {},
    { animating: false, style: { color: "#010203" } },
  );
  emitter.flush();
  expect(batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        animating: { set: false },
        style: { set: { color: [1, 2, 3, 255] } },
      },
    },
  ]);
  emitter.update(indicator, "ActivityIndicator", indicator.props, {
    animating: false,
    style: { color: "#010203" },
  });
  emitter.flush();
  expect(batches).toHaveLength(2);
  emitter.update(indicator, "ActivityIndicator", indicator.props, {});
  emitter.flush();
  expect(batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { animating: "reset", style: "reset" } },
  ]);
});

test("indicator host rejects container props on creation and updates", () => {
  const { emitter, root } = harness();
  const config = createHostConfig(emitter, { current: 0 });
  for (const props of [
    { scroll: "none" as const },
    { list: { axis: "vertical" as const, item_extent: 20 } },
    { children: "bad" },
  ])
    expect(() =>
      config.createInstance("ActivityIndicator", props, root, "View"),
    ).toThrow("ActivityIndicator");
  const indicator = makeElement("ActivityIndicator", {});
  emitter.place(root, indicator);
  emitter.flush();
  expect(() =>
    emitter.update(indicator, "ActivityIndicator", {}, { scroll: "none" }),
  ).toThrow("ActivityIndicator");
});

test("a throw while creating leaves the node without an ID, so removing it destroys nothing", () => {
  const { emitter, root, batches } = harness();
  const parent = makeElement("View", {});
  emitter.place(root, parent);
  emitter.flush();
  // createInstance refuses this at render; built directly, it reaches create.
  const bad = makeElement("View", {
    focusGroup: JSON.parse('{"orientation":"diagonal"}'),
  });
  expect(() => emitter.place(parent, bad)).toThrow(
    "Invalid focusGroup declaration",
  );
  expect(bad.id).toBeNull();
  emitter.remove(parent, bad);
  emitter.flush();
  expect(batches.slice(1).flatMap(({ ops }) => ops)).toEqual([]);
});

test("indicator host context accepts Root/View parents and rejects children", () => {
  const { emitter, root } = harness();
  const config = createHostConfig(emitter, { current: 0 });
  for (const parent of ["Root", "View"]) {
    expect(
      config.createInstance("ActivityIndicator", {}, root, parent).type,
    ).toBe("ActivityIndicator");
  }
  expect(() =>
    config.createInstance("ActivityIndicator", {}, root, "Text"),
  ).toThrow("Text cannot contain View");
  for (const child of [
    "View",
    "Text",
    "TextInput",
    "Image",
    "ActivityIndicator",
  ]) {
    expect(() =>
      config.createInstance(child, {}, root, "ActivityIndicator"),
    ).toThrow("ActivityIndicator cannot contain children");
  }
  expect(() =>
    config.createTextInstance("bad", root, "ActivityIndicator"),
  ).toThrow("cannot contain raw text");
});

test("list rows coalesce per commit, ignore unchanged declarations, and reset on mode patches", () => {
  const { emitter, root, batches } = harness();
  const list = { axis: "vertical", item_extent: 40 } as const;
  const rows = {
    count: 1,
    revision: 1,
    runs: [{ start: 0, count: 1 }],
    splices: [{ at: 0, remove: 0, insert: 1 }],
  };
  const parent = makeElement("View", { list });
  link(parent, makeElement("View", {}));
  emitter.place(root, parent);
  emitter.flush();
  const windowedProps = { list: { ...list, windowed: true as const }, rows };
  emitter.update(parent, "View", parent.props, windowedProps);
  emitter.update(parent, "View", parent.props, {
    ...windowedProps,
    rows: { ...rows, runs: [...rows.runs] },
  });
  emitter.flush();
  expect(batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { list: { set: { ...list, windowed: true } } },
    },
    {
      op: "list_rows",
      id: 65536,
      revision: 1,
      count: 1,
      mounted: rows.runs,
      splices: rows.splices,
    },
  ]);
  emitter.update(parent, "View", parent.props, windowedProps);
  emitter.flush();
  expect(batches).toHaveLength(2);
  emitter.update(parent, "View", parent.props, { list });
  emitter.flush();
  expect(batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { list: { set: list } } },
  ]);
  emitter.update(parent, "View", parent.props, windowedProps);
  emitter.flush();
  expect(batches[3]?.ops.at(-1)).toEqual({
    op: "list_rows",
    id: 65536,
    revision: 1,
    count: 1,
    mounted: rows.runs,
    splices: rows.splices,
  });
});

test("a destroyed windowed list cannot leave a pending rows declaration", () => {
  const { emitter, root, batches } = harness();
  const parent = makeElement("View", {
    list: { axis: "vertical", item_extent: 40, windowed: true },
    rows: { count: 0, revision: 0, runs: [], splices: [] },
  });
  emitter.place(root, parent);
  emitter.remove(root, parent);
  emitter.flush();
  expect(batches[0]?.ops.some((op) => op.op === "list_rows")).toBe(false);
});

test("list metadata equality suppresses equivalent tables, replaces and removes tables", () => {
  const { emitter, root, batches } = harness();
  const list = {
    axis: "vertical",
    item_extent: 20,
    row_metadata: [{ index: 0, kind: "header", sticky: true }],
  } as const;
  const initial = { list: { ...list, row_metadata: [...list.row_metadata] } };
  const parent = makeElement("View", initial);
  emitter.place(root, parent);
  emitter.flush();
  const equivalent = {
    list: { ...list, row_metadata: [...list.row_metadata] },
  };
  emitter.update(parent, "View", parent.props, equivalent);
  emitter.flush();
  expect(batches).toHaveLength(1);
  const changed = {
    list: { ...list, row_metadata: [{ index: 1, kind: "header" as const }] },
  };
  emitter.update(parent, "View", parent.props, changed);
  emitter.flush();
  expect(batches[1]?.ops).toEqual([
    { op: "patch", id: 65536, props: { list: { set: changed.list } } },
  ]);
  const empty = { list: { ...list, row_metadata: [] } };
  emitter.update(parent, "View", parent.props, empty);
  emitter.flush();
  expect(batches).toHaveLength(3);
  emitter.update(parent, "View", parent.props, {
    list: { axis: "vertical", item_extent: 20 },
  });
  emitter.flush();
  expect(batches).toHaveLength(3);
});

test("live identities use string buckets and retire descendants without reusing IDs", () => {
  const { emitter, root } = harness();
  const parent = makeElement("View", {});
  const child = makeRaw("child");
  link(parent, child);
  const storedKeys: unknown[] = [];
  const originalSet = Map.prototype.set;
  // Observe only the synchronous emitter mutation, before host validation runs.
  Map.prototype.set = function (key, value) {
    storedKeys.push(key);
    return originalSet.call(this, key, value);
  };
  try {
    emitter.place(root, parent);
  } finally {
    Map.prototype.set = originalSet;
  }
  expect(parent.id).toBe(65536);
  expect(child.id).toBe(65537);
  expect(storedKeys).toEqual(["65536", "65537"]);
  expect(emitter.live.get(65536)).toBe(parent);
  expect(emitter.live.get(65537)).toBe(child);
  expect(emitter.live.has(0)).toBe(false);
  expect(emitter.live.has(-0)).toBe(false);
  expect(emitter.live.has(Number.MAX_SAFE_INTEGER)).toBe(false);
  expect([...emitter.live.values()]).toEqual([parent, child]);
  emitter.remove(root, parent);
  expect(emitter.live.get(65536)).toBeUndefined();
  expect(emitter.live.has(65537)).toBe(false);
  expect([...emitter.live.values()]).toEqual([]);
  const replacement = makeElement("View", {});
  emitter.place(root, replacement);
  expect(replacement.id).toBe(65538);
  expect(emitter.live.get(65538)).toBe(replacement);
  expect(emitter.live.get(65536)).toBeUndefined();
});

test("equal sheet declarations emit nothing; open and variant changes patch", () => {
  const { emitter, root, batches } = harness();
  const panel = makeElement("View", { layer: { sheet: {} } });
  emitter.place(root, panel);
  emitter.flush();
  for (const layer of [{ sheet: {} }, { sheet: { open: true } }]) {
    emitter.update(panel, "View", panel.props, { layer });
    emitter.flush();
    expect(batches).toHaveLength(1);
  }
  emitter.update(panel, "View", panel.props, {
    layer: { sheet: { open: false } },
  });
  emitter.flush();
  expect(batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { layer: { set: { sheet: { open: false } } } },
    },
  ]);
  emitter.update(panel, "View", panel.props, {
    layer: { sheet: { open: false } },
  });
  emitter.flush();
  expect(batches).toHaveLength(2);
  emitter.update(panel, "View", panel.props, {
    layer: { modal: { open: false } },
  });
  emitter.flush();
  emitter.update(panel, "View", panel.props, {
    layer: { sheet: { open: false } },
  });
  emitter.flush();
  expect(batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { layer: { set: { modal: { open: false } } } },
    },
  ]);
  expect(batches[3]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { layer: { set: { sheet: { open: false } } } },
    },
  ]);
});
