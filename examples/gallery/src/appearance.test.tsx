import { expect, test } from "vitest";
import type { Op } from "../../../packages/dekto/src/protocol.js";
import {
  cardSubtree,
  compileGallery,
  createGalleryRealm,
} from "./gallery.test-helper.js";

const script = await compileGallery({ minify: true });

/** The Appearance card's segment labelled `label`. */
function segment(ops: readonly Op[], card: Set<number>, label: string): number {
  const found = ops.find(
    (op): op is Extract<Op, { op: "create" }> =>
      op.op === "create" &&
      card.has(op.id) &&
      op.kind.view?.accessibility?.role === "radio" &&
      op.kind.view.accessibility.label === label,
  );
  if (!found) throw new Error(`Missing segment: ${label}`);
  return found.id;
}

test("the Appearance card asks the host for each chosen scheme", () => {
  const requests: string[] = [];
  const realm = createGalleryRealm(script, {
    caught: "errors",
    services: () => ({
      setColorScheme(scheme) {
        requests.push(scheme);
      },
    }),
  });
  const mount = realm.batches[0];
  const card = cardSubtree(mount, "43 · Appearance");
  const ops = mount?.ops ?? [];
  for (const label of ["Dark", "Light", "System"]) {
    realm.event({
      node: segment(ops, card, label),
      kind: "press",
      priority: "discrete",
    });
  }
  expect(requests).toEqual(["dark", "light", "unspecified"]);
  expect(realm.errors).toEqual([]);
});
