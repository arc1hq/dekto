import { expect, test } from "vitest";
import { opsOf } from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type { Op } from "../../../packages/dekto/src/protocol.js";
import {
  cardSubtree,
  compileGallery,
  createGalleryRealm,
  creates,
  expectQuiet,
  galleryCard,
  pressCardButton,
  textInputNamed,
} from "./gallery.test-helper.js";

// Card 52 asks through refs and hears through events; what native does with a request,
// and when it posts an event, is tested in Rust.
const script = await compileGallery();

const TITLE = "52 · Refs, scrolling and layout";
const FIELD = "Field with autoFocus";

/** The production gallery, and card 52's two elements that native reports on. */
function gallery() {
  const realm = createGalleryRealm(script);
  const mount = realm.batches[0];
  const card = cardSubtree(mount, TITLE);
  const views = opsOf(mount, "create").filter(({ id }) => card.has(id));
  const transcript = views.find(({ kind }) => kind.view?.scroll);
  const box = views.find(({ kind }) => kind.view?.layout_change);
  if (!transcript || !box) throw new Error("Missing card 52's elements");
  return {
    realm,
    transcript,
    box: box.id,
    shown: () => galleryCard(realm.batches, TITLE).texts,
    button: (label: string) => galleryCard(realm.batches, TITLE).button(label),
    press: (label: string) => pressCardButton(realm, TITLE, label),
    /** Opens the sheet: its layer and its field, new ones each time, and the batch. */
    openSheet() {
      pressCardButton(realm, TITLE, "Open focus sheet");
      const opening = realm.batches.at(-1);
      const layer = opsOf(opening, "create").find(
        ({ kind }) => kind.view?.layer,
      );
      if (!opening || !layer) throw new Error("The sheet did not open");
      const field = textInputNamed([opening], FIELD);
      return { opening, layer: layer.id, field };
    },
    /** Presses a button of the open sheet, whose layer is outside the card. */
    pressInSheet(label: string) {
      const node = creates(realm)
        .filter(({ kind }) => kind.view?.accessibility?.label === label)
        .at(-1)?.id;
      if (node === undefined) throw new Error(`Missing ${label} button`);
      realm.event({ node, kind: "press", priority: "discrete" });
    },
    /** Native's answer to whether the transcript is at its end. */
    atEnd: (at_end: boolean) =>
      realm.event({
        node: transcript.id,
        kind: "at_end_change",
        priority: "continuous",
        at_end,
      }),
    /** The ops of every batch `act` brings about, one list for each batch. */
    during(act: () => void): Op[][] {
      const before = realm.batches.length;
      act();
      return realm.batches.slice(before).map(({ ops }) => ops);
    },
  };
}

test("the sheet's batch asks for focus on its autoFocus field, which is not its first focusable element", () => {
  const app = gallery();
  const { opening, field } = app.openSheet();
  expect(opening.ops.at(-1)).toEqual({ op: "focus", id: field, focused: true });
  const focusable = opsOf(opening, "create").flatMap(({ id, kind }) =>
    kind.text_input || kind.view?.focusable ? [id] : [],
  );
  expect(focusable).toContain(field);
  expect(focusable[0]).not.toBe(field);
  expectQuiet(app.realm);
});

test("the sheet's buttons focus and blur the field, and the line under it follows native's events", () => {
  const app = gallery();
  const { field } = app.openSheet();
  const hear = (kind: "focus" | "blur") =>
    JSON.stringify(
      app.during(() =>
        app.realm.event({ node: field, kind, priority: "discrete" }),
      ),
    );
  expect(hear("focus")).toContain('"The field has focus"');
  expect(app.during(() => app.pressInSheet("Blur the field"))).toEqual([
    [{ op: "focus", id: field, focused: false }],
  ]);
  expect(hear("blur")).toContain('"The field does not have focus"');
  expect(app.during(() => app.pressInSheet("Focus the field"))).toEqual([
    [{ op: "focus", id: field, focused: true }],
  ]);
  expectQuiet(app.realm);
});

test("a click on a button of the sheet does not take the focus, or it would blur the field before blur() does", () => {
  const app = gallery();
  const buttons = opsOf(app.openSheet().opening, "create").flatMap(
    ({ kind }) =>
      kind.view?.press
        ? [[kind.view.accessibility?.label, kind.view.focusable ?? false]]
        : [],
  );
  expect(buttons).toEqual([
    ["Focus the field", "keyboard"],
    ["Blur the field", "keyboard"],
    ["Close focus sheet", "keyboard"],
  ]);
});

