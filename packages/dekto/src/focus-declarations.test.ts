import { expect, test } from "vitest";
import {
  rendererRealm as realm,
  rendererScript as script,
} from "./renderer.test-helper.js";
import { makeElement, overlayOf } from "./shadow-tree.js";

// focusGroup, focusEntry and inactiveStyle declarations through the renderer test app
// (renderer.test-helper.ts): what each sends, patches and resets, and what fails
// before a batch.

test("focusGroup emits canonical declarations, equal props send nothing, removal resets", () => {
  const runtime = realm(script);
  runtime.api.accessible({ view: { focusGroup: {} } });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: {
      view: {
        focus_group: { orientation: "both", wrap: true, activation: "manual" },
      },
    },
  });
  runtime.api.accessible({
    view: {
      focusGroup: { orientation: "both", wrap: true, activation: "manual" },
    },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.accessible({
    view: {
      focusGroup: {
        orientation: "horizontal",
        wrap: false,
        activation: "automatic",
      },
    },
  });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        focus_group: {
          set: {
            orientation: "horizontal",
            wrap: false,
            activation: "automatic",
          },
        },
      },
    },
  ]);
  runtime.api.accessible({ view: {} });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_group: "reset" } },
  ]);
});

test("focusGroup columns is sent only when declared and compared with the rest", () => {
  const runtime = realm(script);
  const canonical = { orientation: "both", wrap: true, activation: "manual" };
  runtime.api.accessible({ view: { focusGroup: { columns: 7 } } });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: { view: { focus_group: { ...canonical, columns: 7 } } },
  });
  runtime.api.accessible({
    view: { focusGroup: { ...canonical, columns: 7 } },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.accessible({ view: { focusGroup: { columns: 6 } } });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { focus_group: { set: { ...canonical, columns: 6 } } },
    },
  ]);
  runtime.api.accessible({ view: { focusGroup: {} } });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_group: { set: canonical } } },
  ]);
  runtime.api.accessible({
    view: {},
    pressable: { focusGroup: { columns: 1024 } },
  });
  runtime.drain();
  expect(runtime.batches[3]?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: { focus_group: "reset" },
  });
  expect(
    runtime.batches[3]?.ops.some(
      (op) =>
        op.op === "patch" &&
        JSON.stringify(op.props.focus_group) ===
          JSON.stringify({ set: { ...canonical, columns: 1024 } }),
    ),
  ).toBe(true);
});

test.each([
  { columns: 0 },
  { columns: 1025 },
  { columns: 7.5 },
  { columns: "7" },
  { columns: null },
  { orientation: "horizontal", columns: 7 },
  { orientation: "vertical", columns: 7 },
])("invalid grid focusGroup %j fails before a batch", (focusGroup) => {
  const runtime = realm(script);
  runtime.api.accessible({ view: { focusGroup } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Invalid focusGroup declaration",
  );
});

test("focusGroup rejects Text before a batch is submitted", () => {
  const runtime = realm(script);
  runtime.api.accessible({ text: { focusGroup: {} } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Text does not support focusGroup",
  );
});

test("focusEntry is sent as declared, patched and reset, and an equal value sends nothing (v52)", () => {
  const runtime = realm(script);
  const focusGroup = { columns: 7 };
  runtime.api.accessible({ view: { focusGroup, focusEntry: 3 } });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: { view: { focus_entry: 3 } },
  });
  runtime.api.accessible({ view: { focusGroup, focusEntry: 3 } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.accessible({ view: { focusGroup, focusEntry: 0 } });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_entry: { set: 0 } } },
  ]);
  runtime.api.accessible({ view: { focusGroup } });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_entry: "reset" } },
  ]);
  // Pressable forwards it like focusGroup.
  runtime.api.accessible({
    view: { focusGroup },
    pressable: { focusGroup, focusEntry: 4294967295 },
  });
  runtime.drain();
  expect(
    runtime.batches[3]?.ops.some(
      (op) =>
        op.op === "patch" &&
        JSON.stringify(op.props.focus_entry) ===
          JSON.stringify({ set: 4294967295 }),
    ),
  ).toBe(true);
});

