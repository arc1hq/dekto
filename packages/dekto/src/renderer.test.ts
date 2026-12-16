import { readdirSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import { batchSchema } from "./protocol.schema.js";
import {
  rendererRealm as realm,
  rendererScenario as scenario,
  rendererScript as script,
} from "./renderer.test-helper.js";

scenario("image", (runtime) => {
  const calls: unknown[] = [];
  const handlers = {
    onLoadStart: () => calls.push("start"),
    onLoad: (event: unknown) => calls.push(event),
    onError: (event: unknown) => calls.push(event),
  };
  runtime.api.image({
    source: { bundle: "logo.png" },
    style: { width: 120, height: 60 },
    ...handlers,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: {
      image: {
        source: { request: 1, value: { bundle: "logo.png" } },
        load_start: true,
        load: true,
        error: true,
      },
    },
  });
  runtime.api.image({
    source: { bundle: "logo.png" },
    style: { width: 120, height: 60 },
    ...handlers,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.event({
    node: 65536,
    kind: "image_load_start",
    priority: "default",
    request: 1,
  });
  runtime.api.image({
    source: { file: "next.png" },
    resizeMode: "cover",
    style: { width: 120, height: 60 },
    ...handlers,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        source: { set: { request: 2, value: { file: "next.png" } } },
        resize_mode: { set: "cover" },
      },
    },
  ]);
  runtime.event({
    node: 65536,
    kind: "image_error",
    priority: "default",
    request: 1,
    code: "decode",
  });
  runtime.event({
    node: 65536,
    kind: "image_load",
    priority: "default",
    request: 2,
    width: 80,
    height: 40,
  });
  runtime.event({
    node: 65536,
    kind: "image_error",
    priority: "default",
    request: 2,
    code: "denied",
  });
  expect(calls).toEqual([
    "start",
    { width: 80, height: 40 },
    { code: "denied" },
  ]);
  runtime.api.unmount();
  runtime.drain();
  runtime.event({
    node: 65536,
    kind: "image_load_start",
    priority: "default",
    request: 2,
  });
  expect(calls).toHaveLength(3);
});

test("Image validates source unions and padding even when TypeScript is bypassed", () => {
  for (const props of [
    {},
    { source: { bundle: "a", file: "b" } },
    { source: { uri: "http://x" } },
    { source: { bundle: 3 } },
    { source: { file: "x".repeat(4097) } },
    { source: { bundle: "a" }, resizeMode: "repeat" },
    { source: { bundle: "a" }, style: { padding: 0 } },
    { source: { bundle: "a" }, hoverStyle: { padding: 1 } },
  ]) {
    const runtime = realm(script);
    runtime.api.image(props);
    runtime.drain();
    expect(runtime.batches).toHaveLength(0);
    expect(runtime.errors.length).toBeGreaterThan(0);
  }
});

scenario("text-input", (runtime) => {
  runtime.api.input({
    defaultValue: "hello😀",
    placeholder: "Type here",
    maxLength: 30,
    onChangeText: () => {},
    onSubmit: () => {},
  });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toEqual({
    op: "create",
    id: 65536,
    kind: {
      text_input: {
        default_value: "hello😀",
        placeholder: "Type here",
        max_length_utf16: 30,
        focusable: true,
        frame: true,
        change_text: true,
        submit: true,
      },
    },
  });
  runtime.api.input({
    defaultValue: "ignored",
    placeholder: "New hint",
    maxLength: 30,
    onChangeText: () => {},
    onSubmit: () => {},
  });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: 65536, props: { placeholder: { set: "New hint" } } },
  ]);
  runtime.api.unmount();
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "remove", parent: 0, child: 65536 },
    { op: "destroy", id: 65536 },
  ]);
});
test.each([false, true])(
  "change_text commits before submit with pending default work: %s",
  (pendingDefaultWork) => {
    const runtime = realm(script);
    const submitted: string[] = [];
    runtime.api.editor((text) => submitted.push(text));
    runtime.drain();
    const mountedBatches = runtime.batches.length;
    if (pendingDefaultWork) {
      runtime.api.queueEditorText("pending default update");
      expect(runtime.batches).toHaveLength(mountedBatches);
    }
    runtime.event({
      node: 65537,
      kind: "change_text",
      priority: "discrete",
      text: "typed😀",
      revision: 7,
      selection: { anchor: 7, head: 5 },
      composing: null,
      sync: false,
    });
    // No task drain between delivery and the assertions: native delivery must flush.
    expect(runtime.batches).toHaveLength(mountedBatches + 1);
    expect(runtime.batches.at(-1)?.ops).toEqual([
      { op: "text", id: 65539, text: "typed😀" },
    ]);
    runtime.event({ node: 65537, kind: "submit", priority: "discrete" });
    expect(submitted).toEqual(["typed😀"]);
    runtime.drain();
    runtime.event({ node: 65537, kind: "submit", priority: "discrete" });
    expect(submitted).toEqual(["typed😀", "typed😀"]);
    expect(runtime.errors).toEqual([]);
  },
);

test("TextInput dispatch uses committed handlers and passes metadata unchanged", () => {
  const runtime = realm(script);
  const calls: unknown[] = [];
  runtime.api.input({
    onChangeText: () => calls.push("old change"),
    onSubmit: () => calls.push("old submit"),
  });
  runtime.drain();
  runtime.api.input({
    onChangeText: (...args: unknown[]) => calls.push(args),
    onSubmit: (...args: unknown[]) => calls.push(args),
  });
  // A scheduled render must not publish its handlers before commit.
  runtime.event({ node: 65536, kind: "submit", priority: "discrete" });
  expect(calls).toEqual(["old submit"]);
  runtime.drain();
  for (const composing of [{ start: 1, end: 3 }, null]) {
    const selection = { anchor: 3, head: 1 };
    runtime.event({
      node: 65536,
      kind: "change_text",
      priority: "discrete",
      text: "a😀",
      revision: Number.MAX_SAFE_INTEGER,
      selection,
      composing,
      sync: false,
    });
    expect(calls.at(-1)).toEqual([
      "a😀",
      { revision: Number.MAX_SAFE_INTEGER, selection, composing },
    ]);
    const latest = calls.at(-1) as [
      string,
      { selection: unknown; composing: unknown },
    ];
    expect(latest[1].selection).toBe(selection);
    expect(latest[1].composing).toBe(composing);
  }
  runtime.event({ node: 65536, kind: "submit", priority: "discrete" });
  expect(calls.at(-1)).toEqual([]);
  expect(calls).toHaveLength(4);
  expect(runtime.errors).toEqual([]);
});

