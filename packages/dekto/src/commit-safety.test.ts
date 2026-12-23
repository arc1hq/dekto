import { describe, expect, test } from "vitest";
import { REPORTING_BOUNDARY_SOURCE } from "./app-source.test-helper.js";
import type { Batch, Op } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { compile, createRealm } from "./realm.test-helper.js";

// What an app sees when a host element carries a value native refuses: a boundary shows
// its fallback (which names the error), or the value is repaired, and every batch is one
// core applies. These values reach native only through untyped code (a cast, `any` or
// JSON), except `accessibilityRole="searchbox"`, which the types allowed before.
const source = `
import { Component, createElement as h, useContext, useState } from "react";
import * as dekto from "./src/index.ts";
import { RootPortalContext } from "./src/modal.ts";
const { render, Text, View } = dekto;
const tokens = [{ target: null }, { target: null }];
${REPORTING_BOUNDARY_SOURCE}
function Portal(props) {
  return useContext(RootPortalContext)(h("Layer", { accessibilityLabel: "l", ...props }));
}
function Title({ options }) {
  dekto.useWindowTitle("ok", options);
  return null;
}
function Menus({ spec }) {
  dekto.useMenuBar(spec);
  return null;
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
  element: ([type, props]) => h(dekto[type], props),
  // value: [host type, props]
  host: ([type, props]) => h(type, props),
  layer: (layer) => h(Portal, { layer }),
  // value: useWindowTitle's options, with the title "ok"
  title: (options) => h(Title, { options }),
  // value: a useMenuBar spec
  menu: (spec) => h(Menus, { spec }),
  // value: [token index, label]: a raw View anchoring a portal popover by token, as a
  // component would, but with a token it can switch, which no public component does.
  anchored: ([index, label]) => h(View, null,
    h("View", { anchor: tokens[index], accessibilityLabel: label }),
    h(Portal, { layer: { popover: { anchor: tokens[index], initial_focus: "first" } } })),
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
    case "open_window":
      return [];
    case "append":
    case "remove":
      return [op.parent, op.child];
    case "insert":
      return [op.parent, op.child, op.before];
    case "menu_bar":
    case "status_items":
    case "window":
    case "close_window":
      return [op.root];
    default:
      return [op.id];
  }
}

/** Ops that name a node native was never sent a `create` or `open_window` for (root 0 exists). */
function unknownIds(batches: readonly Batch[]): string[] {
  const created = new Set([0]);
  const unknown: string[] = [];
  for (const [index, { ops }] of batches.entries())
    for (const op of ops) {
      if (op.op === "create") created.add(op.id);
      if (op.op === "open_window") created.add(op.root);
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
        .filter((text) => text.startsWith("Dekto commit failed"));
      return { sizes, told };
    }
    const native = (ops: number) =>
      ops > MAX_OPS ? "ops: array entries budget exceeded" : null;

    test("is sent and left for native to report, once", () => {
      // trap-0 A7. Native still gets the batch: it stops the session itself and its stop
      // says how many operations the commit needed, which is what `dekto dev` shows its
      // error screen for. A line of the renderer's own would be a second report.
      expect(mount(49_996, native)).toEqual({ sizes: [100_000], told: [] });
      expect(mount(49_997, native)).toEqual({ sizes: [100_002], told: [] });
    });

    test("stops the renderer all the same", () => {
      const sizes: number[] = [];
      const { realm } = play(
        flavour,
        [
          [
            "element",
            ["Text", { children: Array.from({ length: 49_997 }, () => "x") }],
          ],
          ["element", ["Text", { children: "after" }]],
        ],
        false,
        {
          services: () => ({
            commit(batch: Batch) {
              sizes.push(batch.ops.length);
              const reason = native(batch.ops.length);
              if (reason !== null) throw new TypeError(reason);
            },
          }),
        },
      );
      // The second commit is never sent.
      expect(sizes).toEqual([100_002]);
      expect(realm.errors).toEqual([]);
    });

    test("leaves any other refusal as native worded it", () => {
      expect(mount(1, () => "ops[5].text: text_bytes budget exceeded")).toEqual(
        {
          sizes: [10],
          told: [
            "Dekto commit failed: TypeError: ops[5].text: text_bytes budget exceeded. Restart the runtime after correcting the cause.",
          ],
        },
      );
    });
  });
});

// f12 (trap-0 A25): accessibility text through untyped code. A number or bigint is
// spoken as React renders it, `String()`; any other non-string is refused at render,
// naming the app's prop. Falsy values stay "no text", as before.
describe.each(flavours)(
  "%s: accessibility text that is not a string",
  (flavour) => {
    const hosts: readonly (readonly [string, Record<string, unknown>])[] = [
      ["View", {}],
      ["Text", { children: "x" }],
      ["TextInput", {}],
    ];
    const texts = [
      "accessibilityLabel",
      "aria-label",
      "accessibilityHint",
      "tooltip",
    ] as const;
    const huge = 10n ** 5000n;
    /** What a value is sent as: the same batches as this string, or absence. */
    const coerced: readonly (readonly [unknown, string | undefined])[] = [
      [12, "12"],
      [-1.5, "-1.5"],
      [12n, "12"],
      // Cut to MAX_ACCESSIBILITY_TEXT_BYTES like any long text.
      [huge, String(huge)],
      [0, undefined],
      [-0, undefined],
      [Number.NaN, undefined],
      [0n, undefined],
      [false, undefined],
    ];
    const refused: readonly unknown[] = [true, {}, Symbol("label")];

    describe.each(hosts)("on %s", (type, base) => {
      const at = (moment: "mount" | "update", prop: string, value: unknown) =>
        play(flavour, [
          ...(moment === "update"
            ? [["element", [type, { ...base, [prop]: "ok" }]] as const]
            : []),
          ["element", [type, { ...base, [prop]: value }]],
        ]);

      describe.each(["mount", "update"] as const)("on %s", (moment) => {
        test.each(texts)("%s coerces a number or bigint", (prop) => {
          for (const [value, text] of coerced) {
            const { sent, fallback, refused: native } = at(moment, prop, value);
            expect(fallback).toBeUndefined();
            expect(native).toEqual([]);
            expect(sent).toBe(at(moment, prop, text).sent);
          }
        });

        test.each(texts)("%s refuses any other non-string", (prop) => {
          for (const value of refused) {
            const {
              unknown,
              fallback,
              refused: native,
            } = at(moment, prop, value);
            expect(unknown).toEqual([]);
            expect(native).toEqual([]);
            expect(fallback).toBe(`TypeError: ${prop} must be a string`);
          }
        });
      });
    });

    // These have a numeric `length`, so they take the fast path every string label
    // takes, which checks no type: they are refused at the same place, but by the
    // engine's own TypeError, which names no prop.
    test.each([
      ["a function", () => "x"],
      ["an array", ["x"]],
    ])("%s is refused too", (_, value) => {
      for (const moment of [
        [],
        [["element", ["View", { tooltip: "ok" }]]],
      ] as const) {
        const { unknown, fallback, refused } = play(flavour, [
          ...moment,
          ["element", ["View", { tooltip: value }]],
        ]);
        expect(unknown).toEqual([]);
        expect(refused).toEqual([]);
        expect(fallback).toMatch(/^TypeError: /);
      }
    });

    test("the refusal names the alias that was read", () => {
      const named = (props: Record<string, unknown>) =>
        play(flavour, [["element", ["View", props]]]).fallback;
      expect(named({ accessibilityLabel: "a", "aria-label": {} })).toBe(
        "TypeError: aria-label must be a string",
      );
      expect(named({ accessibilityLabel: {}, "aria-label": undefined })).toBe(
        "TypeError: accessibilityLabel must be a string",
      );
      expect(named({ accessibilityLabel: {}, "aria-label": null })).toBe(
        "TypeError: accessibilityLabel must be a string",
      );
    });

    test("a number label that equals its string sends no patch", () => {
      const { realm } = play(flavour, [
        ["element", ["View", { accessibilityLabel: "12" }]],
        ["element", ["View", { accessibilityLabel: 12 }]],
        ["element", ["View", { accessibilityLabel: 12n }]],
      ]);
      expect(realm.batches).toHaveLength(1);
    });
  },
);
// f12: a refused update changes nothing in the emitter. Here a List's accessibility
// label is refused in the same commit that changes its selection: before f12 the
// failed update had already queued the selection request, so that commit's batch still
// carried a `set_list_selection` for a View whose own patch never went out. The row
// space case is a guard: the update dropped the committed rows too, which no batch shows
// because the fallback then destroys the list.
describe.each(flavours)("%s: a refused List update", (flavour) => {
  const list = {
    data: ["a", "b"],
    keyExtractor: String,
    renderItem: () => null,
    itemExtent: 20,
    selectionMode: "single",
    onSelectionChange() {},
    accessibilityLabel: "ok",
  };
  /** The list ops of every batch after the first, which mounted the list. */
  const later = (change: Record<string, unknown>) => {
    const { realm, unknown, fallback, refused } = play(flavour, [
      ["element", ["List", list]],
      ["element", ["List", { ...list, ...change }]],
    ]);
    expect(unknown).toEqual([]);
    expect(refused).toEqual([]);
    return {
      fallback,
      ops: realm.batches
        .slice(1)
        .flatMap(({ ops }) => ops)
        .flatMap(({ op }) =>
          op === "set_list_selection" || op === "list_rows" ? [op] : [],
        ),
    };
  };

  test.each([
    ["a new selection", { selection: ["b"] }, "set_list_selection"],
    ["a windowed row space", { windowed: true }, "list_rows"],
  ] as const)("with %s sends none of it", (_, change, op) => {
    expect(later(change)).toEqual({ fallback: undefined, ops: [op] });
    expect(later({ ...change, accessibilityLabel: {} })).toEqual({
      fallback: "TypeError: accessibilityLabel must be a string",
      ops: [],
    });
  });
});

// The anchor token is the one state change `update` makes before its checks: a popover
// in the same commit resolves its anchor through the token at flush, so the token must
// name this element even when the element's own update is refused. Set after the checks,
// it named nothing and flush threw an internal invariant.
describe.each(flavours)("%s: a refused update of an anchor", (flavour) => {
  test("still anchors a popover that switched to its new token", () => {
    const { unknown, fallback, refused } = play(flavour, [
      ["anchored", [0, "ok"]],
      ["anchored", [1, {}]],
    ]);
    expect(unknown).toEqual([]);
    expect(refused).toEqual([]);
    expect(fallback).toBe("TypeError: accessibilityLabel must be a string");
  });
});

// f13 (trap-0 A25, the rest): values only untyped code (`any`, JSON) can pass, which
// native decodes strictly. Before f13 each reached native, which refused the whole
// batch and stopped the session, a boundary above or not. Each is now refused at
// render, or by `update` before it changes any state, with a TypeError that names the
// app's prop (and, for an enumerated prop, the value).
describe.each(flavours)(
  "%s: untyped values native decodes strictly",
  (flavour) => {
    type Shown = readonly [string, unknown];
    interface Row {
      readonly name: string;
      readonly show: (value: unknown) => Shown;
      /** Valid values, each with a piece of the JSON its mount sends. */
      readonly good: readonly (readonly [unknown, string])[];
      readonly bad: readonly unknown[];
      readonly message: (value: unknown) => string;
    }
    const view = (props: object): Shown => ["element", ["View", props]];
    const state =
      (field: string) =>
      (value: unknown): Shown =>
        view({ accessibilityState: { [field]: value } });
    const command = (fields: object): Shown => [
      "menu",
      {
        menus: [
          { label: "File", items: [{ label: "x", onSelect() {}, ...fields }] },
        ],
      },
    ];
    const modal =
      (type: string, prop: string) =>
      (value: unknown): Shown => [
        "element",
        [type, { accessibilityLabel: "m", [prop]: value }],
      ];
    const toolbarItem = (value: unknown): Shown => [
      "element",
      ["ToolbarItem", { label: "t", selected: value }],
    ];
    const shown = (value: unknown) =>
      typeof value === "string" ? JSON.stringify(value) : String(value);
    const boolean = (prop: string) => () =>
      `TypeError: ${prop} must be a boolean`;
    const unknownValue = (prop: string) => (value: unknown) =>
      `TypeError: Unknown ${prop} ${shown(value)}`;
    const notBooleans = [1, 0, "yes", "", {}];
    const rows: readonly Row[] = [
      ...(["selected", "expanded"] as const).map((field) => ({
        name: `accessibilityState.${field}`,
        show: state(field),
        good: [
          [true, `{"state":{"${field}":true}}`],
          [false, `{"state":{"${field}":false}}`],
        ] as const,
        bad: notBooleans,
        message: boolean(`accessibilityState.${field}`),
      })),
      {
        name: "accessibilityState.checked",
        show: state("checked"),
        good: [
          [true, '{"state":{"checked":true}}'],
          [false, '{"state":{"checked":false}}'],
          ["mixed", '{"state":{"checked":"mixed"}}'],
        ],
        bad: [...notBooleans, "half"],
        message: () =>
          'TypeError: accessibilityState.checked must be a boolean or "mixed"',
      },
      {
        name: "accessibilityState",
        show: (value) => view({ accessibilityState: value }),
        good: [
          [{ disabled: true }, '{"state":{"disabled":true}}'],
          [{ busy: true }, '{"state":{"busy":true}}'],
        ],
        bad: [true, 1, "selected"],
        message: () => "TypeError: accessibilityState must be an object",
      },
      {
        name: "accessibilityRole",
        show: (value) => view({ accessibilityRole: value }),
        good: [
          ["header", '"accessibility":{"role":"header"}'],
          ["none", '"accessibility":{"role":"none"}'],
          ["grid", '"accessibility":{"role":"grid"}'],
        ],
        // "constructor" is a key every object inherits, not a role.
        bad: ["heading", "constructor", "", null, 1],
        message: unknownValue("accessibilityRole"),
      },
      {
        name: "editable",
        show: (value) => ["element", ["TextInput", { editable: value }]],
        good: [
          [true, '"editable":true'],
          [false, '"editable":false'],
        ],
        bad: [...notBooleans, null],
        message: boolean("editable"),
      },
      {
        name: "edited",
        show: (value) => ["title", { edited: value }],
        good: [
          [true, '"title":"ok","edited":true'],
          [false, '"title":"ok","edited":false'],
        ],
        bad: notBooleans,
        message: boolean("edited"),
      },
      ...(["checked", "disabled"] as const).map((field) => ({
        name: `menu item ${field}`,
        show: (value: unknown) => command({ [field]: value }),
        good: [
          [true, `"${field}":true`],
          [false, `"${field}":false`],
        ] as const,
        bad: notBooleans,
        message: boolean(field),
      })),
      {
        name: "menu item role",
        show: (value) => [
          "menu",
          { menus: [{ label: "File", items: [{ role: value }] }] },
        ],
        good: [
          ["copy", '"items":[{"role":"copy"}]'],
          ["services", '"items":[{"role":"services"}]'],
        ],
        bad: ["reload", "constructor", null, 1],
        message: unknownValue("menu item role"),
      },
      {
        name: "standard menu",
        show: (value) => ["menu", { menus: [value] }],
        good: [
          ["edit", '"menus":[{"standard":"edit"}]'],
          ["window", '"menus":[{"standard":"window"}]'],
        ],
        bad: ["view", "constructor", ""],
        message: unknownValue("standard menu"),
      },
      ...["Modal", "Sheet"].map((type) => ({
        name: `${type} visible`,
        show: modal(type, "visible"),
        good: [[true, '"open":true']] as const,
        bad: notBooleans,
        message: boolean("visible"),
      })),
      {
        name: "ToolbarItem selected",
        show: toolbarItem,
        good: [
          [true, '"state":{"checked":true}'],
          [false, '"state":{"checked":false}'],
        ],
        bad: notBooleans,
        message: boolean("selected"),
      },
      {
        name: "Modal animationType",
        show: modal("Modal", "animationType"),
        good: [
          ["none", '"animation":"none"'],
          ["fade", '"animation":"fade"'],
          ["slide", '"animation":"slide"'],
        ],
        bad: ["flip", "constructor", 1],
        message: unknownValue("animationType"),
      },
    ];

    describe.each(rows)("$name", (row) => {
      const [first] = row.good;
      if (!first) throw new Error("a row needs a valid value");
      test.each(["mount", "update"] as const)(
        "a bad value is refused on %s, naming the prop",
        (moment) => {
          for (const value of row.bad) {
            const { unknown, fallback, refused } = play(
              flavour,
              moment === "mount"
                ? [row.show(value)]
                : [row.show(first[0]), row.show(value)],
            );
            expect(unknown).toEqual([]);
            expect(refused).toEqual([]);
            expect(fallback).toBe(row.message(value));
          }
        },
      );

      test("each valid value is sent, at mount and on update", () => {
        for (const [value, wire] of row.good) {
          const mounted = play(flavour, [row.show(value)]);
          expect(mounted.fallback).toBeUndefined();
          expect(mounted.realm.errors).toEqual([]);
          expect(mounted.sent).toContain(wire);
          for (const [other] of row.good) {
            const updated = play(flavour, [row.show(other), row.show(value)]);
            expect(updated.fallback).toBeUndefined();
            expect(updated.realm.errors).toEqual([]);
          }
        }
      });
    });

    test("null in an accessibilityState field is not declared, as undefined is", () => {
      const absent = play(flavour, [
        view({}),
        view({ accessibilityState: { expanded: true } }),
        view({ accessibilityState: {} }),
        view({ accessibilityState: { selected: false, checked: "mixed" } }),
        view({ accessibilityState: { selected: false } }),
      ]);
      const nulled = play(flavour, [
        view({ accessibilityState: null }),
        view({ accessibilityState: { expanded: true } }),
        view({
          accessibilityState: { selected: null, checked: null, expanded: null },
        }),
        view({ accessibilityState: { selected: false, checked: "mixed" } }),
        view({ accessibilityState: { selected: false, checked: null } }),
      ]);
      expect(nulled.fallback).toBeUndefined();
      expect(nulled.realm.errors).toEqual([]);
      expect(nulled.sent).toBe(absent.sent);
    });

    // A falsy state declares nothing, as before f13: `cond && { selected: true }` is a
    // common way to write one.
    test.each([false, 0, ""])(
      "a falsy accessibilityState (%o) declares nothing",
      (value) => {
        const absent = play(flavour, [
          view({}),
          view({ accessibilityLabel: "a" }),
        ]);
        const falsy = play(flavour, [
          view({ accessibilityState: value }),
          view({ accessibilityLabel: "a", accessibilityState: value }),
        ]);
        expect(falsy.fallback).toBeUndefined();
        expect(falsy.realm.errors).toEqual([]);
        expect(falsy.sent).toBe(absent.sent);
      },
    );

    // A guard: these already took null as their default, which must not change.
    test.each([
      ["edited", (value: unknown) => ["title", { edited: value }] as const],
      ["menu item checked", (value: unknown) => command({ checked: value })],
      ["menu item disabled", (value: unknown) => command({ disabled: value })],
      ["Modal visible", modal("Modal", "visible")],
      ["Sheet visible", modal("Sheet", "visible")],
      ["Modal animationType", modal("Modal", "animationType")],
      ["ToolbarItem selected", toolbarItem],
    ] as const)("a null %s is its default", (_, show) => {
      const nulled = play(flavour, [show(null)]);
      expect(nulled.fallback).toBeUndefined();
      expect(nulled.realm.errors).toEqual([]);
      expect(nulled.sent).toBe(play(flavour, [show(undefined)]).sent);
    });
  },
);

// tidy-1: a style key whose value is undefined is not set, as in React Native, where
// `style={{ width: cond ? 10 : undefined }}` is common. Before, the key's validator
// refused it and the boundary showed a TypeError.
describe.each(flavours)("%s: a style key set to undefined", (flavour) => {
  const styled = (style: unknown): readonly [string, unknown] => [
    "element",
    ["View", { style }],
  ];
  const keys = [
    ["width", 10],
    ["margin", 4],
    ["backgroundColor", "#ff0000"],
    ["flex", 1],
  ] as const;

  test.each(keys)("%s is absent at mount", (key) => {
    const absent = play(flavour, [styled({ height: 1 })]);
    const shown = play(flavour, [styled({ height: 1, [key]: undefined })]);
    expect(shown.fallback).toBeUndefined();
    expect(shown.realm.errors).toEqual([]);
    expect(shown.sent).toBe(absent.sent);
  });

  test.each(keys)("%s is absent on update", (key, value) => {
    const absent = play(flavour, [
      styled({ height: 1, [key]: value }),
      styled({ height: 1 }),
      styled({ height: 2 }),
    ]);
    const shown = play(flavour, [
      styled({ height: 1, [key]: value }),
      styled({ height: 1, [key]: undefined }),
      styled({ height: 2, [key]: undefined }),
    ]);
    expect(shown.fallback).toBeUndefined();
    expect(shown.realm.errors).toEqual([]);
    expect(shown.sent).toBe(absent.sent);
  });

  // React Native flattens a style array key by key, so a later undefined unsets it.
  test("a later undefined in a style array unsets the key", () => {
    const absent = play(flavour, [styled({ height: 1 })]);
    const shown = play(flavour, [
      styled([{ height: 1, width: 10 }, { width: undefined }]),
    ]);
    expect(shown.fallback).toBeUndefined();
    expect(shown.sent).toBe(absent.sent);
  });
});
