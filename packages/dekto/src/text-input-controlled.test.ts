import { expect, test } from "vitest";
import {
  rendererRealm as realm,
  rendererScenario as scenario,
  rendererScript as script,
} from "./renderer.test-helper.js";

// Controlled TextInput through the renderer test app (renderer.test-helper.ts): what
// a parent that accepts, rejects or transforms each edit sends, and typing races.

// Controlled TextInput. `Controlled` renders View(65536) > [TextInput(65537),
// Text(65538) > Raw(65539) showing "=" and the parent's value].
const CONTROLLED = 65537;
function controlledSnapshot(
  runtime: ReturnType<typeof realm>,
  text: string,
  revision: number,
  sync: boolean,
  composing: { start: number; end: number } | null = null,
  selection = { anchor: text.length, head: text.length },
) {
  runtime.event({
    node: CONTROLLED,
    kind: "change_text",
    priority: "discrete",
    text,
    revision,
    selection,
    composing,
    sync,
  });
}
/** A request whose selection defaults to a caret at the end of `text`. */
function request(
  expected: number,
  text: string,
  selection = { anchor: text.length, head: text.length },
) {
  return {
    op: "set_input_state",
    id: CONTROLLED,
    expected_revision: expected,
    text,
    selection,
  };
}
const caret = (offset: number) => ({ anchor: offset, head: offset });
/** The batches committed since `start`, as op lists. */
function since(runtime: ReturnType<typeof realm>, start: number) {
  return runtime.batches.slice(start).map((batch) => batch.ops);
}

