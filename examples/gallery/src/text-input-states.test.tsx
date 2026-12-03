import { expect, test } from "vitest";
import type { Op } from "../../../packages/dekto/src/protocol.js";
import {
  cardSubtree,
  compileGallery,
  createGalleryRealm,
} from "./gallery.test-helper.js";

const script = await compileGallery({ minify: true });

/** Card 16's TextInput create ops whose accessibility label is `label`. */
function inputs(
  ops: readonly Op[],
  card: Set<number>,
  label: string,
): Extract<Op, { op: "create" }>[] {
  return ops.filter(
    (op): op is Extract<Op, { op: "create" }> =>
      op.op === "create" &&
      card.has(op.id) &&
      op.kind.text_input?.accessibility?.label === label,
  );
}

test("card 16 has one read-only and one disabled TextInput, so a desk check can see an assistive set refused", () => {
  const realm = createGalleryRealm(script, { caught: "errors" });
  const mount = realm.batches[0];
  const card = cardSubtree(mount, "16 · Multiline text");
  const ops = mount?.ops ?? [];
  // The read-only field: editable false, no disabled state, a short value.
  const readOnly = inputs(ops, card, "Read-only field");
  expect(readOnly).toHaveLength(1);
  expect(readOnly[0]?.kind.text_input).toMatchObject({
    editable: false,
    default_value: "Read-only value",
  });
  expect(readOnly[0]?.kind.text_input?.accessibility?.state).toBeUndefined();
  // The disabled field declares only the accessibility state (TextInput has no
  // `disabled` prop) and stays editable, so it reaches the disabled gate on its own.
  const disabled = inputs(ops, card, "Disabled field");
  expect(disabled).toHaveLength(1);
  expect(disabled[0]?.kind.text_input).toMatchObject({
    default_value: "Disabled value",
    accessibility: { state: { disabled: true } },
  });
  expect(disabled[0]?.kind.text_input?.editable).toBeUndefined();
  // Each field has its caption in the card.
  const raws = ops.flatMap((op) =>
    op.op === "create" && card.has(op.id) && op.kind.raw !== undefined
      ? [op.kind.raw]
      : [],
  );
  expect(raws).toEqual(
    expect.arrayContaining([
      expect.stringMatching(/^Read-only:/),
      expect.stringMatching(/^Disabled:/),
    ]),
  );
  expect(realm.errors).toEqual([]);
});

test("card 16's disabled field greys only its text, to AppKit's disabled ink in Light and Dark, and keeps the enabled frame and fill", () => {
  const fields = (scheme: "light" | "dark") => {
    const realm = createGalleryRealm(script, {
      caught: "errors",
      environment: { color_scheme: scheme },
    });
    const mount = realm.batches[0];
    const card = cardSubtree(mount, "16 · Multiline text");
    const ops = mount?.ops ?? [];
    const readOnly = inputs(ops, card, "Read-only field")[0]?.kind.text_input;
    const disabled = inputs(ops, card, "Disabled field")[0]?.kind.text_input;
    if (!readOnly || !disabled) throw new Error("Missing card 16 fields");
    expect(realm.errors).toEqual([]);
    return { readOnly, disabled };
  };
  // A disabled NSTextField's text as desk-16 read it on screen: 190 on white, 86 on
  // the 30 Dark field. Its border and fill stay the enabled field's.
  for (const [scheme, ink] of [
    ["light", 190],
    ["dark", 86],
  ] as const) {
    const { readOnly, disabled } = fields(scheme);
    expect(readOnly.style?.color).toBeUndefined();
    expect(disabled.style).toEqual({
      ...readOnly.style,
      color: [ink, ink, ink, 255],
    });
    expect(disabled.style?.opacity).toBeUndefined();
    expect(disabled.focus_style).toEqual(readOnly.focus_style);
  }
});
