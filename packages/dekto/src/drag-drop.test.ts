import { expect, test } from "vitest";
import {
  accessibilityDeclaration,
  accessibilityEqual,
} from "./accessibility.js";
import type { DroppedFileHandle } from "./events.js";
import { listWindowRuns, requestedListWindow } from "./list.js";
import { mapWindow } from "./list-diff.js";
import { validateDragDropAndContextMenu } from "./op-emitter.js";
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
    { source: { dropped: number } } extends import("./renderer.js").ImageProps
      ? true
      : false
  >,
  Reject<
    "onReorder" extends keyof import("./section-list.js").SectionListProps<string>
      ? true
      : false
  >,
];
