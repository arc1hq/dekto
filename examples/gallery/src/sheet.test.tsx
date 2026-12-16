import { expect, test } from "vitest";
import {
  opsOf,
  textWrites,
} from "../../../packages/dekto/src/batch-ops.test-helper.js";
import { drawnIn } from "../../../packages/dekto/src/batch-styles.test-helper.js";
import type {
  AlertRequest,
  AlertResult,
} from "../../../packages/dekto/src/host.js";
import type { Batch } from "../../../packages/dekto/src/protocol.js";
import {
  buttonLooks,
  compileGallery,
  createGalleryRealm,
} from "./gallery.test-helper.js";

const script = await compileGallery();

/** The production gallery in a bare realm with a recording alert service. */
function realm(scheme: "light" | "dark" | null = null) {
  const alerts: AlertRequest[] = [];
  let answer: ((result: AlertResult) => void) | undefined;
  const realm = createGalleryRealm(script, {
    environment: { color_scheme: scheme },
    services: () => ({
      alert(request) {
        alerts.push(request);
        return new Promise((resolve) => {
          answer = resolve;
        });
      },
    }),
  });
  return {
    batches: realm.batches,
    caught: realm.caught,
    alerts,
    event: realm.event,
    async answer(result: AlertResult) {
      if (!answer) throw new Error("No alert is open");
      answer(result);
      // The facade settles its promise chain before the callback's update renders.
      await Promise.resolve();
      await Promise.resolve();
      realm.drain();
    },
  };
}

type Runtime = ReturnType<typeof realm>;

function allCreates(runtime: Runtime) {
  return runtime.batches.flatMap((batch) => opsOf(batch, "create"));
}

/** The latest created View or text input that carries `label`. */
function labelled(runtime: Runtime, label: string): number {
  const node = allCreates(runtime)
    .reverse()
    .find(
      (op) =>
        op.kind.view?.accessibility?.label === label ||
        op.kind.text_input?.accessibility?.label === label,
    );
  if (!node) throw new Error(`Missing gallery node: ${label}`);
  return node.id;
}

/** The nearest press target above the latest raw text `text`. */
function pressTargetOf(runtime: Runtime, text: string): number {
  const parents = new Map<number, number>();
  const pressable = new Set<number>();
  for (const batch of runtime.batches)
    for (const op of batch.ops) {
      if (op.op === "append" || op.op === "insert")
        parents.set(op.child, op.parent);
      if (op.op === "create" && op.kind.view?.press) pressable.add(op.id);
    }
  const raw = allCreates(runtime)
    .reverse()
    .find((op) => op.kind.raw === text);
  if (!raw) throw new Error(`Missing text: ${text}`);
  for (let node = parents.get(raw.id); node !== undefined; ) {
    if (pressable.has(node)) return node;
    node = parents.get(node);
  }
  throw new Error(`No press target above: ${text}`);
}

function press(runtime: Runtime, node: number) {
  runtime.event({ node, kind: "press", priority: "discrete" });
}

/** Created sheet layers of `batch`. */
function sheets(batch: Batch | undefined) {
  return opsOf(batch, "create").filter((op) => {
    const layer = op.kind.view?.layer;
    return layer !== undefined && "sheet" in layer;
  });
}

/** Opens the sheet and returns its layer, checking it arrives in one batch. */
function openSheet(runtime: Runtime): number {
  const before = runtime.batches.length;
  press(runtime, labelled(runtime, "Show sheet"));
  expect(runtime.batches).toHaveLength(before + 1);
  const [layer, ...rest] = sheets(runtime.batches.at(-1));
  if (!layer || rest.length) throw new Error("expected exactly one sheet");
  return layer.id;
}

/** The gallery's tall-content block height, in points. */
const TALL_CONTENT_HEIGHT = 1_200;

const STATUS = "Name: Untitled · Last close: ";

/** What the status line adds when native reports the dismissal. */
const DISMISSED = { op: "append_text", text: " · dismissed" };

