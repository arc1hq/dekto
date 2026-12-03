import { readFileSync, writeFileSync } from "node:fs";
import { expect } from "vitest";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";

/**
 * The one TypeScript loader and writer of fixture batches, which `fixtures/**` stores
 * without a protocol version. Tests that read other parts of a fixture need not use it.
 * Dev-only: nothing in the package entry reaches this file.
 */

const FIXTURES = new URL("../../../fixtures/", import.meta.url);

/**
 * Reads the fixture at `path` (relative to `fixtures/`) and gives each of its batches
 * (`steps[].batch` and `batches[]`) that states no `version` the current one. A batch with
 * a `version`, a batch that is not an object, and everything else in the file stay as
 * written. `Fixture` is the caller's claim about the file's shape, unchecked.
 */
export function readFixture<Fixture>(path: string): Fixture {
  const fixture: {
    steps?: { batch: unknown }[];
    batches?: unknown[];
  } & Fixture = JSON.parse(readFileSync(new URL(path, FIXTURES), "utf8"));
  for (const step of fixture.steps ?? []) step.batch = versioned(step.batch);
  if (fixture.batches) fixture.batches = fixture.batches.map(versioned);
  return fixture;
}

function versioned(batch: unknown): unknown {
  if (
    typeof batch !== "object" ||
    batch === null ||
    Array.isArray(batch) ||
    "version" in batch
  )
    return batch;
  return { version: PROTOCOL_VERSION, ...batch };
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
