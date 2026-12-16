import { expect, test } from "vitest";
import {
  opsOf,
  textWrites,
} from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type {
  Batch,
  EnvironmentSnapshot,
} from "../../../packages/dekto/src/protocol.js";
import { startupEnvironment } from "../../../packages/dekto/src/realm.test-helper.js";
import {
  buttonLooks,
  compileGallery,
  createGalleryRealm,
  typed,
  windowOps,
} from "./gallery.test-helper.js";

// Card 45 opens real `<Window>`s from the production gallery bundle, so these tests see
// the batches native would receive; native's events and samples are posted directly.
const script = await compileGallery();

/** The window the card shows when opened, as `open_window` declares it. */
const SETTINGS = {
  width: 420,
  height: 260,
  resizable: false,
  titlebar: { transparent: { height: 52 } },
};
const DOCUMENT = { width: 520, height: 360, min_width: 360, min_height: 240 };
const EXPORT = { width: 360, height: 180, resizable: false, closable: false };

/**
 * The gallery with the card's windows all closed, in a realm whose host keeps one
 * environment snapshot per root, as native does with several windows.
 */
function gallery(code = script) {
  const snapshots = new Map([[0, startupEnvironment()]]);
  let listener: ((snapshot: EnvironmentSnapshot) => void) | undefined;
  const realm = createGalleryRealm(code, {
    services: () => ({
      getEnvironment(root = 0) {
        const snapshot = snapshots.get(root);
        if (!snapshot) throw new Error(`No environment for root ${root}`);
        return snapshot;
      },
      listenEnvironment(callback: (snapshot: EnvironmentSnapshot) => void) {
        listener = callback;
      },
    }),
  });
  const runtime = {
    batches: realm.batches,
    caught: realm.caught,
    errors: realm.errors,
    warnings: realm.warnings,
    /** The batches committed since `before` batches had been. */
    since: (before: number) => realm.batches.slice(before),
    /** Presses the View labelled `label` under `root` (the main window is 0). */
    press(label: string, root = 0) {
      realm.event({
        node: labelledIn(realm.batches, root, label),
        kind: "press",
        priority: "discrete",
      });
    },
    /** Presses the nearest press target above the raw text `text` under `root`. */
    pressText(text: string, root: number) {
      realm.event({
        node: pressTargetAbove(realm.batches, root, text),
        kind: "press",
        priority: "discrete",
      });
    },
    /** The user asks to close window `root`: its close button, Cmd-W or Close. */
    requestClose(root: number) {
      realm.event({ node: root, kind: "request_close", priority: "discrete" });
    },
    /** Native reports that window `root` became key. */
    becameKey(root: number) {
      realm.event({ node: root, kind: "window_key", priority: "discrete" });
    },
    /** Types `text` into the field labelled `label` under `root`. */
    type(root: number, label: string, text: string) {
      realm.event(typed(labelledIn(realm.batches, root, label), text, 1));
    },
    /** Native samples window `root` with `change`, at that root's next revision. */
    sample(root: number, change: Partial<EnvironmentSnapshot>) {
      const snapshot = startupEnvironment({
        ...change,
        root,
        revision: (snapshots.get(root)?.revision ?? 0) + 1,
      });
      snapshots.set(root, snapshot);
      listener?.(snapshot);
      realm.drain();
    },
  };
  return runtime;
}

type Gallery = ReturnType<typeof gallery>;

/** Each node's parent, over every append and insert of `batches`. */
function parents(batches: readonly Batch[]): Map<number, number> {
  const parent = new Map<number, number>();
  for (const batch of batches)
    for (const op of batch.ops)
      if (op.op === "append" || op.op === "insert")
        parent.set(op.child, op.parent);
  return parent;
}

/** The root `node` hangs under; a detached node is its own. */
function rootOf(batches: readonly Batch[], node: number): number {
  const parent = parents(batches);
  let at = node;
  for (let up = parent.get(at); up !== undefined; up = parent.get(at)) at = up;
  return at;
}

/** The create ops of `batches`, latest first. */
function createdLatestFirst(batches: readonly Batch[]) {
  return batches.flatMap((batch) => opsOf(batch, "create")).reverse();
}

/**
 * The latest View or field created under window `root` whose accessibility label is
 * `label`. Throws "Missing <label> in window <root>" when there is none.
 */
