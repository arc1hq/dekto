import { expect, test } from "vitest";
import {
  compileGallery,
  createGalleryRealm,
  textInputNamed,
  typed,
} from "./gallery.test-helper.js";

const script = await compileGallery();

function realm() {
  const realm = createGalleryRealm(script, { now: () => 0 });
  return { batches: realm.batches, caught: realm.caught, event: realm.event };
}

type Runtime = ReturnType<typeof realm>;

function field(runtime: Runtime, label: string): number {
  return textInputNamed(runtime.batches, label);
}

/**
 * The latest batch as JSON. A caption is matched with its quotes, so "1 match" never
 * passes for "1 matches".
 */
function latest(runtime: Runtime): string {
  return JSON.stringify(runtime.batches.at(-1));
}

test("card 16's Notes echo agrees in number with its paragraph and character counts", () => {
  const runtime = realm();
  const notes = field(runtime, "Notes");
  runtime.event(typed(notes, "x", 1));
  expect(latest(runtime)).toContain('"1 paragraph · 1 character"');
  // The two counts take their number each on its own.
  runtime.event(typed(notes, "abc", 2));
  expect(latest(runtime)).toContain('"1 paragraph · 3 characters"');
  runtime.event(typed(notes, "a\nb", 3));
  expect(latest(runtime)).toContain('"2 paragraphs · 3 characters"');
  runtime.event(typed(notes, "", 4));
  expect(latest(runtime)).toContain('"0 paragraphs · 0 characters"');
  expect(runtime.caught).toEqual([]);
});

test("card 16's chat counts one hidden message as 1 earlier message and two as 2 earlier messages", () => {
  const runtime = realm();
  const message = field(runtime, "Message");
  let revision = 0;
  const send = (text: string) => {
    runtime.event(typed(message, text, ++revision));
    runtime.event({ node: message, kind: "submit", priority: "discrete" });
  };
  for (const text of ["one", "two", "three", "four", "five"]) send(text);
  expect(latest(runtime)).toContain('"1 earlier message"');
  send("six");
  expect(latest(runtime)).toContain('"2 earlier messages"');
  expect(runtime.caught).toEqual([]);
});

test("the Search card counts 0, 1 and 2 matches in agreement", () => {
  const runtime = realm();
  const search = field(runtime, "Search names");
  runtime.event(typed(search, "Ada", 1));
  expect(latest(runtime)).toContain('"1 match: Ada"');
  runtime.event(typed(search, "Jo", 2));
  expect(latest(runtime)).toContain('"2 matches: Joan, John"');
  runtime.event(typed(search, "zz", 3));
  expect(latest(runtime)).toContain('"0 matches: "');
  expect(runtime.caught).toEqual([]);
});

test("the ComboBox catalogue counts 1 and 2 matches in agreement", () => {
  const runtime = realm();
  const catalogue = field(runtime, "Catalogue");
  runtime.event({ node: catalogue, kind: "focus", priority: "discrete" });
  runtime.event(typed(catalogue, "red badge", 1));
  expect(latest(runtime)).toContain('"Catalogue: 1 match · picked none"');
  runtime.event(typed(catalogue, "red bu", 2));
  expect(latest(runtime)).toContain('"Catalogue: 2 matches · picked none"');
  expect(runtime.caught).toEqual([]);
});
