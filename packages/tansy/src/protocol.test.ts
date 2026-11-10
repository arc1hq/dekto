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