test("TextInput snapshots survive hiding while interactions and unmounted targets are dropped", () => {
  const runtime = realm(script);
  let calls = 0;
  const props = {
    onChangeText: () => calls++,
    onSubmit: () => calls++,
  };
  function deliver(node = 65537) {
    runtime.event({
      node,
      kind: "change_text",
      priority: "discrete",
      text: "a",
      revision: 1,
      selection: { anchor: 1, head: 1 },
      composing: null,
      sync: false,
    });
    runtime.event({ node, kind: "submit", priority: "discrete" });
  }
  runtime.api.inputTree(props);
  runtime.drain();
  deliver();
  expect(calls).toBe(2);
  runtime.api.inputTree({});
  runtime.drain();
  deliver();
  expect(calls).toBe(2);
  let expected = 2;
  for (const render of [
    () => runtime.api.inputTree({ ...props, hidden: true }),
    () => runtime.api.inputTree(props, true),
    () => runtime.api.inputTree(props, false, "hidden"),
  ]) {
    render();
    runtime.drain();
    deliver();
    expect(calls).toBe(++expected);
  }
  runtime.api.inputTree(props);
  runtime.drain();
  deliver();
  expect(calls).toBe(expected + 2);
  runtime.api.unmount();
  runtime.drain();
  deliver();
  deliver(123456);
  expect(calls).toBe(expected + 2);
  expect(runtime.errors).toEqual([]);
});

test.each(["input", "ancestor", "activity"] as const)(
  "a final composition snapshot reaches a %s-hidden input after blur",
  (hiddenBy) => {
    const runtime = realm(script);
    const calls: unknown[] = [];
    const props = {
      onBlur: () => calls.push("blur"),
      onChangeText: (text: string, metadata: unknown) =>
        calls.push([text, metadata]),
    };
    runtime.api.inputTree(props);
    runtime.drain();
    const snapshot = {
      node: 65537,
      kind: "change_text" as const,
      priority: "discrete" as const,
      text: "にほn",
      revision: 1,
      selection: { anchor: 3, head: 3 },
      composing: { start: 0, end: 3 },
      sync: false,
    };
    runtime.event(snapshot);
    calls.length = 0;
    runtime.api.inputTree(
      hiddenBy === "input" ? { ...props, hidden: true } : props,
      hiddenBy === "ancestor",
      hiddenBy === "activity" ? "hidden" : "visible",
    );
    runtime.drain();
    runtime.event({ node: 65537, kind: "blur", priority: "discrete" });
    runtime.event({ ...snapshot, revision: 2, composing: null });
    expect(calls).toEqual([
      "blur",
      [
        "にほn",
        { revision: 2, selection: snapshot.selection, composing: null },
      ],
    ]);
    expect(runtime.errors).toEqual([]);
  },
);

test("TextInput handler errors are contained and later events still dispatch", () => {
  const runtime = realm(script);
  let submits = 0;
  runtime.api.input({
    onChangeText: () => {
      throw Error("change failed");
    },
    onSubmit: () => {
      submits++;
      throw Error("submit failed");
    },
  });
  runtime.drain();
  runtime.event({
    node: 65536,
    kind: "change_text",
    priority: "discrete",
    text: "",
    revision: 0,
    selection: { anchor: 0, head: 0 },
    composing: null,
    sync: false,
  });
  runtime.event({ node: 65536, kind: "submit", priority: "discrete" });
  expect(submits).toBe(1);
  expect(runtime.errors.map((error) => error[0])).toEqual([
    "Dekto event handler failed",
    "Dekto event handler failed",
  ]);
});

