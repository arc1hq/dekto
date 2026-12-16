import { expect, test } from "vitest";
import { opsOf } from "../../../packages/dekto/src/batch-ops.test-helper.js";
import {
  buttonLooks,
  compileGallery,
  createGalleryRealm,
  expectQuiet,
  galleryCard,
  labelled,
  pressCardButton,
  textInputNamed,
  typed,
} from "./gallery.test-helper.js";

const script = await compileGallery();

const TITLE = "31 · Popover";

test("card 31's form has a grey Cancel beside Save, which answers Return and saves the name", () => {
  const realm = createGalleryRealm(script);
  pressCardButton(realm, TITLE, "Rename…");
  const opened = realm.batches.at(-1);
  expect(buttonLooks(opened)).toMatchObject({
    Cancel: { face: "fill", title: "label", isDefault: false },
    Save: { face: "accent", isDefault: true },
  });
  // A field that submits would keep Return from the button.
  const field = textInputNamed(opened ? [opened] : [], "Name");
  expect(
    opsOf(opened, "create").find(({ id }) => id === field)?.kind.text_input,
  ).not.toHaveProperty("submit");
  realm.event(typed(field, "Plan", 1));
  realm.event({
    node: labelled(opened, "Save"),
    kind: "press",
    priority: "discrete",
  });
  expect(galleryCard(realm.batches, TITLE).texts).toContain(
    "Name: Plan · Last close: saved",
  );
  expectQuiet(realm);
});
