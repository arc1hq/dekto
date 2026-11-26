import { describe, expect, test } from "vitest";
import type { Batch, Op } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { compile, createRealm } from "./realm.test-helper.js";

// What an app sees when a host element carries a value native refuses: a boundary shows
// its fallback (which names the error), or the value is repaired, and every batch is one
// core applies. These values reach native only through untyped code (a cast, `any` or
// JSON), except `accessibilityRole="searchbox"`, which the types allowed before.
const source = `
import { Component, createElement as h, useContext, useState } from "react";
import * as tansy from "./src/index.ts";
import { RootPortalContext } from "./src/modal.ts";
const { render, Text, View } = tansy;
class Boundary extends Component {
  state = { failed: null };
  static getDerivedStateFromError(error) { return { failed: String(error) } }
  render() {
    return this.state.failed === null ? this.props.children : h(Text, null, "fallback " + this.state.failed);
  }
}
function Portal(props) {
  return useContext(RootPortalContext)(h("Layer", { accessibilityLabel: "l", ...props }));
}
const kinds = {
  Text: { children: "x" },
  TextInput: {},
  Image: { source: { bundle: "a.png" } },
  ActivityIndicator: {},
  Slider: { slider: {} },
  Stepper: { stepper: {}, accessibilityLabel: "s" },
};
const host = (type, props) => h(type, { ...kinds[type], ...props });
// Throws the emitter's create used to reach, after the node had its ID.
const created = {
  ...Object.fromEntries(
    Object.keys(kinds).flatMap((type) =>
      [
        ["split", {}],
        ["splitPane", {}],
        ["splitPaneHandle", {}],
        ["outlineRow", { level: 0 }],
        ["table", {}],
        ["tableCell", { column: 0 }],
        ["chevron", { color: [0, 0, 0, 255] }],
      ].map(([prop, value]) => [type + " " + prop, () => host(type, { [prop]: value })]),
    ),
  ),
  "ActivityIndicator children": () => h("ActivityIndicator", null, false),
  "ActivityIndicator scroll": () => host("ActivityIndicator", { scroll: "vertical" }),
  "ActivityIndicator list": () => host("ActivityIndicator", { list: {} }),
  "ActivityIndicator animating": () => host("ActivityIndicator", { animating: 1 }),
  "Stepper onPress": () => host("Stepper", { onPress() {} }),
  "Layer null": () => h(Portal, { layer: null }),
  "Layer string": () => h(Portal, { layer: "modal" }),
  "Layer popover null": () => h(Portal, { layer: { popover: null } }),
  "Layer popover without an anchor": () => h(Portal, { layer: { popover: {} } }),
  "Layer focusGroup": () => h(Portal, { layer: { modal: {} }, focusGroup: { orientation: "diagonal" } }),
  "Layer focusEntry": () => h(Portal, { layer: { modal: {} }, focusEntry: -1 }),
  "Layer numberOfLines": () => h(Portal, { layer: { modal: {} }, numberOfLines: 1 }),
  "Layer searchbox": () => h(Portal, { layer: { modal: {} }, accessibilityRole: "searchbox" }),
  ...Object.fromEntries(
    ["value", "defaultValue", "placeholder"].map((prop) => [
      "TextInput multiline " + prop + " 1",
      () => h("TextInput", { multiline: { enter: "newline", min_lines: 1 }, [prop]: 1 }),
    ]),
  ),
};
const controls = Object.fromEntries([
  ...Object.keys(kinds).map((type) => ["control " + type, () => host(type, {})]),
  ["control Layer", () => h(Portal, { layer: { modal: {} } })],
]);
const cases = {
  ...created,
  ...controls,
  // value: [public component, props]
  element: ([type, props]) => h(tansy[type], props),
  // value: [host type, props]
  host: ([type, props]) => h(type, props),
  layer: (layer) => h(Portal, { layer }),
};
let set;
function App({ first, wrapped }) {
  const [shown, change] = useState(first);
  set = change;
  const element = shown === null ? null : cases[shown[0]](shown[1]);
  return h(View, null, h(Text, null, "sibling"),
    h(Boundary, null, wrapped ? h(View, null, element) : element));
}
globalThis.api = {
  created: Object.keys(created),
  controls: Object.keys(controls),
  mount: (name, value, wrapped) => render(h(App, { first: name === null ? null : [name, value], wrapped })),
  set: (name, value) => set([name, value]),
};`;

