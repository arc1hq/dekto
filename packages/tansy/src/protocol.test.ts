import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { MAX_KEY_BYTES, MAX_TEXT_BYTES } from "./protocol.js";
import {
  acknowledgementSchema,
  applyErrorSchema,
  eventSchema,
  startupSchema,
} from "./protocol.schema.js";
import { isBatch } from "./validate.js";

const directory = new URL("../../../fixtures/protocol/", import.meta.url);
const files = readdirSync(directory).filter((name) => name.endsWith(".json"));
describe("shared decode outcomes", () => {
  test("discovers fixtures", () => expect(files.length).toBeGreaterThan(0));
  for (const name of files) {
    const fixture: {
      steps: { batch: unknown; decode_error?: boolean; error?: unknown }[];
      events?: { event: unknown; decode_error?: boolean }[];
      startup?: unknown;
      acknowledgement?: unknown;
    } = JSON.parse(readFileSync(new URL(name, directory), "utf8"));
    for (const [index, step] of fixture.steps.entries()) {
      if (step.error)
        test(`${name} error ${index}`, () =>
          expect(applyErrorSchema.safeParse(step.error).success).toBe(true));
      test(`${name} step ${index}`, () =>
        expect(isBatch(step.batch)).toBe(step.decode_error !== true));
    }
    for (const [index, entry] of (fixture.events ?? []).entries()) {
      test(`${name} event ${index}`, () => {
        const decoded = eventSchema.safeParse(entry.event);
        expect(decoded.success).toBe(entry.decode_error !== true);
        // A valid event decodes to exactly the fixture value, so it re-encodes unchanged.
        if (decoded.success)
          expect(JSON.parse(JSON.stringify(decoded.data))).toStrictEqual(
            entry.event,
          );
      });
    }
    if (fixture.startup)
      test("startup round trip", () =>
        expect(startupSchema.safeParse(fixture.startup).success).toBe(true));
    if (fixture.acknowledgement)
      test("acknowledgement round trip", () =>
        expect(
          acknowledgementSchema.safeParse(fixture.acknowledgement).success,
        ).toBe(true));
  }
  test("rejects contradictory priority", () =>
    expect(
      eventSchema.safeParse({ node: 0, kind: "press", priority: "default" })
        .success,
    ).toBe(false));
});

test("rejects undefined optional style", () => {
  expect(
    isBatch({
      version: 2,
      ops: [
        {
          op: "create",
          id: 65536,
          kind: { view: { style: { gap: undefined } } },
        },
      ],
    }),
  ).toBe(false);
});
for (const value of [
  Number.NaN,
  Number.POSITIVE_INFINITY,
  Number.NEGATIVE_INFINITY,
]) {
  test(`rejects nonfinite style ${value}`, () =>
    expect(
      isBatch({
        version: 2,
        ops: [
          {
            op: "patch",
            id: 65536,
            props: { style: { set: { margin: [value, 0, 0, 0] } } },
          },
        ],
      }),
    ).toBe(false));
}

test("keyboard event schema enforces exact modifiers and UTF-8 key bounds", () => {
  const event = {
    node: 65536,
    kind: "key_down",
    priority: "discrete",
    key: "é".repeat(16),
    modifiers: {
      control: false,
      alt: false,
      shift: false,
      platform: false,
      function: false,
    },
    repeat: false,
  };
  expect(eventSchema.safeParse(event).success).toBe(true);
  for (const key of [
    "",
    "a".repeat(MAX_KEY_BYTES + 1),
    "é".repeat(MAX_KEY_BYTES / 2) + "a",
  ])
    expect(eventSchema.safeParse({ ...event, key }).success).toBe(false);
  for (const modifiers of [
    null,
    undefined,
    { ...event.modifiers, unknown: false },
    { control: false },
  ])
    expect(eventSchema.safeParse({ ...event, modifiers }).success).toBe(false);
  expect(eventSchema.safeParse({ ...event, repeat: 1 }).success).toBe(false);
});