// Every batch here is also applied by the Rust golden runner to a tree that sees no
// native typing, so only acknowledged revisions appear; typing races are tested below.
scenario("text-input-controlled", (runtime) => {
  const changes: unknown[] = [];
  const record = (text: string, revision: number) =>
    changes.push([text, revision]);
  runtime.api.controlled("accept", "hey", { defaultValue: "ignored" }, record);
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.batches[0]?.ops[1]).toEqual({
    op: "create",
    id: CONTROLLED,
    kind: {
      text_input: {
        focusable: true,
        frame: true,
        value: "hey",
        change_text: true,
      },
    },
  });
  expect(runtime.warnings).toHaveLength(1);
  runtime.api.setParentValue("hello");
  runtime.drain();
  expect(since(runtime, 1)).toEqual([
    [request(0, "hello"), { op: "text", id: 65539, text: "=hello" }],
  ]);
  // The acknowledgement updates bookkeeping only: no handler, no request, no batch.
  controlledSnapshot(runtime, "hello", 1, true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  // A value equal to the native text, and an unchanged re-render, send nothing.
  runtime.api.controlled("accept", "hey", {}, record);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  // Lowering the limit: the request goes first, while the old limit still holds.
  runtime.api.controlled("accept", "hey", { maxLength: 2 }, record);
  runtime.api.setParentValue("ok");
  runtime.drain();
  expect(since(runtime, 2)).toEqual([
    [
      request(1, "ok"),
      { op: "patch", id: CONTROLLED, props: { max_length_utf16: { set: 2 } } },
      { op: "text", id: 65539, text: "=ok" },
    ],
  ]);
  controlledSnapshot(runtime, "ok", 2, true);
  // Raising it: the patch goes first, so the longer value fits.
  runtime.api.controlled("accept", "hey", { maxLength: 10 }, record);
  runtime.api.setParentValue("longer");
  runtime.drain();
  expect(since(runtime, 3)).toEqual([
    [
      { op: "patch", id: CONTROLLED, props: { max_length_utf16: { set: 10 } } },
      request(2, "longer"),
      { op: "text", id: 65539, text: "=longer" },
    ],
  ]);
  controlledSnapshot(runtime, "longer", 3, true);
  runtime.api.unmount();
  runtime.drain();
  expect(changes).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

function mountControlled(
  policy: "accept" | "reject" | "upper" | "filter" | "none",
  initial = "",
) {
  const runtime = realm(script);
  const changes: [string, number][] = [];
  runtime.api.controlled(policy, initial, {}, (text, revision) =>
    changes.push([text, revision]),
  );
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  return { runtime, changes };
}

test("a controlled input whose parent accepts each keystroke sends no requests", () => {
  const { runtime, changes } = mountControlled("accept");
  controlledSnapshot(runtime, "a", 1, false);
  controlledSnapshot(runtime, "ab", 2, false);
  // Delivery commits synchronously; the only ops mirror the value in the Text.
  expect(since(runtime, 1)).toEqual([
    [{ op: "append_text", id: 65539, text: "a" }],
    [{ op: "append_text", id: 65539, text: "b" }],
  ]);
  expect(changes).toEqual([
    ["a", 1],
    ["ab", 2],
  ]);
  expect(runtime.errors).toEqual([]);
});

test.each(["reject", "none"] as const)(
  "a controlled input whose parent ignores typing (%s) reasserts its value against the latest revision",
  (policy) => {
    const { runtime, changes } = mountControlled(policy, "keep");
    controlledSnapshot(runtime, "keepx", 1, false);
    expect(since(runtime, 1)).toEqual([[request(1, "keep")]]);
    // Native typed again before the request applied; that edit reaches JS first.
    controlledSnapshot(runtime, "keepxy", 2, false);
    expect(since(runtime, 2)).toEqual([[request(2, "keep")]]);
    // The stale request's resync names a revision already requested against.
    controlledSnapshot(runtime, "keepxy", 2, true);
    // The acknowledgement matches the value: the loop ends.
    controlledSnapshot(runtime, "keep", 3, true);
    runtime.drain();
    expect(runtime.batches).toHaveLength(3);
    expect(changes).toEqual(
      policy === "reject"
        ? [
            ["keepx", 1],
            ["keepxy", 2],
          ]
        : [],
    );
    expect(runtime.errors).toEqual([]);
  },
);

test("a parent that transforms the text gets one request per edit and no feedback", () => {
  const { runtime, changes } = mountControlled("upper");
  controlledSnapshot(runtime, "a", 1, false);
  // One commit carries the mirrored Text and the request: one batch.
  expect(since(runtime, 1)).toEqual([
    [request(1, "A"), { op: "append_text", id: 65539, text: "A" }],
  ]);
  for (let delivery = 0; delivery < 3; delivery++)
    controlledSnapshot(runtime, "A", 2, true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  controlledSnapshot(runtime, "Ab", 3, false);
  expect(since(runtime, 2)).toEqual([
    [request(3, "AB"), { op: "append_text", id: 65539, text: "B" }],
  ]);
  expect(changes).toEqual([
    ["a", 1],
    ["Ab", 3],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("an uppercase transform typed mid-text keeps the caret where the user typed", () => {
  const { runtime } = mountControlled("upper", "ABCD");
  // The user typed "x" between "B" and "C"; the caret follows it, at 3 of 5.
  controlledSnapshot(runtime, "ABxCD", 1, false, null, caret(3));
  expect(since(runtime, 1)).toEqual([
    [request(1, "ABXCD", caret(3)), { op: "text", id: 65539, text: "=ABXCD" }],
  ]);
  // A backward selection keeps its direction.
  controlledSnapshot(runtime, "ABXCD", 2, true, null, caret(3));
  controlledSnapshot(runtime, "AbXCD", 3, false, null, { anchor: 4, head: 1 });
  // The parent's value is unchanged, so the request is the commit's only op.
  expect(since(runtime, 2)).toEqual([
    [request(3, "ABXCD", { anchor: 4, head: 1 })],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("a filter transform maps the caret before the preserved suffix", () => {
  const { runtime } = mountControlled("filter", "ab");
  // Digits pasted between "a" and "b" leave the caret at 5 of 6, before "b".
  controlledSnapshot(runtime, "a1234b", 1, false, null, caret(5));
  expect(since(runtime, 1)).toEqual([[request(1, "ab", caret(1))]]);
  controlledSnapshot(runtime, "ab", 2, true, null, caret(1));
  // A caret at the end of the native text stays at the end of the request.
  controlledSnapshot(runtime, "ab1", 3, false, null, caret(3));
  expect(since(runtime, 2)).toEqual([[request(3, "ab", caret(2))]]);
  expect(runtime.errors).toEqual([]);
});

test("a mapped selection never splits a surrogate pair", () => {
  const { runtime } = mountControlled("filter", "😀");
  // Native "1😀" (3 UTF-16 units), selected backward from the end to after "1".
  controlledSnapshot(runtime, "1😀", 1, false, null, { anchor: 3, head: 1 });
  // The suffix keeps both endpoints at the same distance from its end.
  expect(since(runtime, 1)).toEqual([
    [request(1, "😀", { anchor: 2, head: 0 })],
  ]);
  expect(runtime.errors).toEqual([]);
});

test.each([
  {
    name: "rejected middle insertion",
    value: "abcd",
    native: "abxcd",
    selection: caret(3),
    mapped: caret(2),
  },
  {
    name: "rejected middle deletion",
    value: "abcd",
    native: "acd",
    selection: caret(1),
    mapped: caret(2),
  },
  {
    name: "range spanning the changed middle",
    value: "abXYcd",
    native: "abzcd",
    selection: { anchor: 1, head: 4 },
    mapped: { anchor: 1, head: 5 },
  },
  {
    name: "backward range spanning the changed middle",
    value: "abXYcd",
    native: "abzcd",
    selection: { anchor: 4, head: 1 },
    mapped: { anchor: 5, head: 1 },
  },
  {
    name: "surrogate pairs in the prefix and suffix",
    value: "😀ab😀",
    native: "😀axb😀",
    selection: { anchor: 2, head: 4 },
    mapped: { anchor: 2, head: 3 },
  },
  {
    name: "surrogate pair in the replaced middle",
    value: "a😀b",
    native: "axyb",
    selection: caret(2),
    mapped: caret(3),
  },
  {
    name: "shared low surrogate requires boundary fix-up",
    value: "😀x",
    native: "\u{1fa00}x",
    selection: caret(0),
    mapped: caret(0),
  },
  {
    name: "shared high surrogate keeps the new middle whole",
    value: "😁x",
    native: "😀yx",
    selection: caret(2),
    mapped: caret(2),
  },
  {
    name: "non-overlapping prefix and suffix in repeated text",
    value: "aaa",
    native: "aaaa",
    selection: caret(3),
    mapped: caret(3),
  },
])(
  "controlled caret mapping: $name",
  ({ value, native, selection, mapped }) => {
    const { runtime } = mountControlled("reject", value);
    controlledSnapshot(runtime, native, 1, false, null, selection);
    expect(since(runtime, 1)).toEqual([[request(1, value, mapped)]]);
    expect(runtime.errors).toEqual([]);
  },
);

test.each([
  { initial: "abcd", selection: caret(2), value: "WXYZ" },
  { initial: "abcd", selection: caret(0), value: "WXYZ" },
  { initial: "", selection: caret(0), value: "hello" },
])(
  "programmatic replacement maps $initial to $value at the new end",
  ({ initial, selection, value }) => {
    const { runtime } = mountControlled("accept", initial);
    controlledSnapshot(runtime, initial, 1, true, null, selection);
    runtime.api.setParentValue(value);
    runtime.drain();
    expect(since(runtime, 1)).toEqual([
      [
        request(1, value),
        // After "=" alone, the whole value is what was added.
        initial
          ? { op: "text", id: 65539, text: `=${value}` }
          : { op: "append_text", id: 65539, text: value },
      ],
    ]);
    expect(runtime.errors).toEqual([]);
  },
);

test("a resync of an unseen revision reasserts once without calling onChangeText", () => {
  const { runtime, changes } = mountControlled("reject");
  controlledSnapshot(runtime, "a", 1, false);
  expect(since(runtime, 1)).toEqual([[request(1, "")]]);
  // Request 1 was stale; the resync carries revision 2, which JS had not seen.
  controlledSnapshot(runtime, "ab", 2, true);
  expect(since(runtime, 2)).toEqual([[request(2, "")]]);
  expect(changes).toEqual([["a", 1]]);
  // A re-render with unchanged props while that request is in flight sends nothing.
  runtime.api.controlled("reject", "", {}, () => {});
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("composition defers a controlled request until the composition ends", () => {
  const { runtime, changes } = mountControlled("reject");
  controlledSnapshot(runtime, "に", 1, false, { start: 0, end: 1 });
  controlledSnapshot(runtime, "にほ", 2, true, { start: 0, end: 2 });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  controlledSnapshot(runtime, "日本", 3, false);
  expect(since(runtime, 1)).toEqual([[request(3, "")]]);
  expect(changes).toEqual([
    ["に", 1],
    ["日本", 3],
  ]);
});

test("a handler error still reasserts the controlled value", () => {
  const runtime = realm(script);
  runtime.api.controlled("none", "v", {
    onChangeText: () => {
      throw Error("change failed");
    },
  });
  runtime.drain();
  controlledSnapshot(runtime, "vx", 1, false);
  expect(since(runtime, 1)).toEqual([[request(1, "v")]]);
  expect(runtime.errors).toHaveLength(1);
});

test("unmounting a controlled input drops its later snapshots", () => {
  const { runtime, changes } = mountControlled("reject", "v");
  runtime.api.unmount();
  runtime.drain();
  const batches = runtime.batches.length;
  controlledSnapshot(runtime, "vx", 1, false);
  controlledSnapshot(runtime, "vx", 1, true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(batches);
  expect(changes).toEqual([]);
});

test("switching a mounted TextInput between value and defaultValue warns once and patches nothing", () => {
  const { runtime } = mountControlled("reject", "v");
  // Every commit while the mode differs would warn again without the latch.
  for (const placeholder of ["one", "two", "three"]) {
    runtime.api.controlled("reject", "v", {
      value: undefined,
      defaultValue: "d",
      placeholder,
    });
    runtime.drain();
  }
  expect(runtime.batches).toHaveLength(4);
  expect(runtime.warnings).toHaveLength(1);
  // Only the placeholder changed natively.
  expect(
    since(runtime, 1)
      .flat()
      .every((op) => op.op === "patch"),
  ).toBe(true);
  const batches = runtime.batches.length;
  // Without a value there is nothing to reassert.
  controlledSnapshot(runtime, "vx", 1, false);
  runtime.drain();
  expect(runtime.batches).toHaveLength(batches);
  // An uncontrolled input never sends requests, even when given a value later.
  const uncontrolled = realm(script);
  uncontrolled.api.input({ defaultValue: "d" });
  uncontrolled.drain();
  uncontrolled.api.input({ defaultValue: "d", value: "forced" });
  uncontrolled.drain();
  uncontrolled.event({
    node: 65536,
    kind: "change_text",
    priority: "discrete",
    text: "dx",
    revision: 1,
    selection: { anchor: 2, head: 2 },
    composing: null,
    sync: false,
  });
  expect(uncontrolled.batches).toHaveLength(1);
  expect(uncontrolled.warnings).toHaveLength(1);
});