test("inactiveStyle is sent on View, Text, spans, Pressable, TextInput and Image, patched and reset, and an equal value sends nothing (v53)", () => {
  const runtime = realm(script);
  const dim = { opacity: 0.4 };
  const grey = { color: "#b2b2b2" };
  const props = {
    view: { inactiveStyle: dim },
    text: { inactiveStyle: grey },
    span: { inactiveStyle: grey },
    pressable: { inactiveStyle: { backgroundColor: "#f2f2f2" } },
    input: { inactiveStyle: grey },
    image: { inactiveStyle: dim },
  };
  runtime.api.accessible(props);
  runtime.drain();
  const declared = (runtime.batches[0]?.ops ?? []).flatMap((op) => {
    if (op.op !== "create" || "raw" in op.kind) return [];
    const kind = Object.values(op.kind)[0] as { inactive_style?: unknown };
    return [kind.inactive_style];
  });
  // View, Text, span, Pressable, its unstyled label, TextInput, Image.
  expect(declared).toEqual([
    { opacity: 0.4 },
    { color: [178, 178, 178, 255] },
    { color: [178, 178, 178, 255] },
    { background: [242, 242, 242, 255] },
    undefined,
    { color: [178, 178, 178, 255] },
    { opacity: 0.4 },
  ]);
  // An equal declaration, even a new object, sends nothing.
  runtime.api.accessible({ ...props, view: { inactiveStyle: { ...dim } } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // A change patches only that node; removing it resets.
  runtime.api.accessible({
    ...props,
    view: { inactiveStyle: { opacity: 0.5 } },
  });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { inactive_style: { set: { opacity: 0.5 } } },
    },
  ]);
  runtime.api.accessible({ ...props, view: {} });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { inactive_style: "reset" } },
  ]);
  // Edges complete from `style`, as for the other overlays.
  runtime.api.accessible({
    ...props,
    view: { style: { padding: 4 }, inactiveStyle: { paddingTop: 8 } },
  });
  runtime.drain();
  expect(runtime.batches[3]?.ops).toContainEqual(
    expect.objectContaining({
      op: "patch",
      id: 65536,
      props: expect.objectContaining({
        inactive_style: { set: { padding: [8, 4, 4, 4] } },
      }),
    }),
  );
});

test("inactiveStyle is rejected on the control kinds and padding on Image", () => {
  for (const type of ["Slider", "Stepper", "ActivityIndicator"])
    expect(() =>
      overlayOf({ inactiveStyle: { opacity: 0.4 } }, type, "inactiveStyle"),
    ).toThrow(`${type} does not support inactiveStyle`);
  for (const type of ["View", "Text", "TextInput", "Image"])
    expect(
      overlayOf({ inactiveStyle: { opacity: 0.4 } }, type, "inactiveStyle"),
    ).toEqual({ opacity: 0.4 });
  const runtime = realm(script);
  runtime.api.image({
    source: { bundle: "a" },
    inactiveStyle: { padding: 1 },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Image cannot have padding",
  );
});

test.each([-1, 2 ** 32, 7.5, "7", null, Number.NaN, Number.POSITIVE_INFINITY])(
  "invalid focusEntry %j fails before a batch",
  (focusEntry) => {
    const runtime = realm(script);
    runtime.api.accessible({ view: { focusGroup: {}, focusEntry } });
    runtime.drain();
    expect(runtime.batches).toHaveLength(0);
    expect(runtime.errors.flat().join(" ")).toContain(
      "Invalid focusEntry on View",
    );
  },
);

test("focusEntry rejects Text before a batch is submitted", () => {
  const runtime = realm(script);
  runtime.api.accessible({ text: { focusEntry: 0 } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Invalid focusEntry on Text",
  );
});

test.each([
  null,
  [],
  { extra: true },
  { orientation: "diagonal" },
  { wrap: 1 },
  { activation: "AUTO" },
])("invalid focusGroup %j fails before a batch", (focusGroup) => {
  const runtime = realm(script);
  runtime.api.accessible({ view: { focusGroup } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(0);
  expect(runtime.errors.flat().join(" ")).toContain(
    "Invalid focusGroup declaration",
  );
});

test("View, Text and Pressable declare focusable as a boolean or keyboard, and any other value as a boolean", () => {
  const created = (focusable: unknown) => {
    const runtime = realm(script);
    const declared = { focusable };
    runtime.api.accessible({
      view: declared,
      text: declared,
      pressable: declared,
    });
    runtime.drain();
    expect(runtime.errors).toEqual([]);
    return (runtime.batches[0]?.ops ?? []).flatMap((op) => {
      const props =
        op.op === "create" ? (op.kind.view ?? op.kind.text) : undefined;
      return props && "focusable" in props ? [props.focusable] : [];
    });
  };
  for (const [declared, sent] of [
    ["keyboard", "keyboard"],
    [true, true],
    // Only an untyped app can write these; none of them reaches native as it is.
    ["Keyboard", true],
    ["mouse", true],
    [1, true],
  ] as const)
    expect(created(declared), String(declared)).toEqual([sent, sent, sent]);
  for (const declared of [false, 0, ""])
    expect(created(declared), String(declared)).toEqual([]);
  // Only a Pressable is focusable when it declares nothing.
  for (const declared of [undefined, null])
    expect(created(declared), String(declared)).toEqual([true]);
});

test("an element keeps a field only for an overlay that sets something", () => {
  const plain = makeElement("View", { hoverStyle: {}, focusStyle: undefined });
  expect(Object.keys(plain).filter((key) => key.endsWith("Style"))).toEqual([]);
  const hovered = makeElement("View", { hoverStyle: { opacity: 0.4 } });
  expect(hovered.hoverStyle).toEqual({ opacity: 0.4 });
  expect(Object.keys(hovered).filter((key) => key.endsWith("Style"))).toEqual([
    "hoverStyle",
  ]);
});