scenario("text-lifecycle", (runtime) => {
  runtime.api.text("0");
  runtime.drain();
  expect(runtime.batches[0]?.ops).toEqual([
    { op: "create", id: 65536, kind: { text: {} } },
    { op: "create", id: 65537, kind: { raw: "0" } },
    { op: "append", parent: 65536, child: 65537 },
    { op: "append", parent: 0, child: 65536 },
  ]);
  runtime.api.text("1");
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "text", id: 65537, text: "1" },
  ]);
  runtime.api.text("1");
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  runtime.api.unmount();
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "remove", parent: 0, child: 65536 },
    { op: "destroy", id: 65536 },
  ]);
});
scenario("text-grows", (runtime) => {
  for (const text of ["The", "The re", "The reply 😀", "The reply 😀.", "A"]) {
    runtime.api.text(text);
    runtime.drain();
  }
  expect(runtime.batches.slice(1).map((batch) => batch.ops)).toEqual([
    [{ op: "append_text", id: 65537, text: " re" }],
    [{ op: "append_text", id: 65537, text: "ply 😀" }],
    [{ op: "append_text", id: 65537, text: "." }],
    [{ op: "text", id: 65537, text: "A" }],
  ]);
});
scenario("list-edits", (runtime) => {
  for (const values of [
    ["a", "b", "c"],
    ["c", "a", "b"],
    ["front", "c", "a", "middle", "b", "end"],
    ["c", "a", "middle", "b", "end"],
    ["c", "a", "b", "end"],
    ["c", "a", "b"],
    [],
    ["new"],
  ]) {
    runtime.api.list(values);
    runtime.drain();
  }
});
scenario("props-and-replacement", (runtime) => {
  runtime.api.props({ padding: 2 }, () => {});
  runtime.drain();
  runtime.api.props({ padding: 3 }, () => {});
  runtime.drain();
  runtime.api.props({ padding: 3 });
  runtime.drain();
  runtime.api.text("replacement");
  runtime.drain();
  runtime.api.nested();
  runtime.drain();
  runtime.api.fragment();
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("error-boundary", (runtime) => {
  runtime.api.error();
  runtime.drain();
  expect(runtime.errors.length).toBeGreaterThan(0);
  // Every value React reports reaches native, which recognises heap exhaustion,
  // before it is logged; ordinary errors are still logged as before.
  expect(runtime.caught.length).toBeGreaterThan(0);
  expect(
    runtime.caught.every((value) => String(value) === "Error: render failure"),
  ).toBe(true);
  expect(runtime.errors.map((error) => error[1])).toEqual(runtime.caught);
});
scenario("abandoned-suspense", (runtime) => {
  runtime.api.suspense();
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toMatchObject({ op: "create", id: 65536 });
  runtime.api.reveal();
  runtime.drain();
  runtime.api.resuspend();
  runtime.drain();
  runtime.api.reveal();
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("hidden-activity", (runtime) => {
  runtime.api.activity("visible");
  runtime.drain();
  runtime.api.activity("hidden");
  runtime.drain();
  runtime.api.activity("visible");
  runtime.drain();
  runtime.api.activity("hidden");
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("strict-events", (runtime) => {
  runtime.api.strict();
  runtime.drain();
  const press = runtime.batches[0]?.ops.find(
    (op) => op.op === "create" && "view" in op.kind,
  );
  if (press?.op !== "create") throw Error("Missing button");
  runtime.press(press.id);
  expect(runtime.batches).toHaveLength(2);
  runtime.press(press.id);
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "text", id: 65538, text: "2" },
  ]);
  runtime.api.unmount();
  runtime.drain();
  const count = runtime.batches.length;
  runtime.press(press.id);
  runtime.press(90000);
  expect(runtime.batches).toHaveLength(count);
});
scenario("raw-hidden-update", (runtime) => {
  runtime.api.rawActivity("visible", "old");
  runtime.drain();
  runtime.api.rawActivity("hidden", "old");
  runtime.drain();
  runtime.api.rawActivity("hidden", "latest");
  runtime.drain();
  runtime.api.rawActivity("visible", "latest");
  runtime.drain();
  runtime.api.rawActivity("hidden", "latest");
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("hidden-prop", (runtime) => {
  runtime.api.hiddenProp(true);
  runtime.drain();
  runtime.api.hiddenProp(false);
  runtime.drain();
  runtime.api.hiddenProp(true);
  runtime.drain();
  runtime.api.unmount();
  runtime.drain();
});
scenario("scroll-view", (runtime) => {
  runtime.api.scroll(false, ["a", "b"]);
  runtime.drain();
  // A viewport View with scroll, wrapping a content View that carries
  // contentContainerStyle and never shrinks along the scroll axis.
  expect(runtime.batches[0]?.ops.slice(0, 2)).toEqual([
    {
      op: "create",
      id: 65536,
      kind: {
        view: {
          style: { height: { points: 120 }, direction: "column" },
          scroll: "vertical",
        },
      },
    },
    {
      op: "create",
      id: 65537,
      kind: { view: { style: { shrink: 0, padding: [4, 4, 4, 4], gap: 2 } } },
    },
  ]);
  runtime.api.scroll(true, ["a", "b"]);
  runtime.drain();
  // React commits a child's update before its parent's.
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65537,
      props: {
        style: {
          set: { shrink: 0, direction: "row", padding: [4, 4, 4, 4], gap: 2 },
        },
      },
    },
    {
      op: "patch",
      id: 65536,
      props: {
        style: { set: { height: { points: 120 }, direction: "row" } },
        scroll: { set: "horizontal" },
      },
    },
  ]);
  // Rows change; the axis does not, so no scroll patch is sent.
  runtime.api.scroll(true, ["a", "b", "c"]);
  runtime.drain();
  expect(
    runtime.batches[2]?.ops.some(
      (op) => op.op === "patch" && op.props.scroll !== undefined,
    ),
  ).toBe(false);
  runtime.api.unmount();
  runtime.drain();
  // A host View's scroll prop is set, patched and reset like press and hidden.
  runtime.api.hostScroll("both");
  runtime.drain();
  runtime.api.hostScroll("vertical");
  runtime.drain();
  runtime.api.hostScroll(undefined);
  runtime.drain();
  runtime.api.hostScroll("none");
  runtime.drain();
  runtime.api.hostScroll("horizontal");
  runtime.drain();
  // "none" equals an absent prop, so that commit sends nothing.
  const host = runtime.batches.slice(-4);
  const view = host[0]?.ops.find((op) => op.op === "create");
  if (view?.op !== "create") throw Error("Missing host scroll view");
  expect(view.kind).toEqual({ view: { scroll: "both" } });
  expect(host.slice(1).map((batch) => batch.ops)).toEqual([
    [{ op: "patch", id: view.id, props: { scroll: { set: "vertical" } } }],
    [{ op: "patch", id: view.id, props: { scroll: "reset" } }],
    [{ op: "patch", id: view.id, props: { scroll: { set: "horizontal" } } }],
  ]);
  runtime.api.unmount();
  runtime.drain();
});
scenario("accessibility", (runtime) => {
  const props = () => ({
    view: { accessibilityRole: "toolbar", accessibilityLabel: "Tools" },
    // The ARIA alias wins over the React Native name.
    text: {
      accessibilityRole: "header",
      "aria-label": "Heading",
      accessibilityLabel: "ignored",
    },
    span: { "aria-hidden": true, accessibilityElementsHidden: false },
    pressable: {},
    input: {
      accessibilityLabel: "Name",
      accessibilityHint: "",
      accessibilityState: { disabled: true, busy: false },
    },
    image: {
      accessibilityLabel: "Logo",
      accessibilityHint: "Company logo",
      accessibilityState: { selected: false, checked: "mixed" },
    },
  });
  runtime.api.accessible(props());
  runtime.drain();
  const created = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && !("raw" in op.kind)
      ? [Object.values(op.kind)[0]?.accessibility]
      : [],
  );
  expect(created).toEqual([
    { role: "toolbar", label: "Tools" },
    { role: "header", label: "Heading" },
    { hidden: true },
    // Pressable defaults its role; its label Text declares nothing.
    { role: "button" },
    undefined,
    { label: "Name", state: { disabled: true } },
    {
      label: "Logo",
      hint: "Company logo",
      state: { selected: false, checked: "mixed" },
    },
  ]);
  // Fresh but equal props send nothing.
  runtime.api.accessible(props());
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // One changed label is one patch of the whole declaration.
  runtime.api.accessible({
    ...props(),
    view: { accessibilityRole: "toolbar", accessibilityLabel: "Actions" },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        accessibility: { set: { role: "toolbar", label: "Actions" } },
      },
    },
  ]);
  // Clearing every prop resets; an explicit role overrides Pressable's default; an
  // empty label and false flags equal absence.
  runtime.api.accessible({
    ...props(),
    view: { accessibilityRole: "toolbar", accessibilityLabel: "Actions" },
    pressable: { accessibilityRole: "link" },
    image: { accessibilityLabel: "", accessibilityState: { busy: false } },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: 65541,
      props: { accessibility: { set: { role: "link" } } },
    },
    { op: "patch", id: 65545, props: { accessibility: "reset" } },
  ]);
});
// Not a golden scenario, so the reconciler fixtures stay unchanged by v25.
test("tooltip reaches the declaration on every component and equal props send nothing", () => {
  const runtime = realm(script);
  const props = (tooltip: string) => ({
    view: { tooltip: `view ${tooltip}` },
    text: { accessibilityRole: "header", tooltip: `text ${tooltip}` },
    span: { tooltip: `span ${tooltip}` },
    pressable: { accessibilityLabel: "Bold", tooltip: `pressable ${tooltip}` },
    input: { tooltip: "" },
    image: { accessibilityHint: "Logo", tooltip: `image ${tooltip}` },
  });
  runtime.api.accessible(props("a"));
  runtime.drain();
  const created = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && !("raw" in op.kind)
      ? [Object.values(op.kind)[0]?.accessibility]
      : [],
  );
  expect(created).toEqual([
    { tooltip: "view a" },
    { role: "header", tooltip: "text a" },
    { tooltip: "span a" },
    { role: "button", label: "Bold", tooltip: "pressable a" },
    undefined,
    // An empty tooltip equals absence.
    undefined,
    { hint: "Logo", tooltip: "image a" },
  ]);
  // Fresh but equal props send nothing.
  runtime.api.accessible(props("a"));
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // A changed tooltip is one whole-declaration patch per node, in commit order;
  // removing the only declared field resets.
  runtime.api.accessible({
    ...props("a"),
    pressable: { accessibilityLabel: "Bold", tooltip: "pressable b" },
    input: { tooltip: "Name" },
    view: {},
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65541,
      props: {
        accessibility: {
          set: { role: "button", label: "Bold", tooltip: "pressable b" },
        },
      },
    },
    {
      op: "patch",
      id: 65544,
      props: { accessibility: { set: { tooltip: "Name" } } },
    },
    { op: "patch", id: 65536, props: { accessibility: "reset" } },
  ]);
  for (const batch of runtime.batches)
    expect(batchSchema.safeParse(batch).success).toBe(true);
  // ScrollView takes it like every other accessibility prop.
  runtime.api.scrollAccessibility({ tooltip: "Scrolls" });
  runtime.drain();
  expect(
    runtime.batches
      .at(-1)
      ?.ops.some(
        (op) =>
          op.op === "create" &&
          "view" in op.kind &&
          op.kind.view.accessibility?.tooltip === "Scrolls",
      ),
  ).toBe(true);
});
test("accessibilityValue reaches the declaration and equal props send nothing", () => {
  const runtime = realm(script);
  const props = (chosen: string) => ({
    view: {},
    text: {},
    span: {},
    pressable: {
      accessibilityRole: "combobox",
      accessibilityLabel: "Size",
      accessibilityValue: { text: chosen },
    },
    input: { accessibilityValue: { text: "" } },
    image: { accessibilityValue: {} },
  });
  runtime.api.accessible(props("Medium"));
  runtime.drain();
  const created = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && !("raw" in op.kind)
      ? [Object.values(op.kind)[0]?.accessibility]
      : [],
  );
  expect(created).toEqual([
    undefined,
    undefined,
    undefined,
    { role: "combobox", label: "Size", value: { text: "Medium" } },
    undefined,
    // An empty text and an empty value object equal absence.
    undefined,
    undefined,
  ]);
  // Fresh but equal value objects send nothing.
  runtime.api.accessible(props("Medium"));
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // A changed value is one whole-declaration patch; an emptied value drops the field.
  runtime.api.accessible(props("Large"));
  runtime.drain();
  runtime.api.accessible(props(""));
  runtime.drain();
  expect(runtime.batches.slice(1).map((batch) => batch.ops)).toEqual([
    [
      {
        op: "patch",
        id: 65541,
        props: {
          accessibility: {
            set: { role: "combobox", label: "Size", value: { text: "Large" } },
          },
        },
      },
    ],
    [
      {
        op: "patch",
        id: 65541,
        props: { accessibility: { set: { role: "combobox", label: "Size" } } },
      },
    ],
  ]);
  for (const batch of runtime.batches)
    expect(batchSchema.safeParse(batch).success).toBe(true);
});
test("numeric accessibilityValue joins a single commit and equal props send nothing", () => {
  const runtime = realm(script);
  const props = (chosen: number | undefined) => ({
    view: {},
    text: {},
    span: {},
    pressable: {
      accessibilityRole: "progressbar",
      accessibilityLabel: "Size",
      accessibilityValue:
        chosen === undefined ? {} : { now: chosen, min: 0, max: 1 },
    },
    input: { accessibilityValue: { text: "" } },
    image: { accessibilityValue: {} },
  });
  runtime.api.accessible(props(0));
  runtime.drain();
  const created = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && !("raw" in op.kind)
      ? [Object.values(op.kind)[0]?.accessibility]
      : [],
  );
  expect(created).toEqual([
    undefined,
    undefined,
    undefined,
    { role: "progressbar", label: "Size", value: { now: 0, min: 0, max: 1 } },
    undefined,
    // An empty text and an empty value object equal absence.
    undefined,
    undefined,
  ]);
  // Fresh but equal value objects send nothing.
  runtime.api.accessible(props(0));
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  // A changed value is one whole-declaration patch; an emptied value drops the field.
  runtime.api.accessible(props(0.4));
  runtime.drain();
  runtime.api.accessible(props(undefined));
  runtime.drain();
  expect(runtime.batches.slice(1).map((batch) => batch.ops)).toEqual([
    [
      {
        op: "patch",
        id: 65541,
        props: {
          accessibility: {
            set: {
              role: "progressbar",
              label: "Size",
              value: { now: 0.4, min: 0, max: 1 },
            },
          },
        },
      },
    ],
    [
      {
        op: "patch",
        id: 65541,
        props: {
          accessibility: { set: { role: "progressbar", label: "Size" } },
        },
      },
    ],
  ]);
  for (const batch of runtime.batches)
    expect(batchSchema.safeParse(batch).success).toBe(true);
});
scenario("hover-press", (runtime) => {
  const style = { padding: 4, backgroundColor: "#ffffff" };
  const onPress = () => {};
  runtime.api.pressable({
    style,
    hoverStyle: { backgroundColor: "#eeeeee" },
    pressedStyle: { backgroundColor: "#dddddd", paddingTop: 8 },
    link: { color: "#ff0000" },
    onPress,
  });
  runtime.drain();
  // Pressable is a View with press; overlays are sent once, as wire styles, and the
  // pressed padding is completed from the base style.
  expect(runtime.batches[0]?.ops.slice(0, 2)).toEqual([
    {
      op: "create",
      id: 65536,
      kind: {
        view: {
          focusable: true,
          style: { padding: [4, 4, 4, 4], background: [255, 255, 255, 255] },
          hover_style: { background: [238, 238, 238, 255] },
          pressed_style: {
            background: [221, 221, 221, 255],
            padding: [8, 4, 4, 4],
          },
          press: true,
          accessibility: { role: "button" },
        },
      },
    },
    {
      op: "create",
      id: 65537,
      kind: {
        text: {
          style: { cursor: "pointer" },
          hover_style: { color: [255, 0, 0, 255] },
        },
      },
    },
  ]);
  // A new hover overlay patches only hover_style.
  runtime.api.pressable({
    style,
    hoverStyle: { backgroundColor: "#cccccc" },
    pressedStyle: { backgroundColor: "#dddddd", paddingTop: 8 },
    link: { color: "#ff0000" },
    onPress,
  });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { hover_style: { set: { background: [204, 204, 204, 255] } } },
    },
  ]);
  // Equal overlays in new objects send nothing.
  runtime.api.pressable({
    style: { ...style },
    hoverStyle: { backgroundColor: "#cccccc" },
    pressedStyle: { backgroundColor: "#dddddd", paddingTop: 8 },
    link: { color: "#ff0000" },
    onPress,
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  // A new base padding re-completes the pressed padding; removing overlays resets.
  runtime.api.pressable({
    style: { padding: 6, backgroundColor: "#ffffff" },
    hoverStyle: { backgroundColor: "#cccccc" },
    pressedStyle: { backgroundColor: "#dddddd", paddingTop: 8 },
    onPress,
  });
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65537, props: { hover_style: "reset" } },
    {
      op: "patch",
      id: 65536,
      props: {
        style: {
          set: { padding: [6, 6, 6, 6], background: [255, 255, 255, 255] },
        },
        pressed_style: {
          set: { background: [221, 221, 221, 255], padding: [8, 6, 6, 6] },
        },
      },
    },
  ]);
  runtime.api.pressable({ style });
  runtime.drain();
  expect(runtime.batches[3]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        style: {
          set: { padding: [4, 4, 4, 4], background: [255, 255, 255, 255] },
        },
        hover_style: "reset",
        pressed_style: "reset",
        press: { set: false },
      },
    },
  ]);
  // Hover and press-down send JS nothing; a completed press is one event.
  let presses = 0;
  runtime.api.pressable({ style, onPress: () => presses++ });
  runtime.drain();
  runtime.press(65536);
  expect(presses).toBe(1);
  runtime.api.unmount();
  runtime.drain();
});
test("an invalid overlay is a developer error before anything is sent", () => {
  const runtime = realm(script);
  runtime.api.badOverlay();
  runtime.drain();
  expect(String(runtime.errors.flat())).toContain(
    "View hoverStyle.gap: invalid value -1",
  );
  // Only the boundary's fallback Text is mounted; the invalid View never reaches native.
  expect(
    runtime.batches
      .flatMap((batch) => batch.ops)
      .some((op) => op.op === "create" && "view" in op.kind),
  ).toBe(false);
});
test("Text rejects the scroll prop before anything is sent", () => {
  const runtime = realm(script);
  runtime.api.textScroll();
  runtime.drain();
  expect(String(runtime.errors.flat())).toContain("Text cannot scroll");
  expect(
    runtime.batches
      .flatMap((batch) => batch.ops)
      .some(
        (op) =>
          op.op === "create" && "text" in op.kind && "scroll" in op.kind.text,
      ),
  ).toBe(false);
});
test("startup version, roots and stopped commits are checked", () => {
  expect(() => realm(script, { version: 3 })).toThrow("protocol mismatch");
  const runtime = realm(script, { failCommit: true });
  runtime.api.text("first");
  runtime.drain();
  expect(runtime.errors).toHaveLength(1);
  expect(() => runtime.api.text("next")).toThrow("session stopped");
});
test("multiple concurrent roots share one allocation sequence", () => {
  const runtime = realm(script, { roots: [0, 1] });
  runtime.api.text("first");
  runtime.drain();
  runtime.api.second();
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "create", id: 65538, kind: { text: {} } },
    { op: "create", id: 65539, kind: { raw: "second window" } },
    { op: "append", parent: 65538, child: 65539 },
    { op: "append", parent: 1, child: 65538 },
  ]);
});