function labelledIn(
  batches: readonly Batch[],
  root: number,
  label: string,
): number {
  for (const op of createdLatestFirst(batches)) {
    const accessibility =
      op.kind.view?.accessibility ?? op.kind.text_input?.accessibility;
    if (accessibility?.label === label && rootOf(batches, op.id) === root)
      return op.id;
  }
  throw new Error(`Missing ${label} in window ${root}`);
}

/** The nearest View with a press handler above the latest raw `text` under `root`. */
function pressTargetAbove(
  batches: readonly Batch[],
  root: number,
  text: string,
): number {
  const pressable = new Set(
    createdLatestFirst(batches).flatMap((op) =>
      op.kind.view?.press ? [op.id] : [],
    ),
  );
  const parent = parents(batches);
  const raw = createdLatestFirst(batches).find(
    (op) => "raw" in op.kind && op.kind.raw === text,
  );
  if (!raw || rootOf(batches, raw.id) !== root)
    throw new Error(`Missing text ${text} in window ${root}`);
  for (let node = parent.get(raw.id); node !== undefined; ) {
    if (pressable.has(node)) return node;
    node = parent.get(node);
  }
  throw new Error(`No press target above ${text}`);
}

/** The `window` declaration `batch` sends for `root`, if any. */
function title(batch: Batch | undefined, root: number) {
  return opsOf(batch, "window").find((op) => op.root === root);
}

/** Whether `batches` hold `text` anywhere, as a created or changed raw text. */
function says(batches: readonly (Batch | undefined)[], text: string): boolean {
  return JSON.stringify(batches).includes(JSON.stringify(text));
}

/** Each text change of `batches` as [root, what is written], sorted. */
function textChanges(all: readonly Batch[], batches: readonly Batch[]) {
  return batches
    .flatMap((batch) => textWrites(batch))
    .map((op) => [rootOf(all, op.id), op.text])
    .sort();
}

/**
 * Runs `action` and returns the batches it committed: the first opens or closes the
 * windows, and a second may follow in the same task, when the window that is key
 * changed and the card's key facts follow it.
 */
function committed(runtime: Gallery, action: () => void): Batch[] {
  const before = runtime.batches.length;
  action();
  const batches = runtime.since(before);
  expect(batches.length).toBeGreaterThan(0);
  expect(batches.length).toBeLessThanOrEqual(2);
  expect(windowOps(...batches.slice(1))).toEqual([]);
  return batches;
}

/** Opens `count` documents, one press each. */
function newDocuments(runtime: Gallery, count: number): void {
  for (let index = 0; index < count; index++) runtime.press("New document");
}

