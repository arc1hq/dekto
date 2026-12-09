import { readdirSync } from "node:fs";
import { expect, test } from "vitest";
import {
  createdProps,
  type NodeProps,
} from "../../../packages/dekto/src/created-props.test-helper.js";
import type { Batch } from "../../../packages/dekto/src/protocol.js";
import {
  cardSubtree,
  compileGallery,
  createGalleryRealm,
} from "./gallery.test-helper.js";

// Card 46 names the gallery's own font families, which native declares from
// examples/gallery/assets/fonts/; these tests declare the same folders, or none.
const script = await compileGallery();

const CARD = "46 · Fonts";

/** The family folders on disk: every folder that holds a .ttf or .otf face. */
const FONTS = new URL("../assets/fonts/", import.meta.url);
const FOLDERS = readdirSync(FONTS, { withFileTypes: true })
  .filter(
    (entry) =>
      entry.isDirectory() &&
      readdirSync(new URL(`${entry.name}/`, FONTS)).some((file) =>
        /\.(ttf|otf)$/i.test(file),
      ),
  )
  .map((entry) => entry.name)
  .sort();

/** The gallery's mount batch in a realm that declares `fonts`; it fails on any error. */
function mount(fonts: string[]): Batch | undefined {
  const realm = createGalleryRealm(script, {
    fonts,
    services: () => ({
      caught(error) {
        throw error;
      },
    }),
  });
  expect(realm.errors).toEqual([]);
  expect(realm.warnings).toEqual([]);
  return realm.batches[0];
}

/** Every `font_family` a node sets, in its style and in each overlay. */
function familiesOf(props: NodeProps): string[] {
  const families: string[] = [];
  for (const [key, value] of Object.entries(props)) {
    if (key !== "style" && !key.endsWith("_style")) continue;
    const family = (value as { font_family?: string } | undefined)?.font_family;
    if (family !== undefined) families.push(`${key}:${family}`);
  }
  return families;
}

/** The families the card's nodes set, as `<style key>:<family>` with their counts. */
function cardFamilies(batch: Batch | undefined): Map<string, number> {
  const card = cardSubtree(batch, CARD);
  const counts = new Map<string, number>();
  for (const [id, props] of createdProps(batch)) {
    if (!card.has(id)) continue;
    for (const family of familiesOf(props))
      counts.set(family, (counts.get(family) ?? 0) + 1);
  }
  return counts;
}

/** The raw text the card shows, in creation order. */
function cardText(batch: Batch | undefined): string[] {
  const card = cardSubtree(batch, CARD);
  const text: string[] = [];
  for (const op of batch?.ops ?? [])
    if (op.op === "create" && card.has(op.id) && op.kind.raw !== undefined)
      text.push(op.kind.raw);
  return text;
}

test("the gallery ships a family folder for each family card 46 names", () => {
  expect(FOLDERS).toEqual(["Broken", "FiraMono", "Inter"]);
});

test("card 46 shows each declared family at four weights and italic, a hover switch, tabular digits and a field", () => {
  const batch = mount(FOLDERS);
  expect(Object.fromEntries(cardFamilies(batch))).toEqual({
    // Sample line, four weights, italic; the hover paragraph; four figures; the field.
    "style:Inter": 1 + 5 + 1 + 4 + 1,
    "style:FiraMono": 1 + 5,
    "hover_style:FiraMono": 1,
    "style:Broken": 1,
  });
  const field = [...createdProps(batch)].find(
    ([, props]) =>
      (props.accessibility as { label?: string } | undefined)?.label ===
      "Inter field",
  );
  expect(field?.[1].style).toMatchObject({ font_family: "Inter" });
  expect(cardText(batch).join("\n")).not.toContain("not declared");
});

test("card 46 names no family the run does not declare, and the gallery still mounts", () => {
  const batch = mount([]);
  expect(cardFamilies(batch)).toEqual(new Map());
  expect(
    cardText(batch).filter((text) => text.includes("not declared")),
  ).toEqual(
    // The samples, the two specimens, then the hover, digits and field block.
    ["Inter", "FiraMono", "Broken", "Inter", "FiraMono", "Inter"].map(
      (family) =>
        `${family} is not declared in this run; start the gallery with pnpm dev:gallery to load assets/fonts`,
    ),
  );
});

test("card 46 shows only the families a run declares", () => {
  const batch = mount(["FiraMono"]);
  expect(Object.fromEntries(cardFamilies(batch))).toEqual({
    "style:FiraMono": 1 + 5,
  });
});
