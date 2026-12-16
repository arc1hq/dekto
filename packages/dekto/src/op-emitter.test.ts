import { describe, expect, test } from "vitest";
import type { Batch, Kind, PropsPatch } from "./protocol.js";
import { propsPatch } from "./protocol.schema.js";
import { createRealm } from "./realm.test-helper.js";
import {
  BUNDLES,
  CASES,
  fresh,
  HOST_TYPES,
  type HostProps,
  KIND_ALWAYS,
  type KindProps,
  lookup,
  PAIRS,
  schemaPairs,
  type WireCase,
} from "./wire-prop-cases.test-helper.js";

/*
 * The emitter maps every wire prop by hand in up to four places: the create
 * declaration, the change test, the "anything changed" condition and the patch
 * write. A prop missing from one of them is silent: nothing throws, native just keeps
 * a stale value. This file drives every (kind, key) pair the create schemas declare
 * through the real reconciler and emitter, one prop at a time, so such a gap fails
 * here with the kind and key in the test name. A compound prop also changes each of
 * its fields alone, so a comparison that drops one field's term fails too.
 */

/** Every key some kind creates, by the protocol types. */
type CreatedKey = {
  [Tag in Exclude<keyof Kind, "raw">]: keyof KindProps<Tag>;
}[Exclude<keyof Kind, "raw">];

/**
 * Keys in `PropsPatch` but in no create declaration, and the reverse. The check is
 * tsc's: it names any key either set gains as missing from `{}`. The test below
 * only references these, so they stay in use.
 */
const PATCHED_NEVER_CREATED: Record<
  Exclude<keyof PropsPatch, CreatedKey>,
  never
> = {};
const CREATED_NEVER_PATCHED: Record<
  Exclude<CreatedKey, keyof PropsPatch>,
  never
> = {};

/** One op per entry: its name, and a patch's keys. */
function summary(batch: Batch | undefined): string[] {
  return (batch?.ops ?? []).map((op) =>
    op.op === "patch" ? `patch ${Object.keys(op.props).join(",")}` : op.op,
  );
}

function host(script: string, type: string, always: HostProps) {
  const realm = createRealm(script);
  const api = realm.globals.api as {
    render(type: string, props: unknown): void;
  };
  return {
    realm,
    /** Renders `always` with `props` and returns the batch it committed, if any. */
    render(props: HostProps): Batch | undefined {
      const before = realm.batches.length;
      api.render(type, fresh({ ...always, ...props }));
      realm.drain();
      return realm.batches.length > before ? realm.batches.at(-1) : undefined;
    },
  };
}

/** `key` of the create declaration in `batch`, or undefined without a create. */
function createdValue(batch: Batch | undefined, key: string): unknown {
  const created = batch?.ops.find((op) => op.op === "create");
  if (created?.op !== "create") return undefined;
  const declaration = Object.values(created.kind)[0];
  return typeof declaration === "object" && declaration !== null
    ? Object.getOwnPropertyDescriptor(declaration, key)?.value
    : undefined;
}

/** `key` of the first op of `batch`, when it is a patch. */
function patchValue(batch: Batch | undefined, key: string): unknown {
  const op = batch?.ops[0];
  return op?.op === "patch"
    ? Object.getOwnPropertyDescriptor(op.props, key)?.value
    : undefined;
}

/** The value a `{set}` patch sets. */
function setOf(patched: unknown): unknown {
  return typeof patched === "object" && patched !== null
    ? Object.getOwnPropertyDescriptor(patched, "set")?.value
    : undefined;
}

/**
 * A wire value as two declarations of the same props compare. An image source
 * carries a request counter that each realm and each change advance, so only its
 * value counts.
 */
function comparable(key: string, value: unknown): unknown {
  if (key !== "source" || typeof value !== "object" || value === null)
    return value;
  return Object.getOwnPropertyDescriptor(value, "value")?.value;
}

describe("the wire prop cases", () => {
  test("the schema's kinds are the kinds cases cover", () => {
    expect(Object.keys(CASES).sort()).toEqual(
      schemaPairs()
        .map(({ tag }) => tag)
        .sort(),
    );
  });

  test("every patchable key is a key some kind creates", () => {
    expect({ ...PATCHED_NEVER_CREATED, ...CREATED_NEVER_PATCHED }).toEqual({});
    const created = new Set(schemaPairs().flatMap(({ keys }) => keys));
    expect(
      Object.keys(propsPatch.shape).filter((key) => !created.has(key)),
    ).toEqual([]);
    expect([...created].filter((key) => !(key in propsPatch.shape))).toEqual(
      [],
    );
  });

  test("no case names a key its kind's schema lacks or the unsent list holds", () => {
    const declared = new Set(PAIRS.map(({ name }) => name));
    const stale = Object.entries(CASES).flatMap(([tag, cases]) =>
      Object.keys(cases)
        .map((key) => `${tag}.${key}`)
        .filter((name) => !declared.has(name)),
    );
    expect(stale).toEqual([]);
  });

  // A patch case checks its values only on a patch that re-declares a value.
  test("every patch case changes, varies or removes its prop", () => {
    const unchecked = Object.entries(CASES).flatMap(([tag, cases]) =>
      Object.entries<WireCase>(cases)
        .filter(
          ([, wire]) =>
            wire.sends === "patch" &&
            wire.changed === undefined &&
            (wire.variants ?? []).length === 0 &&
            "unremovable" in wire,
        )
        .map(([key]) => `${tag}.${key}`),
    );
    expect(unchecked).toEqual([]);
  });
});

