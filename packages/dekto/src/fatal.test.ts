import { describe, expect, test } from "vitest";
import { fatalMessage } from "./fatal.js";
import type { Reason } from "./protocol.js";

const RESTART = ". Restart the runtime after correcting the cause.";

describe("a batch native refuses as it decodes it", () => {
  // What native's decoder throws, as trap-0 recorded it from the real engine. JS repairs
  // or refuses every text over a limit before it is sent (trap-1a), so the decoder's
  // own wire path is the whole message.
  test.each([
    "ops[0].kind.view.accessibility.label: string bytes budget exceeded",
    "ops[1].kind.raw: text_bytes budget exceeded",
    "ops: array entries budget exceeded",
    "ops[0].kind.text_input.max_length_utf16: expected nonnegative safe integer",
  ])("%s is reported with its wire path", (path) => {
    expect(fatalMessage(new TypeError(path))).toBe(
      `Dekto commit failed: TypeError: ${path}${RESTART}`,
    );
    expect(fatalMessage({ kind: "decode", message: path })).toBe(
      `Dekto rejected a malformed commit at ${path}${RESTART}`,
    );
  });
});

describe("a batch native refuses as it applies it", () => {
  const apply = (reason: Reason) =>
    fatalMessage({ kind: "apply", error: { level: "op", op: 3, reason } });
  const id = 65_538;

  test.each([
    [{ code: "input_text", id }, "a TextInput's text"],
    [{ code: "window_title", root: 0 }, "useWindowTitle's title"],
    [
      { code: "menu_bar", root: 0, reason: "duplicate_shortcut" },
      "useMenuBar's menus (duplicate_shortcut)",
    ],
    [
      { code: "status_items", root: 0, reason: "content" },
      "a StatusItem (content)",
    ],
    [{ code: "list_metadata", id }, "a List's stickyHeaderIndices"],
    [{ code: "list_rows", id }, "a List's keys"],
    [{ code: "kind", id }, 'accessibilityRole "searchbox"'],
  ] satisfies [Reason, string][])(
    "for a value of the app's, %j names the API it came through",
    (reason, api) => {
      const message = apply(reason);
      expect(message).toContain(`Dekto rejected operation 3: native refuses `);
      expect(message).toContain(api);
      expect(message).not.toContain("renderer bug");
      expect(message.endsWith(RESTART)).toBe(true);
    },
  );

  test.each([
    { code: "missing", id },
    { code: "conflict", id },
    { code: "outline_row", id },
    { code: "input_revision", id },
    { code: "id", id },
    { code: "revision" },
    { code: "cycle", parent: id, child: id + 1 },
  ] satisfies Reason[])("for %j asks for a renderer bug report", (reason) => {
    expect(apply(reason)).toBe(
      `Dekto rejected operation 3: tree invariant ${reason.code} failed. Check the emitted operations and report a renderer bug${RESTART}`,
    );
  });
});
