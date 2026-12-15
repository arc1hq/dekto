import { expect, test } from "vitest";
import { opsOf } from "../../../packages/dekto/src/batch-ops.test-helper.js";
import {
  compileGallery,
  createGalleryRealm,
  expectQuiet,
  galleryCard,
  textInputNamed,
  typed,
} from "./gallery.test-helper.js";

// Card 51 is the production `TextInput`; what native does with `secure` is tested in Rust.
const script = await compileGallery();

const TITLE = "51 · Password field";

test("card 51 hides the key from the first frame, and Show and Hide flip the field and focus it", () => {
  const realm = createGalleryRealm(script);
  const field = textInputNamed(realm.batches, "API key");
  const created = opsOf(realm.batches[0], "create").find(
    ({ id }) => id === field,
  );
  expect(created?.kind.text_input).toMatchObject({ value: "", secure: true });
  realm.event(typed(field, "sk-hunter2", 1));
  const before = realm.batches.length;
  // One button: the presses rename it, so it is found by its first name.
  const button = galleryCard(realm.batches, TITLE).button("Show API key");
  if (button === undefined) throw new Error("Missing Show button");
  const press = () =>
    realm.event({ node: button, kind: "press", priority: "discrete" });
  press();
  press();
  expect(
    realm.batches
      .slice(before)
      .map(({ ops }) => ops.filter((op) => "id" in op && op.id === field)),
  ).toEqual([
    [
      { op: "patch", id: field, props: { secure: { set: false } } },
      { op: "focus", id: field, focused: true },
    ],
    [
      { op: "patch", id: field, props: { secure: { set: true } } },
      { op: "focus", id: field, focused: true },
    ],
  ]);
  expectQuiet(realm);
});

test("card 51 says how much the app heard and never shows the key itself", () => {
  const realm = createGalleryRealm(script);
  const field = textInputNamed(realm.batches, "API key");
  realm.event(typed(field, "sk-hunter2", 1));
  const { texts } = galleryCard(realm.batches, TITLE);
  expect(texts).toContain("The app has 10 characters");
  expect(texts.join("\n")).not.toContain("hunter2");
  expectQuiet(realm);
});