const bundles = {
  production: await compile(source, { production: true }),
  development: await compile(source),
};

interface Api {
  readonly created: readonly string[];
  readonly controls: readonly string[];
  mount(name: string | null, value: unknown, wrapped: boolean): void;
  set(name: string, value: unknown): void;
}

/** Every node ID `op` names that it does not create. */
function named(op: Op): number[] {
  switch (op.op) {
    case "create":
      return [];
    case "append":
    case "remove":
      return [op.parent, op.child];
    case "insert":
      return [op.parent, op.child, op.before];
    case "menu_bar":
    case "window":
      return [op.root];
    default:
      return [op.id];
  }
}

/** Ops that name a node native was never sent a `create` for (root 0 exists). */
function unknownIds(batches: readonly Batch[]): string[] {
  const created = new Set([0]);
  const unknown: string[] = [];
  for (const [index, { ops }] of batches.entries())
    for (const op of ops) {
      if (op.op === "create") created.add(op.id);
      for (const id of named(op))
        if (!created.has(id)) unknown.push(`batch ${index}: ${op.op} ${id}`);
    }
  return unknown;
}

const flavours = ["production", "development"] as const;
type Flavour = (typeof flavours)[number];
const { created, controls } = createRealm(bundles.production, {
  environmentService: true,
}).globals.api as Api;

/** What a realm showed: its batches, their JSON and the commits native refused. */
function outcome(realm: ReturnType<typeof createRealm>) {
  const sent = JSON.stringify(realm.batches);
  return {
    sent,
    unknown: unknownIds(realm.batches),
    /** The boundary's fallback text, naming the error it caught, if it rendered. */
    fallback: realm.batches
      .flatMap(({ ops }) => ops)
      .flatMap((op) =>
        op.op === "create" && "raw" in op.kind ? [op.kind.raw] : [],
      )
      .find((text) => text.startsWith("fallback "))
      ?.slice("fallback ".length),
    refused: realm.errors
      .map((entry) => String(entry[0]))
      .filter((text) => /commit failed|rejected/.test(text)),
  };
}

/**
 * Shows each `[name, value]` in turn, the first at mount (null: nothing), as the
 * boundary's child or inside a View.
 */
function play(
  flavour: Flavour,
  shown: readonly (readonly [string, unknown] | null)[],
  wrapped = false,
  options: Parameters<typeof createRealm>[1] = {},
) {
  const realm = createRealm(bundles[flavour], {
    environmentService: true,
    ...options,
  });
  const api = realm.globals.api as Api;
  const [first, ...rest] = shown;
  api.mount(first?.[0] ?? null, first?.[1], wrapped);
  realm.drain();
  for (const next of rest) {
    if (next === null) throw new Error("only the first entry may be empty");
    api.set(next[0], next[1]);
    realm.drain();
  }
  return { realm, ...outcome(realm) };
}