test("Sheet card renders after the Alert card without mounting its sheet", () => {
  const runtime = realm();
  expect(runtime.batches).toHaveLength(1);
  const first = JSON.stringify(runtime.batches[0]);
  expect(first).toContain("38 · Sheet");
  expect(first).toContain(`${STATUS}none`);
  // Card 38 follows card 21 in the second column.
  expect(first.indexOf("38 · Sheet")).toBeGreaterThan(
    first.indexOf("21 · Alert"),
  );
  expect(first.indexOf("38 · Sheet")).toBeLessThan(
    first.indexOf("22 · Button"),
  );
  expect(sheets(runtime.batches[0])).toEqual([]);
  expect(first).not.toContain("Rename document");
  expect(first).not.toContain("Document name");
  expect(runtime.caught).toEqual([]);
});

test("Show sheet sends one batch with a labelled root sheet layer and its controls", () => {
  const runtime = realm();
  const layer = openSheet(runtime);
  const batch = runtime.batches.at(-1);
  const created = opsOf(batch, "create").find((op) => op.id === layer);
  expect(created?.kind.view).toMatchObject({
    layer: { sheet: { open: true } },
    accessibility: { role: "dialog", label: "Rename document" },
    style: {
      border_radius: 26,
      border_width: 1,
      padding: [19, 19, 19, 19],
      width: { points: 360 },
    },
  });
  expect(opsOf(batch, "append")).toContainEqual({
    op: "append",
    parent: 0,
    child: layer,
  });
  const text = JSON.stringify(batch);
  for (const expected of [
    "Rename document",
    "Document name",
    "Sheet size",
    "Show alert…",
    "Alert: none",
    "Cancel",
    "Done",
  ])
    expect(text).toContain(expected);
  expect(text).not.toContain("Top of 1,200 pt content");
  expect(runtime.caught).toEqual([]);
});

test("Cancel closes with open:false and the status records dismissal after native dismiss", () => {
  const runtime = realm();
  const layer = openSheet(runtime);
  runtime.event({
    node: labelled(runtime, "Document name"),
    kind: "change_text",
    priority: "discrete",
    text: "Plan",
    revision: 1,
    selection: { anchor: 4, head: 4 },
    composing: null,
    sync: false,
  });
  const before = runtime.batches.length;
  press(runtime, labelled(runtime, "Cancel"));
  expect(runtime.batches).toHaveLength(before + 1);
  const closing = runtime.batches.at(-1);
  expect(opsOf(closing, "patch")).toContainEqual({
    op: "patch",
    id: layer,
    props: { layer: { set: { sheet: { open: false } } } },
  });
  // The layer stays until native reports the end of its exit fade.
  expect(opsOf(closing, "destroy")).toEqual([]);
  expect(JSON.stringify(closing)).toContain(`${STATUS}Cancel`);
  expect(JSON.stringify(closing)).not.toContain("dismissed");
  runtime.event({ node: layer, kind: "dismiss", priority: "discrete" });
  expect(runtime.batches).toHaveLength(before + 3);
  expect(runtime.batches.at(-2)?.ops).toContainEqual({
    op: "destroy",
    id: layer,
  });
  expect(textWrites(runtime.batches.at(-1))).toMatchObject([DISMISSED]);
  expect(runtime.caught).toEqual([]);
});

test("Done renames, closes, and reopening clears the dismissed mark", () => {
  const runtime = realm();
  const layer = openSheet(runtime);
  runtime.event({
    node: labelled(runtime, "Document name"),
    kind: "change_text",
    priority: "discrete",
    text: "Plan",
    revision: 1,
    selection: { anchor: 4, head: 4 },
    composing: null,
    sync: false,
  });
  press(runtime, labelled(runtime, "Done"));
  const closing = runtime.batches.at(-1);
  expect(opsOf(closing, "patch")).toContainEqual({
    op: "patch",
    id: layer,
    props: { layer: { set: { sheet: { open: false } } } },
  });
  expect(JSON.stringify(closing)).toContain("Name: Plan · Last close: Done");
  runtime.event({ node: layer, kind: "dismiss", priority: "discrete" });
  expect(textWrites(runtime.batches.at(-1))).toMatchObject([DISMISSED]);
  const reopened = openSheet(runtime);
  expect(reopened).not.toBe(layer);
  const status = JSON.stringify(runtime.batches.at(-1));
  expect(status).toContain("Name: Plan · Last close: Done");
  expect(status).not.toContain("dismissed");
  expect(runtime.caught).toEqual([]);
});