test.each(["its button", "Escape"])(
  "the sheet closes by %s, and opening it again focuses its new field",
  (way) => {
    const app = gallery();
    const first = app.openSheet();
    const closing = app.during(() => {
      if (way === "Escape")
        app.realm.event({
          node: first.layer,
          kind: "request_close",
          priority: "discrete",
        });
      else app.pressInSheet("Close focus sheet");
    });
    expect(closing).toEqual([
      [
        {
          op: "patch",
          id: first.layer,
          props: { layer: { set: { sheet: { open: false } } } },
        },
      ],
    ]);
    app.realm.event({
      node: first.layer,
      kind: "dismiss",
      priority: "discrete",
    });
    const second = app.openSheet();
    expect(second.field).not.toBe(first.field);
    expect(second.opening.ops.at(-1)).toEqual({
      op: "focus",
      id: second.field,
      focused: true,
    });
    expectQuiet(app.realm);
  },
);

test("the transcript sticks to its end, and Jump to latest shows only away from it", () => {
  const app = gallery();
  expect(app.transcript.kind.view).toMatchObject({
    scroll: "vertical",
    stick_to_end: true,
    at_end_change: true,
  });
  expect(app.button("Jump to latest")).toBeUndefined();
  app.atEnd(false);
  expect(app.button("Jump to latest")).toBeDefined();
  // It floats over the lines, so its face lets none through.
  const jump = creates(app.realm).find(
    ({ id }) => id === app.button("Jump to latest"),
  );
  expect(jump?.kind.view?.style?.background).toBe("accent");
  // Not even while the window is not key, when that face turns translucent.
  const placed = app.realm.batches
    .flatMap((batch) => opsOf(batch, "append"))
    .find(({ child }) => child === jump?.id);
  const backing = creates(app.realm).find(({ id }) => id === placed?.parent);
  expect(backing?.kind.view?.style).toMatchObject({
    background: [255, 255, 255, 255, 40, 40, 40, 255],
    border_radius: 6,
  });
  expect(app.during(() => app.press("Jump to latest"))).toEqual([
    [{ op: "scroll_list", id: app.transcript.id, end: true, animated: true }],
  ]);
  // It goes when native says that the view arrived, not when it is pressed.
  expect(app.button("Jump to latest")).toBeDefined();
  app.atEnd(true);
  expect(app.button("Jump to latest")).toBeUndefined();
  expectQuiet(app.realm);
});

test("Add a line and Grow the last line change the transcript's end and ask for no scroll", () => {
  const app = gallery();
  const batches = app.during(() => {
    app.press("Grow the last line");
    app.press("Add a line");
    app.press("Grow the last line");
  });
  expect(batches).toHaveLength(3);
  expect(app.shown()).toContainEqual(
    expect.stringMatching(/^Line 1\n.*\nLine 12 and a few more words$/s),
  );
  expect(app.shown()).toContain("Line 13 and a few more words");
  expect(batches.flat().filter(({ op }) => op === "scroll_list")).toEqual([]);
  expectQuiet(app.realm);
});

test.each([
  ["Scroll to top", {}],
  ["Scroll to top, animated", { animated: true }],
])("%s asks for the start of the transcript", (label, animation) => {
  const app = gallery();
  expect(app.during(() => app.press(label))).toEqual([
    [{ op: "scroll_list", id: app.transcript.id, offset: 0, ...animation }],
  ]);
  expectQuiet(app.realm);
});

test("the box shows the size native tells it, and a new one changes nothing but its text", () => {
  const app = gallery();
  expect(app.shown().at(-1)).toBe("Not laid out yet");
  const measure = (width: number) =>
    app.during(() =>
      app.realm.event({
        node: app.box,
        kind: "layout_change",
        priority: "continuous",
        x: 10,
        y: 400,
        width,
        height: 40,
      }),
    );
  measure(383.5);
  expect(app.shown().at(-1)).toBe("383.5 × 40 pt");
  expect(measure(290)).toEqual([
    [{ op: "text", id: expect.any(Number), text: "290 × 40 pt" }],
  ]);
  expectQuiet(app.realm);
});