test("same style reference is not re-read and equivalent styles emit nothing", () => {
  const runtime = realm(script);
  let reads = 0;
  const style = {
    get gap() {
      reads++;
      return 2;
    },
  };
  runtime.api.props(style, () => {});
  runtime.drain();
  const afterMount = reads;
  runtime.api.props(style, () => {});
  runtime.drain();
  expect(reads).toBe(afterMount);
  expect(runtime.batches).toHaveLength(1);
  runtime.api.props({ gap: 2 }, () => {});
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
});

test("latest handler, contained errors, fatal session", () => {
  const runtime = realm(script);
  let calls = 0;
  runtime.api.props({}, () => {
    calls++;
  });
  runtime.drain();
  runtime.press(65536);
  expect(calls).toBe(1);
  runtime.api.props({}, () => {
    calls += 2;
    throw Error("handler");
  });
  runtime.drain();
  runtime.press(65536);
  expect(calls).toBe(3);
  expect(runtime.errors).toHaveLength(1);
  runtime.fatal();
  runtime.fatal();
  expect(runtime.errors).toHaveLength(2);
  expect(() => runtime.api.text("stopped")).toThrow("session stopped");
  runtime.press(65536);
  expect(calls).toBe(3);
});
test("slider events are accepted and reach no other handler before Slider exists", () => {
  const runtime = realm(script);
  let calls = 0;
  runtime.api.props({}, () => {
    calls++;
  });
  runtime.drain();
  const batches = runtime.batches.length;
  for (const sync of [false, true])
    runtime.event({
      node: 65536,
      kind: "value_change",
      value: -0.5,
      revision: 9_007_199_254_740_991,
      sync,
      priority: "discrete",
    });
  runtime.event({ node: 65536, kind: "slide_start", priority: "discrete" });
  runtime.event({ node: 65536, kind: "slide_end", priority: "discrete" });
  runtime.drain();
  expect(calls).toBe(0);
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(batches);
  // The session is unaffected: a later press still dispatches.
  runtime.press(65536);
  expect(calls).toBe(1);
});
test("raw text gets a component-specific developer error", () => {
  const runtime = realm(script);
  runtime.api.invalid();
  runtime.drain();
  expect(String(runtime.errors.flat())).toContain(
    "View cannot contain raw text",
  );
});
test("every golden has a scenario", () => {
  // modal-* (3) by modal.test.ts, text-input-multiline* (2) by
  // text-input-multiline.test.ts, section-list-* (5) by section-list.test.ts, the five
  // windowed sticky-pin goldens by list-sticky-pin.test.ts, menu-* (2) and context-menu
  // by menu.test.ts, picker-open-choose by picker.test.ts, window-hooks by
  // window-hooks.test.ts, segmented-control by segmented-control.test.ts,
  // popover-open-close and popover-nested-open by popover.test.ts; list-selection by
  // list-selection.test.ts; split-view by split-view.test.ts; outline-list by
  // outline-list.test.ts; sheet-open-close by sheet.test.ts; stepper by
  // stepper.test.ts; table-mount and table-sort-resize by table.test.ts;
  // combobox-open-commit by combo-box.test.ts; date-picker and date-picker-overlay by
  // date-picker.test.ts; date-calendar-edge-page by date-calendar.test.ts; toolbar
  // and toolbar-squeeze by toolbar.test.ts, toolbar-overflow-menu by toolbar-overflow.test.ts;
  // text-emphasis, tabular-numbers, per-side-borders, shadows by own .test.ts; display-none by display-style.test.ts;
  // status-items by status-item.test.ts; focus-requests by focus-handles.test.ts;
  // scroll-and-layout by scroll-and-layout.test.ts.
  // This file's app (renderer.test-helper.ts) also runs text-input-controlled in
  // text-input-controlled.test.ts, list-windowed-* (7) in list-windowed.test.ts and
  // drag-drop-api in drag-drop.test.ts.
  expect(
    readdirSync(
      new URL("../../../fixtures/reconciler/", import.meta.url),
    ).filter((name) => name.endsWith(".json")),
  ).toHaveLength(84);
});

