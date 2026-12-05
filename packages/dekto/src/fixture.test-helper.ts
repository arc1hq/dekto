import { readFileSync, writeFileSync } from "node:fs";
import { expect } from "vitest";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";

/**
 * The one TypeScript loader of fixtures and writer of golden batches; `fixtures/**`
 * stores neither without the current protocol version. Tests that read other parts of a
 * fixture need not use it. Dev-only: nothing in the package entry reaches this file.
 */

const FIXTURES = new URL("../../../fixtures/", import.meta.url);

/**
 * Reads the fixture at `path` (relative to `fixtures/`) and fills in the current protocol
 * version where the file leaves it out:
 *
 * - `version` in each batch (`steps[].batch` and `batches[]`), in the Startup and
 *   Acknowledgement messages (`startup`, `acknowledgement`) and in the values of
 *   `startup_cases[]` and `acknowledgement_cases[]`, where that value is an object
 *   without a `version`;
 * - `expected` in a step's `version` apply error (`steps[].error.reason` whose `code` is
 *   `"version"`), where the reason has none.
 *
 * A stated value, a value that is not an object, and everything else in the file stay
 * as written. `Fixture` is the caller's claim about the file's shape, unchecked.
 */
export function readFixture<Fixture>(path: string): Fixture {
  const fixture: unknown = JSON.parse(
    readFileSync(new URL(path, FIXTURES), "utf8"),
  );
  if (isObject(fixture)) {
    for (const step of entries(fixture, "steps")) {
      if (!isObject(step)) continue;
      if ("batch" in step) step.batch = versioned(step.batch);
      if (isObject(step.error) && isObject(step.error.reason))
        step.error.reason = withExpected(step.error.reason);
    }
    if (Array.isArray(fixture.batches))
      fixture.batches = fixture.batches.map(versioned);
    for (const key of ["startup", "acknowledgement"])
      if (key in fixture) fixture[key] = versioned(fixture[key]);
    for (const key of ["startup_cases", "acknowledgement_cases"])
      for (const entry of entries(fixture, key))
        if (isObject(entry) && "value" in entry)
          entry.value = versioned(entry.value);
  }
  return fixture as Fixture;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function entries(fixture: Record<string, unknown>, key: string): unknown[] {
  const value = fixture[key];
  return Array.isArray(value) ? value : [];
}

function versioned(message: unknown): unknown {
  if (!isObject(message) || "version" in message) return message;
  return { version: PROTOCOL_VERSION, ...message };
}

function withExpected(reason: Record<string, unknown>): unknown {
  if (reason.code !== "version" || "expected" in reason) return reason;
  return { ...reason, expected: PROTOCOL_VERSION };
}

/**
 * Compares `batches`, versions included, with the reconciler golden `name`. With
 * `DEKTO_UPDATE_GOLDENS=1` the golden is written first, without the versions, unless
 * `update` is false.
 */
export function expectGolden(
  name: string,
  batches: readonly Batch[],
  { update = true } = {},
): void {
  const path = `reconciler/${name}.json`;
  const session = { scenario: name, roots: [0] };
  if (update && process.env.DEKTO_UPDATE_GOLDENS === "1") {
    const unversioned = batches.map(({ version: _, ...batch }) => batch);
    writeFileSync(
      new URL(path, FIXTURES),
      `${JSON.stringify({ ...session, batches: unversioned }, null, 2)}\n`,
    );
  }
  expect({ ...session, batches }).toEqual(readFixture(path));
}
