import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";
import type { ServiceHost } from "../../../packages/dekto/src/host.js";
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
async function open(
  scheme: "light" | "dark",
  topic?: string,
  services: Partial<ServiceHost> = {},
): Promise<Realm> {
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
    services: () => services,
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

/** Presses the last mounted node labelled `label`, a button or a switch. */
async function press(realm: Realm, label: string): Promise<void> {
  const node = realm.batches
    .flatMap((batch) => batch.ops)
    .reverse()
    .find(
      (op) =>
        op.op === "create" && op.kind.view?.accessibility?.label === label,
    );
  if (node?.op !== "create") throw new Error(`Missing ${label}`);
  realm.event({ node: node.id, kind: "press", priority: "discrete" });
  await settleGallery(realm);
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

test("the toolbar asks the host for each chosen appearance, and nothing at launch", async () => {
  const requests: string[] = [];
  const realm = await open("light", undefined, {
    setColorScheme(scheme) {
      requests.push(scheme);
    },
  });
  expect(requests).toEqual([]);
  for (const label of ["Dark", "Light", "System"]) await press(realm, label);
  expect(requests).toEqual(["dark", "light", "unspecified"]);
  expectQuiet(realm);
});

test.each([
  ["sheets", "Rename Playlist…", "Rename playlist"],
  ["sheets", "Show What’s New", "New in this version"],
  ["menus", "Rename…", "Cancel"],
  ["menus", "Sort By", "Reverse order"],
  ["windows", "Open Note", "Pin"],
])("on the %s page, %s opens what it promises", async (topic, label, shown) => {
  const realm = await open("light", topic);
  const before = realm.batches.length;
  await press(realm, label);
  expect(createdTexts(realm.batches.slice(before))).toContain(shown);
  expectQuiet(realm);
});

test("the second window has its own toolbar and editor", async () => {
  const realm = await open("dark", "windows");
  await press(realm, "Open Note");
  expect(() => textInputNamed(realm.batches, "Note")).not.toThrow();
  const labels = realm.batches
    .flatMap((batch) => batch.ops)
    .flatMap((op) =>
      op.op === "create" && op.kind.view?.accessibility?.label !== undefined
        ? [op.kind.view.accessibility.label]
        : [],
    );
  expect(labels).toContain("Note toolbar");
  expectQuiet(realm);
});

test("the switch on the menu bar page declares a status item, and takes it away", async () => {
  const realm = await open("light", "menu-bar");
  const declared = () =>
    realm.batches
      .flatMap((batch) => batch.ops)
      .reverse()
      .find((op) => op.op === "status_items");
  await press(realm, "Show the timer in the menu bar");
  const shown = declared();
  expect(shown?.op === "status_items" && shown.items.length).toBe(1);
  await press(realm, "Show the timer in the menu bar");
  const hidden = declared();
  expect(hidden?.op === "status_items" && hidden.items.length).toBe(0);
  expectQuiet(realm);
});

test("the alert before deleting photos is a warning with a destructive button", async () => {
  const requests: unknown[] = [];
  const realm = await open("light", "sheets", {
    alert(request) {
      requests.push(request);
      return new Promise(() => {});
    },
  });
  await press(realm, "Delete Photos…");
  expect(requests).toEqual([
    expect.objectContaining({ title: "Delete 3 photos?", level: "warning" }),
  ]);
  expectQuiet(realm);
});
