import { MAX_KEY_BYTES } from "./protocol.js";
import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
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
      test(`${name} event ${index}`, () =>
        expect(eventSchema.safeParse(entry.event).success).toBe(
          entry.decode_error !== true,
        ));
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
          version: 8,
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