for (const field of ["item_extent", "overscan"]) {
  for (const value of [NaN, Infinity, -Infinity, undefined]) {
    test(`list rejects ${field} ${value}`, () => {
      expect(
        isBatch({
          version: 12,
          ops: [
            {
              op: "create",
              id: 65536,
              kind: {
                view: {
                  list: { axis: "vertical", item_extent: 40, [field]: value },
                },
              },
            },
          ],
        }),
      ).toBe(false);
    });
  }
}

describe("change_text event schema", () => {
  const event = {
    node: 65536,
    kind: "change_text",
    priority: "discrete",
    text: "a\u{1F600}é",
    revision: 1,
    selection: { anchor: 0, head: 4 },
    composing: null,
  };
  const parses = (changes: Record<string, unknown>) =>
    eventSchema.safeParse({ ...event, ...changes }).success;

  test("accepts selection endpoints only on scalar boundaries", () => {
    // "a😀é" is 1 + 2 + 1 UTF-16 units; offset 2 splits the surrogate pair.
    for (const offset of [0, 1, 3, 4]) {
      expect(parses({ selection: { anchor: offset, head: 4 - offset } })).toBe(
        true,
      );
    }
    for (const selection of [
      { anchor: 2, head: 0 },
      { anchor: 0, head: 2 },
      { anchor: 5, head: 0 },
      { anchor: 0, head: 1.5 },
      { anchor: -1, head: 0 },
      [0, 4],
      { start: 0, end: 4 },
      { anchor: 0, head: 4, direction: "forward" },
    ])
      expect(parses({ selection })).toBe(false);
  });

  test("bounds text by UTF-8 bytes and rejects unpaired surrogates", () => {
    const caret = { anchor: 0, head: 0 };
    expect(parses({ text: "a".repeat(MAX_TEXT_BYTES), selection: caret })).toBe(
      true,
    );
    expect(
      parses({ text: "é".repeat(MAX_TEXT_BYTES / 2), selection: caret }),
    ).toBe(true);
    for (const text of [
      "a".repeat(MAX_TEXT_BYTES + 1),
      `${"é".repeat(MAX_TEXT_BYTES / 2)}a`,
      "\ud800",
      "\udc00",
      "a\ude00\ud83d",
      "\ud83d\ud83d\ude00",
    ])
      expect(parses({ text, selection: caret })).toBe(false);
  });

  test("accepts composing only as an ordered scalar range or null", () => {
    for (const [start, end] of [
      [0, 0],
      [1, 3],
      [3, 4],
      [0, 4],
      [4, 4],
    ])
      expect(parses({ composing: { start, end } })).toBe(true);
    for (const composing of [
      { start: 3, end: 1 },
      { start: 0, end: 2 },
      { start: 2, end: 3 },
      { start: 0, end: 5 },
      { start: 0, end: 1.5 },
      { start: -1, end: 1 },
      { start: 0 },
      { start: 0, end: 1, extra: 1 },
      [1, 3],
      false,
      true,
      undefined,
    ])
      expect(parses({ composing })).toBe(false);
    const { composing: _, ...missing } = event;
    expect(eventSchema.safeParse(missing).success).toBe(false);
  });

  test("bounds revision to a safe integer", () => {
    expect(parses({ revision: Number.MAX_SAFE_INTEGER })).toBe(true);
    for (const revision of [
      Number.MAX_SAFE_INTEGER + 1,
      -1,
      0.5,
      Number.NaN,
      "1",
      null,
      undefined,
    ])
      expect(parses({ revision })).toBe(false);
  });
});

test("shared Image source byte boundaries", () => {
  const fixture: { source_boundaries: { variant: string; limit: number }[] } =
    JSON.parse(readFileSync(new URL("image.json", directory), "utf8"));
  for (const { variant, limit } of fixture.source_boundaries) {
    for (const excess of [0, 1]) {
      const batch = {
        version: 12,
        ops: [
          {
            op: "create",
            id: 65536,
            kind: {
              image: {
                source: {
                  request: 1,
                  value: { [variant]: "a".repeat(limit + excess) },
                },
              },
            },
          },
        ],
      };
      expect(isBatch(batch)).toBe(excess === 0);
    }
  }
});
