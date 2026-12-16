import { expect, test } from "vitest";
import { opsOf } from "../../../packages/dekto/src/batch-ops.test-helper.js";
import { systemColor } from "../../../packages/dekto/src/protocol.schema.js";
import {
  buttonLooks,
  cardSubtree,
  compileGallery,
  createGalleryRealm,
  expectQuiet,
  galleryCard,
  pressCardButton,
} from "./gallery.test-helper.js";

const script = await compileGallery();

const TITLE = "54 · Colours and looks";

/** The gallery, and what the mount batch creates on card 54. */
function gallery() {
  const realm = createGalleryRealm(script);
  const card = cardSubtree(realm.batches[0], TITLE);
  const created = opsOf(realm.batches[0], "create").filter(({ id }) =>
    card.has(id),
  );
  return { realm, card, created };
}

/** What a name is on the wire: the same one in snake case. */
const wireName = (name: string) =>
  name.replace(/\p{Lu}/gu, (capital) => `_${capital.toLowerCase()}`);

test("card 54 draws every colour macOS names, each beside its name", () => {
  const { created } = gallery();
  // A swatch is a View 14 pt wide, and no other View of the card is.
  const swatches = created.flatMap(({ kind }) => {
    const { background, width } = kind.view?.style ?? {};
    return typeof width === "object" && "points" in width && width.points === 14
      ? [background]
      : [];
  });
  expect(swatches).toEqual(systemColor.options);
  const texts = created.flatMap(({ kind }) => kind.raw ?? []);
  const first = texts.indexOf("label");
  expect(
    texts.slice(first, first + systemColor.options.length).map(wireName),
  ).toEqual(swatches);
});

test("a change of appearance reaches no swatch, pair, button or field of card 54 from JS", () => {
  const { realm, created } = gallery();
  const before = realm.batches.length;
  realm.publish({ color_scheme: "dark" });
  const touched = new Set(
    realm.batches
      .slice(before)
      .flatMap(({ ops }) => ops)
      .flatMap((op) => ("id" in op ? [op.id] : [])),
  );
  // The card's frame, title and captions wear the gallery's own two sheets.
  expect(touched.size).toBeGreaterThan(0);
  const followers = created.filter(({ kind }) => {
    const { background, color } =
      kind.view?.style ?? kind.text?.style ?? kind.text_input?.style ?? {};
    // A name is a string and a pair has eight members.
    return [background, color].some(
      (value) => typeof value === "string" || value?.length === 8,
    );
  });
  expect(
    followers.filter(({ kind }) => kind.text?.style?.background?.length === 8),
  ).toHaveLength(1);
  // 17 swatches, the pair, four faces and five titles; a borderless button has no face.
  expect(followers.length).toBeGreaterThanOrEqual(22);
  expect(followers.filter(({ id }) => touched.has(id))).toEqual([]);
  expectQuiet(realm);
});

test("card 54 has one button for each look, and says which was pressed", () => {
  const { realm } = gallery();
  const looks = buttonLooks(realm.batches[0]);
  for (const [label, face, pressed] of [
    ["Standard look", "fill", "standard"],
    ["Accent look", "accent", "accent"],
    ["Borderless look", undefined, "borderless"],
    ["Destructive look", "fill", "destructive"],
    ["Destructive accent look", "destructive", "destructive accent"],
  ] as const) {
    expect([label, looks[label]?.face]).toEqual([label, face]);
    pressCardButton(realm, TITLE, label);
    expect(galleryCard(realm.batches, TITLE).texts).toContain(
      `Last look pressed: ${pressed}`,
    );
  }
  expectQuiet(realm);
});

test("no button of the gallery's main window answers Return, which would take it from every card", () => {
  const { realm } = gallery();
  const defaults = Object.entries(buttonLooks(realm.batches[0])).filter(
    ([, { isDefault }]) => isDefault,
  );
  expect(defaults).toEqual([]);
});