test("the name field submits nothing, so that Return in it is the default button's", () => {
  const runtime = realm();
  openSheet(runtime);
  const field = allCreates(runtime).find(
    ({ id }) => id === labelled(runtime, "Document name"),
  );
  expect(field?.kind.text_input).toBeDefined();
  expect(field?.kind.text_input).not.toHaveProperty("submit");
});

test("Cancel is the Mac's grey button beside the accent Done, which answers Return", () => {
  const runtime = realm();
  openSheet(runtime);
  expect(buttonLooks(runtime.batches.at(-1))).toMatchObject({
    Cancel: { face: "fill", title: "label", isDefault: false },
    Done: { face: "accent", isDefault: true },
  });
});

test("request_close from Escape or Cmd+. closes the sheet and records the key path", () => {
  const runtime = realm();
  const layer = openSheet(runtime);
  const before = runtime.batches.length;
  runtime.event({ node: layer, kind: "request_close", priority: "discrete" });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(opsOf(runtime.batches.at(-1), "patch")).toContainEqual({
    op: "patch",
    id: layer,
    props: { layer: { set: { sheet: { open: false } } } },
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    `${STATUS}Escape or Cmd+.`,
  );
  runtime.event({ node: layer, kind: "dismiss", priority: "discrete" });
  expect(textWrites(runtime.batches.at(-1))).toMatchObject([DISMISSED]);
  expect(runtime.caught).toEqual([]);
});

test("Tall content adds a 1,200 pt block to the next sheet only", () => {
  const runtime = realm();
  const before = runtime.batches.length;
  press(runtime, pressTargetOf(runtime, "Tall content"));
  // Toggling while closed mounts no sheet.
  expect(runtime.batches).toHaveLength(before + 1);
  expect(sheets(runtime.batches.at(-1))).toEqual([]);
  openSheet(runtime);
  const batch = runtime.batches.at(-1);
  const text = JSON.stringify(batch);
  expect(text).toContain("Top of 1,200 pt content");
  expect(text).toContain("Bottom of 1,200 pt content");
  expect(
    opsOf(batch, "create").some((op) => {
      const height = op.kind.view?.style?.height;
      return typeof height === "object" && "points" in height
        ? height.points === TALL_CONTENT_HEIGHT &&
            op.kind.view?.style?.shrink === 0
        : false;
    }),
  ).toBe(true);
  expect(
    opsOf(batch, "create").some(
      (op) =>
        op.kind.view?.scroll === "vertical" &&
        op.kind.view?.style?.shrink === 1,
    ),
  ).toBe(true);
  expect(runtime.caught).toEqual([]);
});

test("Show alert… opens the native alert over the open sheet", async () => {
  const runtime = realm();
  openSheet(runtime);
  const before = runtime.batches.length;
  press(runtime, labelled(runtime, "Show alert…"));
  expect(runtime.alerts).toHaveLength(1);
  expect(runtime.alerts[0]).toMatchObject({ title: "Alert over a sheet" });
  expect(runtime.batches).toHaveLength(before);
  await runtime.answer({ kind: "button", index: 0 });
  const update = JSON.stringify(runtime.batches.at(-1));
  expect(update).toContain("Alert: OK");
  // The sheet stays open under the alert.
  expect(update).not.toContain('"open":false');
  expect(runtime.caught).toEqual([]);
});

test.each([
  ["light", [255, 255, 255, 255], [29, 27, 22, 255]],
  ["dark", [30, 30, 30, 255], [241, 243, 245, 255]],
] as const)(
  "the %s sheet heading contrasts with the panel",
  (scheme, panel, ink) => {
    const runtime = realm(scheme);
    const layer = openSheet(runtime);
    const batch = runtime.batches.at(-1);
    const created = opsOf(batch, "create");
    expect(
      drawnIn(created.find((op) => op.id === layer)?.kind.view?.style, scheme),
    ).toMatchObject({ background: panel });
    const heading = created.find((op) => op.kind.text?.style?.font_size === 15);
    expect(heading?.kind.text?.style?.color).toEqual(ink);
    expect(runtime.caught).toEqual([]);
  },
);