test("dependency probe folding preserves application globals", async () => {
  const result = await build({
    stdin: {
      contents: `globalThis.window={value:1}; globalThis.reportError=()=>2; globalThis.AbortController=()=>3; globalThis.__REACT_DEVTOOLS_GLOBAL_HOOK__=4; globalThis.IS_REACT_ACT_ENVIRONMENT=5; globalThis.result=[window.value,reportError(),AbortController(),__REACT_DEVTOOLS_GLOBAL_HOOK__,IS_REACT_ACT_ENVIRONMENT];`,
    },
    bundle: true,
    write: false,
    format: "iife",
    define: hostDefines(false),
    plugins: hostPlugins(),
  });
  const code = result.outputFiles[0]?.text;
  if (!code) throw Error("Missing bundle");
  const globals: { result?: number[] } = {};
  runInNewContext(code, globals);
  expect(globals.result).toEqual([1, 2, 3, 4, 5]);
});

scenario("focus-keyboard", (runtime) => {
  const modifiers = {
    control: false,
    alt: false,
    shift: true,
    platform: false,
    function: false,
  };
  const calls: unknown[] = [];
  runtime.api.pressable({
    style: { padding: 4 },
    focusStyle: { paddingTop: 8 },
    onFocus: () => calls.push("old"),
    onBlur: () => calls.push("old"),
    onKeyDown: () => calls.push("old"),
    onKeyUp: () => calls.push("old"),
  });
  runtime.drain();
  expect(runtime.batches[0]?.ops[0]).toEqual({
    op: "create",
    id: 65536,
    kind: {
      view: {
        style: { padding: [4, 4, 4, 4] },
        focus_style: { padding: [8, 4, 4, 4] },
        focusable: true,
        accessibility: { role: "button" },
      },
    },
  });
  const props = {
    style: { padding: 4 },
    focusStyle: { paddingTop: 10 },
    onFocus: () => calls.push("focus"),
    onBlur: () => calls.push("blur"),
    onKeyDown: (event: unknown) => calls.push(event),
    onKeyUp: (event: unknown) => calls.push(event),
  };
  runtime.api.pressable(props);
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { focus_style: { set: { padding: [10, 4, 4, 4] } } },
    },
  ]);
  for (const kind of ["focus", "blur"] as const)
    runtime.event({ node: 65536, kind, priority: "discrete" });
  runtime.event({
    node: 65536,
    kind: "key_down",
    key: "a",
    modifiers,
    repeat: true,
    priority: "discrete",
  });
  runtime.event({
    node: 65536,
    kind: "key_up",
    key: "a",
    modifiers,
    priority: "discrete",
  });
  expect(calls).toEqual([
    "focus",
    "blur",
    { key: "a", modifiers, repeat: true },
    { key: "a", modifiers },
  ]);
  runtime.api.pressable({ ...props, hidden: true });
  runtime.drain();
  runtime.event({ node: 65536, kind: "blur", priority: "discrete" });
  expect(calls).toHaveLength(5);
  runtime.api.pressable({ focusable: false });
  runtime.drain();
  runtime.event({ node: 65536, kind: "focus", priority: "discrete" });
  runtime.api.unmount();
  runtime.drain();
  runtime.event({ node: 65536, kind: "blur", priority: "discrete" });
  runtime.event({
    node: 65536,
    kind: "key_down",
    key: "a",
    modifiers,
    repeat: false,
    priority: "discrete",
  });
  expect(calls).toHaveLength(5);
});

