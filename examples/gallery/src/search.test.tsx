import { expect, test } from "vitest";
import { opsOf } from "../../../packages/dekto/src/batch-ops.test-helper.js";
import { compileGallery, createGalleryRealm } from "./gallery.test-helper.js";

const script = await compileGallery();

test("Search card mounts, filters names, submits, and counts clears", () => {
  const runtime = createGalleryRealm(script);
  const first = runtime.batches[0];
  expect(JSON.stringify(first)).toContain("35 · Search");
  const field = opsOf(first, "create").find(
    (op) => op.kind.text_input?.accessibility?.label === "Search names",
  );
  if (!field) throw new Error("Missing search field");
  runtime.event({
    node: field.id,
    kind: "change_text",
    priority: "discrete",
    text: "Ada",
    revision: 1,
    selection: { anchor: 3, head: 3 },
    composing: null,
    sync: false,
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("1 match: Ada");
  runtime.event({ node: field.id, kind: "submit", priority: "discrete" });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("Submitted: Ada");
  const cancel = runtime.batches
    .flatMap((batch) => opsOf(batch, "create"))
    .find((op) => op.kind.view?.accessibility?.label === "Clear search");
  if (!cancel) throw new Error("Missing cancel button");
  runtime.event({ node: cancel.id, kind: "press", priority: "discrete" });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("30 matches:");
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("Clears: 1");
  expect(runtime.caught).toEqual([]);
});