describe.each(flavours)("%s", (flavour) => {
  describe.each([
    ["mount", false],
    ["mount", true],
    ["update", false],
    ["update", true],
  ] as const)("created on %s, in a View: %s", (moment, wrapped) => {
    const at = (name: string) =>
      play(
        flavour,
        moment === "mount" ? [[name, null]] : [null, [name, null]],
        wrapped,
      );

    test.each(controls)("%s mounts", (name) => {
      const { realm, unknown, fallback } = at(name);
      expect(unknown).toEqual([]);
      expect(fallback).toBeUndefined();
      expect(realm.errors).toEqual([]);
    });

    // trap-0 A27: the emitter threw these while creating, after it had given the node
    // an ID; the boundary's commit then destroyed a node native never had, and core
    // stopped the session with `missing`. At mount the boundary was not mounted yet, so
    // React unmounted the whole root instead.
    test.each(created)("%s is refused before anything commits", (name) => {
      const { unknown, fallback, refused } = at(name);
      expect(unknown).toEqual([]);
      expect(fallback).toMatch(/^TypeError: /);
      expect(refused).toEqual([]);
    });
  });

  test("a Layer's declaration is an object on update too", () => {
    for (const bad of [null, "modal"]) {
      const { unknown, fallback, refused } = play(flavour, [
        ["layer", { modal: {} }],
        ["layer", bad],
      ]);
      expect(unknown).toEqual([]);
      expect(refused).toEqual([]);
      expect(fallback).toBe("TypeError: Layer needs a layer declaration");
    }
  });

  test("a TextInput text that is not a string is refused on update", () => {
    const multiline = { multiline: true };
    const { unknown, fallback, refused } = play(flavour, [
      ["element", ["TextInput", { ...multiline, placeholder: "p" }]],
      ["element", ["TextInput", { ...multiline, placeholder: 1 }]],
    ]);
    expect(unknown).toEqual([]);
    expect(refused).toEqual([]);
    expect(fallback).toBe("TypeError: TextInput placeholder must be a string");
  });

  describe("TextInput value null", () => {
    // props-1: null mounted a controlled, empty input and its next update threw in
    // mapSelection; a multiline one threw while creating. Null now is the empty string.
    test.each([{}, { multiline: true }])("in %j", (mode) => {
      const empty = play(flavour, [
        ["element", ["TextInput", { ...mode, value: "" }]],
        ["element", ["TextInput", { ...mode, value: "", placeholder: "p" }]],
      ]);
      const nulled = play(flavour, [
        ["element", ["TextInput", { ...mode, value: null }]],
        ["element", ["TextInput", { ...mode, value: null, placeholder: "p" }]],
        ["element", ["TextInput", { ...mode, value: "", placeholder: "p" }]],
        ["element", ["TextInput", { ...mode, value: null, placeholder: "p" }]],
      ]);
      expect(nulled.fallback).toBeUndefined();
      expect(nulled.refused).toEqual([]);
      expect(nulled.realm.errors).toEqual([]);
      expect(nulled.sent).toBe(empty.sent);
    });
  });

  describe("numeric controls", () => {
    const fields = {
      Slider: [
        "value",
        "default_value",
        "min",
        "max",
        "step",
        "disabled",
        "value_change",
        "slide",
        "track_color",
        "fill_color",
        "thumb_color",
      ],
      Stepper: [
        "value",
        "default_value",
        "min",
        "max",
        "step",
        "wraps",
        "autorepeat",
        "disabled",
        "value_change",
        "date",
      ],
    } as const;

    /** Each batch as native reads it, as JSON that shows an undefined field. */
    function raw(shown: readonly (readonly [string, unknown])[]) {
      const batches: string[] = [];
      play(flavour, shown, false, {
        services: () => ({
          commit(batch: Batch) {
            batchSchema.parse(batch);
            batches.push(
              JSON.stringify(batch, (_, value) =>
                value === undefined ? "undefined" : value,
              ),
            );
          },
        }),
      });
      return batches;
    }

    // props-1: native refused an undefined field at create (an own key is a present
    // one), while an update reset it. Both now take undefined as absent.
    test.each(Object.entries(fields))(
      "an undefined %s field is absent at create, as on update",
      (type, keys) => {
        const declaration = type === "Slider" ? "slider" : "stepper";
        const base = { accessibilityLabel: "n", [declaration]: { max: 10 } };
        const blank = {
          accessibilityLabel: "n",
          [declaration]: {
            ...Object.fromEntries(keys.map((key) => [key, undefined])),
            max: 10,
          },
        };
        expect(raw([["host", [type, blank]]])).toEqual(
          raw([["host", [type, base]]]),
        );
        expect(
          raw([
            ["host", [type, base]],
            ["host", [type, blank]],
          ]),
        ).toHaveLength(1);
      },
    );
  });

  describe("accessibilityRole searchbox", () => {
    const hosts: readonly (readonly [string, Record<string, unknown>])[] = [
      ["View", {}],
      ["Pressable", { onPress() {} }],
      ["Text", { children: "x" }],
      ["Image", { source: { bundle: "a.png" } }],
      ["ActivityIndicator", {}],
      ["Slider", {}],
      ["Stepper", { accessibilityLabel: "s" }],
      ["ScrollView", {}],
    ];
    const searchbox = { accessibilityRole: "searchbox" };

    test.each(hosts)(
      "on %s is refused at mount and on update, naming SearchField",
      (type, props) => {
        for (const shown of [
          [["element", [type, { ...props, ...searchbox }]]],
          [
            ["element", [type, { ...props, accessibilityRole: "button" }]],
            ["element", [type, { ...props, ...searchbox }]],
          ],
        ] as const) {
          const { unknown, fallback, refused } = play(flavour, shown);
          expect(unknown).toEqual([]);
          expect(refused).toEqual([]);
          expect(fallback).toContain("SearchField");
        }
      },
    );

    test("on TextInput is a search field's own role", () => {
      const { sent, fallback, refused } = play(flavour, [
        ["element", ["TextInput", {}]],
        ["element", ["TextInput", searchbox]],
        ["element", ["SearchField", { value: "a" }]],
      ]);
      expect(fallback).toBeUndefined();
      expect(refused).toEqual([]);
      expect(sent.match(/"role":"searchbox"/g)).toHaveLength(2);
    });
  });

  describe("a commit over native's operation limit", () => {
    const MAX_OPS = 100_000;
    /**
     * Mounts a Text with `count` raw children: with the app's View, the sibling Text
     * and its text, 2 * count + 8 operations. `refuse` is the host's verdict on a
     * batch, thrown as native's decoder throws it. Returns the size of every batch
     * the host was given and the commit failure the app was told about.
     */
    function mount(count: number, refuse: (ops: number) => string | null) {
      const sizes: number[] = [];
      const { realm } = play(
        flavour,
        [
          [
            "element",
            ["Text", { children: Array.from({ length: count }, () => "x") }],
          ],
        ],
        false,
        {
          services: () => ({
            commit(batch: Batch) {
              sizes.push(batch.ops.length);
              const reason = refuse(batch.ops.length);
              if (reason !== null) throw new TypeError(reason);
            },
          }),
        },
      );
      const told = realm.errors
        .map((entry) => String(entry[0]))
        .filter((text) => text.startsWith("Tansy commit failed"));
      return { sizes, told };
    }
    const native = (ops: number) =>
      ops > MAX_OPS ? "ops: array entries budget exceeded" : null;

    test("says how many operations it needs and what to use instead", () => {
      // trap-0 A7. Native still gets the batch: it stops the session itself, which
      // is what `tansy dev` shows its error screen for.
      expect(mount(49_996, native)).toEqual({ sizes: [100_000], told: [] });
      expect(mount(49_997, native)).toEqual({
        sizes: [100_002],
        told: [
          "Tansy commit failed: RangeError: one commit needs 100002 native operations; native takes 100000. Use a windowed List. Restart the runtime after correcting the cause.",
        ],
      });
    });

    test("leaves any other refusal as native worded it", () => {
      expect(mount(1, () => "ops[5].text: text_bytes budget exceeded")).toEqual(
        {
          sizes: [10],
          told: [
            "Tansy commit failed: TypeError: ops[5].text: text_bytes budget exceeded. Restart the runtime after correcting the cause.",
          ],
        },
      );
    });
  });
});