scenario("list-mount", (runtime) => {
  runtime.api.virtualList(["a", "b", "c"]);
  runtime.drain();
});
scenario("list-insert", (runtime) => {
  runtime.api.virtualList(["a", "c"]);
  runtime.drain();
  runtime.api.virtualList(["a", "b", "c"]);
  runtime.drain();
  expect(runtime.batches[1]?.ops.some((op) => op.op === "insert")).toBe(true);
});
scenario("list-remove", (runtime) => {
  runtime.api.virtualList(["a", "b", "c"]);
  runtime.drain();
  runtime.api.virtualList(["a", "c"]);
  runtime.drain();
  expect(runtime.batches[1]?.ops.some((op) => op.op === "remove")).toBe(true);
});
scenario("list-move", (runtime) => {
  runtime.api.virtualList(["a", "b", "c", "d"]);
  runtime.drain();
  runtime.api.virtualList(["a", "c", "b", "d"]);
  runtime.drain();
  expect(runtime.batches[1]?.ops.map((op) => op.op)).toEqual([
    "remove",
    "insert",
  ]);
});
scenario("list-extent", (runtime) => {
  runtime.api.virtualList(["a"]);
  runtime.drain();
  runtime.api.virtualList(["a"], 50);
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { list: { set: { axis: "vertical", item_extent: 50 } } },
    },
  ]);
});