describe.for(BUNDLES)("every wire prop of every kind, $mode", ({ script }) => {
  test.for(PAIRS)(
    "$name reaches the create and changes alone",
    ({ tag, key, name }) => {
      const wire = lookup<Readonly<Record<string, WireCase>>>(CASES, tag)?.[
        key
      ];
      const kindType = lookup(HOST_TYPES, tag);
      if (wire === undefined || kindType === undefined)
        throw new Error(`${name} has no case in op-emitter.test.ts`);
      const hostType = wire.type ?? kindType;
      const always = { ...lookup(KIND_ALWAYS, tag), ...wire.always };
      const only = [`patch ${key}`];
      const realms: ReturnType<typeof host>["realm"][] = [];
      const open = () => {
        const opened = host(script, hostType, always);
        realms.push(opened.realm);
        return opened.render;
      };
      /** What a create of `props` declares for `key`, in a realm of its own. */
      const createdBy = (props: HostProps) =>
        comparable(key, createdValue(open()(props), key));
      /** Renders `props` and expects one patch of `key` that sets what a create does. */
      const expectLonePatch = (
        render: (props: HostProps) => Batch | undefined,
        props: HostProps,
        step: string,
      ) => {
        const batch = render(props);
        expect(summary(batch), `${name} ${step}`).toEqual(only);
        const patched = patchValue(batch, key);
        expect(patched, `${name} ${step}`).toHaveProperty("set");
        expect(comparable(key, setOf(patched)), `${name} ${step}`).toEqual(
          createdBy(props),
        );
      };

      const render = open();
      const created = render(wire.declared);
      expect(
        created?.ops.find((op) => op.op === "create"),
        `${name} create`,
      ).toBeDefined();
      const declaredValue = comparable(key, createdValue(created, key));
      expect(declaredValue, `${name} create`).not.toBeUndefined();
      expect(summary(render(wire.declared)), `${name} equal render`).toEqual(
        [],
      );

      if (wire.sends === "nothing") {
        expect(summary(render(wire.changed)), `${name} change`).toEqual([]);
      } else if (wire.sends === "derived") {
        const both = [`patch ${[key, wire.from].sort().join(",")}`];
        for (const [props, set] of [
          [wire.changed, false],
          [wire.declared, true],
        ] as const) {
          const batch = render(props);
          expect(summary(batch), name).toEqual(both);
          expect(patchValue(batch, key), name).toEqual({ set });
          expect(createdBy(props) === true, `${name} create`).toBe(set);
        }
      } else if (wire.sends !== "patch") {
        expect(summary(render(wire.changed)), `${name} change`).toEqual([
          wire.sends,
        ]);
      } else {
        if (wire.changed) {
          expectLonePatch(render, wire.changed, "change");
          expectLonePatch(render, wire.declared, "change back");
        }
        for (const [index, { from, to }] of (wire.variants ?? []).entries()) {
          const step = `variant ${index}`;
          const variant = open();
          expect(
            createdValue(variant(from), key),
            `${name} ${step} create`,
          ).not.toBeUndefined();
          expect(summary(variant(from)), `${name} ${step} equal`).toEqual([]);
          expectLonePatch(variant, to, `${step} change`);
          expectLonePatch(variant, from, `${step} change back`);
        }
        if (!("unremovable" in wire)) {
          const removed = render({});
          expect(summary(removed), `${name} removal`).toEqual(only);
          expect(patchValue(removed, key), `${name} removal`).toEqual(
            wire.removed ?? "reset",
          );
          expectLonePatch(render, wire.declared, "declared again");
        }
      }
      for (const realm of realms) {
        expect(realm.caught, name).toEqual([]);
        expect(realm.errors, name).toEqual([]);
      }
    },
  );
});

test("a truthy secure that is no boolean still hides the text", () => {
  const [bundle] = BUNDLES;
  if (bundle === undefined) throw new Error("no bundle to run");
  const { realm, render } = host(bundle.script, "TextInput", {});
  expect(createdValue(render({ secure: "yes" }), "secure")).toBe(true);
  expect(summary(render({ secure: 1 }))).toEqual([]);
  expect(patchValue(render({ secure: "" }), "secure")).toEqual({ set: false });
  expect(patchValue(render({ secure: "yes" }), "secure")).toEqual({
    set: true,
  });
  expect(realm.caught).toEqual([]);
  expect(realm.errors).toEqual([]);
});
