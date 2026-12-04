import { gzipSync } from "node:zlib";
import { expect, test } from "vitest";
import { bundle } from "../../../scripts/bundle.mjs";
import type { StorageMember, StorageRequest } from "./host.js";
import { createRealm } from "./realm.test-helper.js";

// examples/counter, bundled as `pnpm build` bundles it and run in a realm that lacks Intl,
// as the engine does. It keeps its count in the app's key-value storage.

/** The raw text node that shows the count. */
const COUNT_TEXT = 65538;

async function counterBundle(production: boolean): Promise<string> {
  const result = await bundle({
    entry: `${import.meta.dirname}/../../../examples/counter/src/index.tsx`,
    outfile: "/tmp/dekto-counter-test.js",
    write: false,
    production,
  });
  const code = result.outputFiles?.find((file) =>
    file.path.endsWith(".js"),
  )?.text;
  if (!code) throw Error("Missing bundle");
  return code;
}

const BUNDLES = {
  production: await counterBundle(true),
  development: await counterBundle(false),
};

/** Runs the counter over `store`, a host storage member that serves the counter's two calls. */
function counter(code: string, store: Map<string, string>) {
  const storage = ((request: StorageRequest) => {
    if (request.op === "get")
      return request.keys.map((key) => store.get(key) ?? null);
    if (request.op !== "set") throw Error(`unexpected ${request.op}`);
    request.keys.forEach((key, index) => {
      store.set(key, request.values[index] ?? "");
    });
    return undefined;
  }) as StorageMember;
  const realm = createRealm(code, {
    omitGlobals: ["Intl"],
    trackMissing: true,
    services: () => ({ storage }),
  });
  realm.drain();
  const button = realm.batches[0]?.ops.find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view?.press,
  );
  if (button?.op !== "create") throw Error("Missing button");
  const shown = realm.batches[0]?.ops.find(
    (op) => op.op === "create" && op.id === COUNT_TEXT,
  );
  return {
    realm,
    /** The count the first render showed. */
    first: shown?.op === "create" ? shown.kind.raw : undefined,
    press: () =>
      realm.event({ node: button.id, kind: "press", priority: "discrete" }),
  };
}

test("counter production and development bundles work in a bare realm", () => {
  for (const production of [true, false]) {
    const code = production ? BUNDLES.production : BUNDLES.development;
    const store = new Map<string, string>();
    const { realm, first, press } = counter(code, store);
    expect(realm.errors).toEqual([]);
    expect(first).toBe("0");
    press();
    expect(realm.batches[1]?.ops).toEqual([
      { op: "text", id: COUNT_TEXT, text: "1" },
    ]);
    expect([...realm.missing]).toEqual([]);
    expect(store).toEqual(new Map([["count", "1"]]));
    if (production)
      console.log(
        `Counter bundle: ${code.length} bytes, gzip ${gzipSync(code).length} bytes`,
      );
  }
});

test("the counter starts from the count it stored and stores each new count", () => {
  const store = new Map([["count", "41"]]);
  const { realm, first, press } = counter(BUNDLES.production, store);
  expect(first).toBe("41");
  press();
  expect(store.get("count")).toBe("42");
  press();
  expect(realm.batches.slice(1).map((batch) => batch.ops)).toEqual([
    [{ op: "text", id: COUNT_TEXT, text: "42" }],
    [{ op: "text", id: COUNT_TEXT, text: "43" }],
  ]);
  expect(store).toEqual(new Map([["count", "43"]]));
  expect(realm.errors).toEqual([]);
});

test.each(["not a number", "1.5", "Infinity", "-Infinity", "9007199254740993"])(
  "a stored count of %j is no count, so the counter starts from 0",
  (stored) => {
    const store = new Map([["count", stored]]);
    const { realm, first, press } = counter(BUNDLES.production, store);
    expect(first).toBe("0");
    press();
    expect(store.get("count")).toBe("1");
    expect(realm.errors).toEqual([]);
  },
);