test.each(
  [10, 1000, 10000].flatMap((count) =>
    [false, true].map((decorated) => ({ count, decorated })),
  ),
)(
  "removing the first of $count List rows (decorated=$decorated) permits later commits",
  ({ count, decorated }) => {
    const runtime = realm(script);
    const rows = Array.from({ length: count }, (_, index) => String(index));
    runtime.api.virtualList(rows, 36, decorated);
    runtime.drain();
    expect(runtime.errors).toEqual([]);
    runtime.api.virtualList(rows.slice(1), 36, decorated);
    runtime.drain();
    expect(runtime.errors).toEqual([]);
    expect(runtime.batches[1]?.ops.map((op) => op.op)).toEqual([
      "remove",
      "destroy",
    ]);
    runtime.api.text("Semantics");
    runtime.drain();
    expect(runtime.errors).toEqual([]);
    expect(runtime.batches).toHaveLength(3);
  },
  // The 10k cases mount real React trees (~0.7 s idle, past 5 s at load 28); the
  // timeout only catches hangs, so it must not track machine load.
  60_000,
);

test("ScrollView publishes accessibility on the viewport and patches canonically", () => {
  const runtime = realm(script);
  runtime.api.scrollAccessibility({
    accessibilityLabel: "Viewport",
    "aria-label": "Contents",
    accessibilityRole: "list",
    accessibilityHint: "Scroll",
    accessibilityState: { busy: true },
  });
  runtime.drain();
  const creates = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && "view" in op.kind ? [op.kind.view] : [],
  );
  expect(creates?.[0]?.accessibility).toEqual({
    label: "Contents",
    role: "list",
    hint: "Scroll",
    state: { busy: true },
  });
  expect(creates?.[1]).not.toHaveProperty("accessibility");
  runtime.api.scrollAccessibility({
    "aria-label": "Contents",
    accessibilityRole: "list",
    accessibilityHint: "Scroll",
    accessibilityState: { busy: true, disabled: false },
  });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.scrollAccessibility({ "aria-hidden": true });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { accessibility: { set: { hidden: true } } },
    },
  ]);
  runtime.api.scrollAccessibility({});
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { accessibility: "reset" } },
  ]);
});

test("List item accessibility labels wrapper rows and equal callback results send nothing", () => {
  const runtime = realm(script);
  runtime.api.rowAccessibility("Row ");
  runtime.drain();
  const creates = runtime.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && "view" in op.kind ? [op.kind.view.accessibility] : [],
  );
  expect(creates).toEqual([
    undefined,
    { role: "button", label: "Row a", state: { selected: true } },
    { role: "button", label: "Row b", state: { selected: false } },
  ]);
  runtime.api.rowAccessibility("Row ");
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.rowAccessibility("Item ");
  runtime.drain();
  expect(runtime.batches[1]?.ops).toMatchObject([
    { op: "patch", props: { accessibility: { set: { label: "Item a" } } } },
    { op: "patch", props: { accessibility: { set: { label: "Item b" } } } },
  ]);
});

scenario("list-estimate", (runtime) => {
  runtime.api.virtualList(["a"], 40, false, true);
  runtime.drain();
  runtime.api.virtualList(["a"], 50, false, true);
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { list: { set: { axis: "vertical", estimated_item_extent: 50 } } },
    },
  ]);
  runtime.api.virtualList(["a"], 50, false, true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
});

for (const field of ["transitionDuration", "transitionEasing"] as const) {
  test(`changing only ${field} emits one patch and unchanged emits none`, () => {
    const runtime = realm(script);
    const before = field === "transitionDuration" ? 100 : "ease_in";
    const after = field === "transitionDuration" ? 200 : "ease_out";
    runtime.api.props({ [field]: before });
    runtime.drain();
    runtime.api.props({ [field]: after });
    runtime.drain();
    expect(runtime.batches).toHaveLength(2);
    const wireField =
      field === "transitionDuration"
        ? "transition_duration"
        : "transition_easing";
    expect(runtime.batches[1]?.ops).toEqual([
      {
        op: "patch",
        id: 65536,
        props: { style: { set: { [wireField]: after } } },
      },
    ]);
    runtime.api.props({ [field]: after });
    runtime.drain();
    expect(runtime.batches).toHaveLength(2);
  });
}

