import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";
import * as core from "../../../packages/dekto/src/index.js";
import type { Batch } from "../../../packages/dekto/src/protocol.js";
import {
  compile,
  createRealm,
  type Realm,
} from "../../../packages/dekto/src/realm.test-helper.js";
import {
  expectQuiet,
  settleGallery,
  textInputNamed,
  typed,
} from "../../../testbench/src/gallery.test-helper.js";
import { GROUPS } from "./topics.js";

const TOPICS = GROUPS.flatMap((group) => group.topics);

/** The production gallery, opened at `topic` (or its first page), with the colours of `scheme`. */
async function open(scheme: "light" | "dark", topic?: string): Promise<Realm> {
  const script = await compile(
    `import { createElement } from "react";
     import { render } from "./src/index.ts";
     import { App } from "../../examples/gallery/src/app.tsx";
     render(createElement(App, ${JSON.stringify(topic === undefined ? {} : { initialTopic: topic })}));`,
    { production: true },
  );
  const realm = createRealm(script, {
    environment: { color_scheme: scheme },
    environmentService: true,
    services: () => ({}),
    settle: true,
  });
  await settleGallery(realm);
  return realm;
}

/** Every string a Text was created with in `batches`. */
function createdTexts(batches: readonly Batch[]): string[] {
  return batches.flatMap((batch) =>
    batch.ops.flatMap((op) =>
      op.op === "create" && op.kind.raw !== undefined ? [op.kind.raw] : [],
    ),
  );
}

/** The id of the View that declares the list named `label`. */
function listNamed(batches: readonly Batch[], label: string): number {
  for (const batch of batches)
    for (const op of batch.ops)
      if (
        op.op === "create" &&
        op.kind.view?.list !== undefined &&
        op.kind.view.accessibility?.label === label
      )
        return op.id;
  throw new Error(`Missing ${label} list`);
}

/** How many rows the list `id` had after the last batch that set them. */
function rowCount(batches: readonly Batch[], id: number): number | undefined {
  let count: number | undefined;
  for (const batch of batches)
    for (const op of batch.ops)
      if (op.op === "list_rows" && op.id === id) count = op.count;
  return count;
}

test.each(
  TOPICS.flatMap(
    (topic) =>
      [
        [topic.key, "light"],
        [topic.key, "dark"],
      ] as const,
  ),
)("the %s page mounts in %s without an error", async (key, scheme) => {
  const realm = await open(scheme, key);
  const topic = TOPICS.find((candidate) => candidate.key === key);
  expect(createdTexts(realm.batches)).toContain(topic?.title);
  expectQuiet(realm);
});

test("every component the package exports is shown by some topic", () => {
  const components = Object.entries(core)
    .filter(
      ([name, value]) =>
        /^\p{Lu}/u.test(name) &&
        (typeof value === "function" ||
          (typeof value === "object" && value !== null && "$$typeof" in value)),
    )
    .map(([name]) => name)
    .sort();
  expect(components.length).toBeGreaterThan(30);
  const folder = new URL("./topics/", import.meta.url);
  const imported = new Set(
    readdirSync(folder).flatMap((file) => {
      const source = readFileSync(new URL(file, folder), "utf8");
      const names = /import\s*\{([^}]*)\}\s*from\s*"@dekto\/core"/.exec(
        source,
      )?.[1];
      return (names ?? "")
        .split(",")
        .map((name) => name.replace(/^\s*type\s+/, "").trim());
    }),
  );
  expect(components.filter((name) => !imported.has(name))).toEqual([]);
});

test("choosing a topic in the sidebar shows its page", async () => {
  const realm = await open("light");
  const topics = listNamed(realm.batches, "Topics");
  const before = realm.batches.length;
  // Rows count headers too: Basics, Text, Layout & images, Controls, Buttons, Text fields.
  realm.event({
    node: topics,
    kind: "selection_change",
    priority: "discrete",
    revision: 1,
    rows_revision: 1,
    ranges: [{ start: 5, count: 1 }],
    anchor: 5,
    cursor: 5,
    sync: false,
  });
  await settleGallery(realm);
  const shown = createdTexts(realm.batches.slice(before));
  expect(shown).toContain("Text fields");
  expect(shown).toContain("An account form");
  expect(shown).not.toContain("Buttons");
  expectQuiet(realm);
});

test("the search field keeps the topics that match, under their headings", async () => {
  const realm = await open("light");
  const field = textInputNamed(realm.batches, "Search topics");
  const topics = listNamed(realm.batches, "Topics");
  expect(rowCount(realm.batches, topics)).toBe(GROUPS.length + TOPICS.length);
  realm.event(typed(field, "calendar", 1));
  await settleGallery(realm);
  // Controls, then Dates, which a calendar is part of.
  expect(rowCount(realm.batches, topics)).toBe(2);
  realm.event(typed(field, "nothing like this", 2));
  await settleGallery(realm);
  expect(createdTexts(realm.batches)).toContain("No topic matches.");
  expectQuiet(realm);
});