test("the Windows card mounts with every window closed and the main window key", () => {
  const runtime = gallery();
  expect(runtime.batches).toHaveLength(1);
  expect(says(runtime.batches, "45 · Windows")).toBe(true);
  expect(windowOps(...runtime.batches)).toEqual([]);
  expect(says(runtime.batches, "Key window")).toBe(true);
  expect(says(runtime.batches, "Open: none · Last close: none")).toBe(true);
  expect(says(runtime.batches, "Refused: none")).toBe(true);
  expect(runtime.caught).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

test("Settings… opens a fixed-size transparent-titlebar window in one batch, opened first, filled and titled", () => {
  const runtime = gallery();
  const [batch, ...rest] = committed(runtime, () => runtime.press("Settings…"));
  expect(batch?.ops[0]).toEqual({
    op: "open_window",
    root: 1,
    window: SETTINGS,
  });
  expect(windowOps(batch)).toHaveLength(1);
  expect(title(batch, 1)).toEqual({
    op: "window",
    root: 1,
    title: "Settings",
    edited: false,
  });
  // Its content is in its own root, filled by the same batch: the toolbar first.
  const toolbar = labelledIn(runtime.batches, 1, "Settings toolbar");
  expect(opsOf(batch, "append").find((op) => op.parent === 1)?.child).toBe(
    toolbar,
  );
  labelledIn(runtime.batches, 1, "Document text size");
  // Before its first sample the window reads its declared size, and it is key.
  expect(says([batch], "420 × 260 pt · @1x")).toBe(true);
  expect(says([batch], "Open: Settings · Last close: none")).toBe(true);
  expect(textChanges(runtime.batches, rest)).toEqual([[0, "Not key"]]);
  expect(runtime.errors).toEqual([]);
});

test("a sample with traffic lights moves the Settings toolbar's items clear of them", () => {
  const runtime = gallery();
  runtime.press("Settings…");
  const toolbar = labelledIn(runtime.batches, 1, "Settings toolbar");
  const created = createdLatestFirst(runtime.batches).find(
    (op) => op.id === toolbar,
  );
  // Before any sample there are none: the bar's own 8 pt inset.
  expect(created?.kind.view?.style?.padding).toEqual([0, 8, 0, 8]);
  const changed = committed(runtime, () =>
    runtime.sample(1, {
      titlebar: { style: "transparent", height: 52, leading: 78 },
      window: { width: 420, height: 260, scale: 2, font_scale: 1 },
    }),
  );
  expect(changed).toHaveLength(1);
  const patch = opsOf(changed[0], "patch").find((op) => op.id === toolbar);
  expect(patch?.props.style).toEqual({
    set: expect.objectContaining({ padding: [0, 8, 0, 78] }),
  });
  expect(textChanges(runtime.batches, changed)).toEqual([
    [1, "420 × 260 pt · @2x"],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("closing Settings by request empties its root and closes it last in one batch; the main window is key again", () => {
  const runtime = gallery();
  runtime.press("Settings…");
  const [batch, ...rest] = committed(runtime, () => runtime.requestClose(1));
  expect(batch?.ops.at(-1)).toEqual({ op: "close_window", root: 1 });
  expect(windowOps(batch)).toHaveLength(1);
  expect(opsOf(batch, "remove").some((op) => op.parent === 1)).toBe(true);
  expect(says([batch], "Open: none · Last close: Settings")).toBe(true);
  expect(textChanges(runtime.batches, rest)).toEqual([[0, "Key window"]]);
  expect(runtime.errors).toEqual([]);
});

test("the Settings Picker opens its menu in the Settings window, and its choice resizes every document's text", () => {
  const runtime = gallery();
  newDocuments(runtime, 1);
  runtime.press("Settings…");
  const field = labelledIn(runtime.batches, 1, "Draft 1 text");
  const [opening] = committed(runtime, () =>
    runtime.press("Document text size", 2),
  );
  const layers = opsOf(opening, "create").filter(
    (op) => op.kind.view?.layer !== undefined,
  );
  expect(layers).toHaveLength(1);
  expect(rootOf(runtime.batches, layers[0]?.id ?? -1)).toBe(2);
  const changed = committed(runtime, () => runtime.pressText("Large", 2));
  const patch = changed
    .flatMap((batch) => opsOf(batch, "patch"))
    .find((op) => op.id === field);
  expect(patch?.props.style).toEqual({
    set: expect.objectContaining({ font_size: 17 }),
  });
  expect(runtime.errors).toEqual([]);
});

test("two documents open as two resizable windows with a minimum size, each titled; the last opened is key", () => {
  const runtime = gallery();
  const first = committed(runtime, () => runtime.press("New document"));
  const second = committed(runtime, () => runtime.press("New document"));
  expect(windowOps(...first)).toEqual([
    { op: "open_window", root: 1, window: DOCUMENT },
  ]);
  expect(windowOps(...second)).toEqual([
    { op: "open_window", root: 2, window: DOCUMENT },
  ]);
  expect(first[0]?.ops[0]?.op).toBe("open_window");
  expect(second[0]?.ops[0]?.op).toBe("open_window");
  expect(title(first[0], 1)?.title).toBe("Draft 1");
  expect(title(second[0], 2)?.title).toBe("Draft 2");
  expect(says(second, "Open: Draft 1, Draft 2 · Last close: none")).toBe(true);
  // Draft 2 opened last, so it is key and Draft 1 is not any more.
  expect(textChanges(runtime.batches, second.slice(1))).toEqual([
    [1, "Not key"],
  ]);
  labelledIn(runtime.batches, 1, "Draft 1 text");
  labelledIn(runtime.batches, 2, "Draft 2 text");
  expect(runtime.errors).toEqual([]);
});

test("New document in a document's window opens the next document, as the card's button does", () => {
  const runtime = gallery();
  newDocuments(runtime, 1);
  const opening = committed(runtime, () => runtime.press("New document", 1));
  expect(windowOps(...opening)).toEqual([
    { op: "open_window", root: 2, window: DOCUMENT },
  ]);
  expect(title(opening[0], 2)?.title).toBe("Draft 2");
  expect(runtime.errors).toEqual([]);
});

test("window_key moves the key window between documents and back to the main one", () => {
  const runtime = gallery();
  newDocuments(runtime, 2);
  let changed = committed(runtime, () => runtime.becameKey(1));
  expect(textChanges(runtime.batches, changed)).toEqual([
    [1, "Key window"],
    [2, "Not key"],
  ]);
  changed = committed(runtime, () => runtime.becameKey(0));
  expect(textChanges(runtime.batches, changed)).toEqual([
    [0, "Key window"],
    [1, "Not key"],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("each document follows its own window's size; the other windows keep theirs", () => {
  const runtime = gallery();
  newDocuments(runtime, 2);
  const changed = committed(runtime, () =>
    runtime.sample(1, {
      window: { width: 640.4, height: 400, scale: 2, font_scale: 1 },
    }),
  );
  expect(textChanges(runtime.batches, changed)).toEqual([
    [1, "640 × 400 pt · @2x"],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("typing marks a document edited in its title, Save clears it, and a saved document closes on request", () => {
  const runtime = gallery();
  newDocuments(runtime, 1);
  runtime.type(1, "Draft 1 text", "Hello");
  expect(title(runtime.batches.at(-1), 1)).toEqual({
    op: "window",
    root: 1,
    title: "Draft 1",
    edited: true,
  });
  runtime.press("Save", 1);
  expect(title(runtime.batches.at(-1), 1)).toEqual({
    op: "window",
    root: 1,
    title: "Draft 1",
    edited: false,
  });
  const [closing] = committed(runtime, () => runtime.requestClose(1));
  expect(closing?.ops.at(-1)).toEqual({ op: "close_window", root: 1 });
  expect(says([closing], "Open: none · Last close: Draft 1 closed")).toBe(true);
  expect(runtime.errors).toEqual([]);
});

test("a close request on an edited document keeps it open and asks in a Modal inside its window", () => {
  const runtime = gallery();
  newDocuments(runtime, 1);
  runtime.type(1, "Draft 1 text", "Hello");
  const asking = committed(runtime, () => runtime.requestClose(1));
  expect(windowOps(...asking)).toEqual([]);
  const dialog = labelledIn(runtime.batches, 1, "Discard changes to Draft 1?");
  expect(
    opsOf(asking[0], "create").find((op) => op.id === dialog)?.kind.view?.layer,
  ).toBeDefined();
  expect(opsOf(asking[0], "append")).toContainEqual({
    op: "append",
    parent: 1,
    child: dialog,
  });
  // No default button: Return presses the focused one, which is Keep editing at first.
  expect(buttonLooks(asking[0])).toEqual({
    "Keep editing": { face: "fill", title: "label", isDefault: false },
    Discard: { face: "fill", title: "destructive", isDefault: false },
  });
  // Keep editing withdraws the dialog; the window stays.
  const kept = committed(runtime, () => runtime.press("Keep editing", 1));
  expect(windowOps(...kept)).toEqual([]);
  expect(kept.flatMap((batch) => opsOf(batch, "destroy"))).toContainEqual({
    op: "destroy",
    id: dialog,
  });
  // Asked again, Discard closes it: the dialog goes with the window's content.
  runtime.requestClose(1);
  const [closing] = committed(runtime, () => runtime.press("Discard", 1));
  expect(closing?.ops.at(-1)).toEqual({ op: "close_window", root: 1 });
  expect(windowOps(closing)).toHaveLength(1);
  expect(says([closing], "Open: none · Last close: Draft 1 discarded")).toBe(
    true,
  );
  expect(runtime.errors).toEqual([]);
});

test("with Ask before closing off, an edited document closes on request without a dialog", () => {
  const runtime = gallery();
  newDocuments(runtime, 1);
  runtime.press("Settings…");
  runtime.pressText("Ask before closing an edited document", 2);
  runtime.type(1, "Draft 1 text", "Hello");
  const [batch] = committed(runtime, () => runtime.requestClose(1));
  expect(windowOps(batch)).toEqual([{ op: "close_window", root: 1 }]);
  expect(
    says([batch], "Open: Settings · Last close: Draft 1 discarded unasked"),
  ).toBe(true);
  expect(runtime.errors).toEqual([]);
});

test("a document's Popover and Sheet open as layers in its own window", () => {
  const runtime = gallery();
  newDocuments(runtime, 2);
  const [info] = committed(runtime, () => runtime.press("Info", 1));
  const popover = labelledIn(runtime.batches, 1, "Draft 1 info");
  expect(
    opsOf(info, "create").find((op) => op.id === popover)?.kind.view?.layer,
  ).toBeDefined();
  expect(says([info], "0 characters")).toBe(true);
  const [sheet] = committed(runtime, () => runtime.press("Note…", 2));
  const note = labelledIn(runtime.batches, 2, "Draft 2 note");
  expect(opsOf(sheet, "append")).toContainEqual({
    op: "append",
    parent: 2,
    child: note,
  });
  expect(buttonLooks(sheet)).toMatchObject({
    Done: { face: "accent", isDefault: true },
  });
  expect(runtime.errors).toEqual([]);
});

test("Start export opens a window with no close button; a close request does nothing and Finish closes it", () => {
  const runtime = gallery();
  const opening = committed(runtime, () => runtime.press("Start export"));
  expect(windowOps(...opening)).toEqual([
    { op: "open_window", root: 1, window: EXPORT },
  ]);
  const before = runtime.batches.length;
  runtime.requestClose(1);
  expect(runtime.batches).toHaveLength(before);
  const [batch] = committed(runtime, () => runtime.press("Finish", 1));
  expect(batch?.ops.at(-1)).toEqual({ op: "close_window", root: 1 });
  expect(says([batch], "Open: none · Last close: Export finished")).toBe(true);
  expect(runtime.errors).toEqual([]);
});

test("with 15 windows open beside the main one, the next is refused in the card and the others stay open", () => {
  const runtime = gallery();
  runtime.press("Settings…");
  runtime.press("Start export");
  newDocuments(runtime, 13);
  expect(windowOps(...runtime.batches)).toHaveLength(15);
  const before = runtime.batches.length;
  runtime.press("New document");
  const refused = runtime.since(before);
  expect(windowOps(...refused)).toEqual([]);
  expect(runtime.caught).toEqual([
    new RangeError("Dekto opens at most 15 windows besides the main one"),
  ]);
  expect(
    says(
      refused,
      "Refused: Draft 14: Dekto opens at most 15 windows besides the main one",
    ),
  ).toBe(true);
  const thirteen = Array.from(
    { length: 13 },
    (_, index) => `Draft ${index + 1}`,
  ).join(", ");
  expect(
    textChanges(runtime.batches, refused.slice(-1)).map(([, text]) => text),
  ).toContain(`Open: Settings, ${thirteen}, Export · Last close: none`);
  // Closing one makes room again.
  runtime.requestClose(3);
  const opening = committed(runtime, () => runtime.press("New document"));
  expect(windowOps(...opening)).toEqual([
    { op: "open_window", root: 16, window: DOCUMENT },
  ]);
  // React reports the error its boundary caught, as it does in the runner's log.
  expect(runtime.errors).toHaveLength(1);
  expect(runtime.errors[0]?.slice(0, 2)).toEqual([
    "Dekto React error",
    new RangeError("Dekto opens at most 15 windows besides the main one"),
  ]);
});

test("in development the only warning is the Export window's disabled close button", async () => {
  const runtime = gallery(await compileGallery({ development: true }));
  runtime.press("Settings…");
  newDocuments(runtime, 2);
  runtime.type(2, "Draft 1 text", "Hello");
  runtime.requestClose(2);
  runtime.press("Keep editing", 2);
  runtime.press("Info", 3);
  runtime.press("Note…", 3);
  expect(runtime.warnings).toEqual([]);
  runtime.press("Start export");
  expect(runtime.warnings).toEqual([
    [
      "Window: without onRequestClose its close button is disabled and Cmd-W does nothing in it",
    ],
  ]);
  expect(runtime.errors).toEqual([]);
});