test("production host forwarding reuses React-owned props", async () => {
  const result = await build({
    stdin: {
      contents: `import {View, Text, Image} from './src/index.ts';
        const props = Object.freeze({accessibilityLabel:'row', style:{height:36}});
        for (const component of [View, Text, Image]) {
          const element = component(props);
          if (element.props !== props) throw new Error('host forwarding copied props');
        }`,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    define: hostDefines(true),
    plugins: hostPlugins(),
  });
  const output = result.outputFiles[0]?.text;
  if (!output) throw new Error("Missing forwarding test bundle");
  runInNewContext(output);
});

test("List fixed and estimated mode switches emit exactly one list patch each", () => {
  const runtime = realm(script);
  runtime.api.virtualList(["a", "b"], 40, false, false);
  runtime.drain();
  for (const [index, estimated] of [true, false].entries()) {
    runtime.api.virtualList(["a", "b"], 40, false, estimated);
    runtime.drain();
    expect(runtime.batches).toHaveLength(index + 2);
    expect(runtime.batches[index + 1]?.ops).toEqual([
      {
        op: "patch",
        id: 65536,
        props: {
          list: {
            set: {
              axis: "vertical",
              ...(estimated
                ? { estimated_item_extent: 40 }
                : { item_extent: 40 }),
            },
          },
        },
      },
    ]);
    runtime.api.virtualList(["a", "b"], 40, false, estimated);
    runtime.drain();
    expect(runtime.batches).toHaveLength(index + 2);
  }
});

scenario("selectable", (runtime) => {
  runtime.api.selectable();
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  const created = runtime.batches[0]?.ops.filter((op) => op.op === "create");
  expect(created?.[0]).toMatchObject({ kind: { text: {} } });
  expect(created?.[1]).toMatchObject({ kind: { text: { selectable: true } } });
  runtime.api.selectable(false);
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.selectable(true);
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: 65536, props: { selectable: { set: true } } },
  ]);
  runtime.api.selectable(true);
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  runtime.api.selectable(false);
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { selectable: "reset" } },
  ]);
  runtime.api.selectable();
  runtime.drain();
  expect(runtime.batches).toHaveLength(3);
});

scenario("text-line-limit", (runtime) => {
  runtime.api.textLines({ numberOfLines: 1, ellipsizeMode: "middle" });
  runtime.drain();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: { text: { number_of_lines: 1, ellipsize_mode: "middle" } },
  });
  expect(runtime.batches[0]?.ops[1]).toMatchObject({
    kind: { text: { number_of_lines: 2, ellipsize_mode: "head" } },
  });
  runtime.api.textLines({ numberOfLines: 1, ellipsizeMode: "middle" });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.textLines({ numberOfLines: 3, ellipsizeMode: "clip" });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { number_of_lines: { set: 3 }, ellipsize_mode: { set: "clip" } },
    },
  ]);
  runtime.api.textLines({});
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { number_of_lines: "reset", ellipsize_mode: "reset" },
    },
  ]);
});

for (const props of [
  ...[0, -1, 1.5, 65536, Infinity, NaN, "1", null].map((numberOfLines) => ({
    numberOfLines,
  })),
  ...["Tail", "invalid", 1, null].map((ellipsizeMode) => ({ ellipsizeMode })),
])
  test(`Text line props reject ${JSON.stringify(props)}`, () => {
    const runtime = realm(script);
    runtime.api.textLines(props);
    runtime.drain();
    expect(runtime.batches).toEqual([]);
    expect(
      runtime.errors
        .flat()
        .some((error) => String(error).includes("TypeError")),
    ).toBe(true);
  });

scenario("window-drag-wire", (app) => {
  app.api.dndView({ windowDrag: true });
  app.drain();
  expect(app.batches[0]?.ops).toContainEqual({
    op: "create",
    id: 65536,
    kind: { view: { window_drag: true } },
  });
  const mounted = app.batches.length;
  app.api.dndView({ windowDrag: true });
  app.drain();
  expect(app.batches).toHaveLength(mounted);
  app.api.dndView({});
  app.drain();
  expect(app.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: { window_drag: "reset" },
  });
  app.api.dndView({ windowDrag: true });
  app.drain();
  expect(app.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: 65536,
    props: { window_drag: { set: true } },
  });
});

scenario("focus-ring-wire", (app) => {
  app.api.dndView({ focusRing: true });
  app.drain();
  expect(app.batches[0]?.ops).toContainEqual({
    op: "create",
    id: 65536,
    kind: { view: { focus_ring: true } },
  });
  const mounted = app.batches.length;
  app.api.dndView({ focusRing: true });
  app.drain();
  expect(app.batches).toHaveLength(mounted);
  app.api.dndView({ focusRing: false });
  app.drain();
  expect(app.batches.at(-1)?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_ring: "reset" } },
  ]);
  const reset = app.batches.length;
  app.api.dndView({});
  app.drain();
  expect(app.batches).toHaveLength(reset);
  app.api.dndView({ focusRing: true });
  app.drain();
  expect(app.batches.at(-1)?.ops).toEqual([
    { op: "patch", id: 65536, props: { focus_ring: { set: true } } },
  ]);
});

test("literal combobox links emit create, set, reset and no equal patch", () => {
  const runtime = realm(script);
  runtime.api.input({ combobox: {} });
  runtime.drain();
  expect(runtime.batches[0]?.ops).toContainEqual(
    expect.objectContaining({
      op: "create",
      kind: { text_input: { combobox: {}, focusable: true, frame: true } },
    }),
  );
  runtime.api.input({ combobox: {} });
  runtime.drain();
  expect(runtime.batches).toHaveLength(1);
  runtime.api.input({ combobox: { list: 65536, button: 65537 } });
  runtime.drain();
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: { combobox: { set: { list: 65536, button: 65537 } } },
    },
  ]);
  runtime.api.input({ combobox: { button: 65537, list: 65536 } });
  runtime.drain();
  expect(runtime.batches).toHaveLength(2);
  runtime.api.input({});
  runtime.drain();
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { combobox: "reset" } },
  ]);
  expect(runtime.errors).toEqual([]);
});
