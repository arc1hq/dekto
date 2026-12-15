import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import {
  readRustWireEnums,
  readSiteSpellings,
  rustWireEnums,
  type Site,
  stringList,
} from "./wire-enums.test-helper.js";

// Every TypeScript list of a wire enum's spellings, pinned to dekto-core's `wire_enum!`
// table for that enum (WIRE-ENUMS). The Rust side is read from source, so a changed
// spelling on either side fails here by enum name, including spellings no fixture uses.

const SCHEMA = "protocol.schema.ts";
const LIST = String.raw`\[([^\]]*)\]`;

/** `[export ]const <name> = z.enum([…])` in the schema. */
const declared = (name: string, count = 1): Site => ({
  file: SCHEMA,
  site: new RegExp(String.raw`\bconst ${name} = z\.enum\(${LIST}\)`),
  count,
});

/** `<key>: z.enum([…])`, or `<key>: patch(z.enum([…]))`, in the schema. */
const keyed = (key: string, count = 1): Site => ({
  file: SCHEMA,
  site: new RegExp(String.raw`\b${key}: (?:patch\()?z\.enum\(${LIST}\)`),
  count,
});

/** `<key>: z.enum([…])` in the strict object whose `tag: z.literal("<value>")` precedes it. */
const tagged = (tag: string, value: string, key: string): Site => ({
  file: SCHEMA,
  site: new RegExp(
    String.raw`\b${tag}: z\.literal\("${value}"\),[^}]*?\b${key}: z\.enum\(${LIST}\)`,
  ),
});

/** A wire enum and the TypeScript sites that, concatenated, list its spellings. */
interface Row {
  readonly rust: string;
  readonly sites: readonly Site[];
  /**
   * Why the TypeScript list holds the same spellings in another order. Only these
   * rows compare as sets; serde's errors list Rust's order, so neither side is
   * reordered by a refactor.
   */
  readonly unordered?: string;
}

const ROWS: readonly Row[] = [
  // Style
  { rust: "Direction", sites: [declared("direction")] },
  { rust: "Justify", sites: [declared("justify")] },
  { rust: "Align", sites: [declared("align")] },
  { rust: "FlexWrap", sites: [declared("flexWrap")] },
  { rust: "AlignContent", sites: [declared("alignContent")] },
  { rust: "AlignSelf", sites: [declared("alignSelf")] },
  { rust: "TextAlign", sites: [declared("textAlign")] },
  { rust: "FontWeight", sites: [declared("fontWeight")] },
  { rust: "GenericFontFamily", sites: [declared("genericFontFamily")] },
  { rust: "FontStyle", sites: [declared("fontStyle")] },
  { rust: "FontNumericSpacing", sites: [declared("fontNumericSpacing")] },
  { rust: "BorderStyle", sites: [declared("borderStyle")] },
  { rust: "TextDecorationLine", sites: [declared("textDecorationLine")] },
  { rust: "Overflow", sites: [declared("overflow")] },
  { rust: "Cursor", sites: [declared("cursor")] },
  { rust: "Position", sites: [declared("position")] },
  { rust: "TransitionEasing", sites: [keyed("transition_easing")] },
  { rust: "SystemColor", sites: [declared("systemColor")] },
  // Props and View declarations
  { rust: "Scroll", sites: [declared("scroll")] },
  {
    rust: "AccessibilityRole",
    sites: [declared("accessibilityRole")],
    unordered:
      "Rust declares TextBox before SearchBox; the schema lists searchbox first",
  },
  { rust: "AccessibilityLive", sites: [keyed("live")] },
  { rust: "FocusGroupActivation", sites: [keyed("activation")] },
  {
    rust: "FocusGroupOrientation",
    // A grid's `both` is its own union arm, since only a grid takes `columns`.
    sites: [
      keyed("orientation"),
      { file: SCHEMA, site: /\borientation: z\.literal\(("both")\)/ },
    ],
  },
  { rust: "ChevronDirection", sites: [keyed("direction")] },
  { rust: "ToolbarPriority", sites: [keyed("priority")] },
  { rust: "DividerDrag", sites: [keyed("drag")] },
  { rust: "EllipsizeMode", sites: [keyed("ellipsize_mode", 2)] },
  { rust: "InputEnter", sites: [keyed("enter")] },
  { rust: "ResizeMode", sites: [declared("resizeMode")] },
  // Lists
  {
    rust: "ListRowKind",
    // Each kind is its own union arm of a metadata entry, with its own sticky rule.
    sites: ["item", "header", "decoration"].map((kind) => ({
      file: SCHEMA,
      site: new RegExp(
        String.raw`\bkind: z\.literal\(("${kind}")\),\s*(?:sticky|\})`,
      ),
    })),
  },
  { rust: "ListAxis", sites: [keyed("axis", 2)] },
  { rust: "SelectionMode", sites: [keyed("mode")] },
  { rust: "SelectionHighlight", sites: [keyed("highlight")] },
  // Layers
  { rust: "LayerAnimation", sites: [declared("layerAnimation")] },
  { rust: "PopoverSide", sites: [keyed("side")] },
  { rust: "PopoverAlign", sites: [keyed("align")] },
  {
    rust: "PopoverNavigation",
    sites: [keyed("navigation")],
    unordered:
      "Rust declares Menu, None, Tab; the schema lists menu, tab, none as protocol.ts does",
  },
  { rust: "PopoverInitialFocus", sites: [keyed("initial_focus")] },
  // Menu bar
  { rust: "MenuModifier", sites: [declared("menuModifier")] },
  { rust: "MenuRole", sites: [keyed("role")] },
  { rust: "StandardMenu", sites: [keyed("standard")] },
  // Status items
  { rust: "StatusRole", sites: [declared("statusRole")] },
  // Host objects
  { rust: "TitlebarStyle", sites: [keyed("style")] },
  { rust: "ColorScheme", sites: [keyed("color_scheme")] },
  {
    rust: "LinkOperation",
    sites: [
      {
        file: SCHEMA,
        site: new RegExp(
          String.raw`linkingRequestSchema = exactHostObject\(\{[^}]*?\bop: z\.enum\(${LIST}\)`,
        ),
      },
    ],
  },
  {
    rust: "AlertLevel",
    sites: [{ file: "host.ts", site: /\blevel: ((?:"\w+"(?: \| )?)+);/ }],
  },
  {
    rust: "NotificationOp",
    // One overload of the notifications member per op, in dekto-core's order.
    sites: [
      { file: "host.ts", site: /\(request: \{ op: ("listen") \}\)/ },
      {
        file: "host.ts",
        site: /\bop: ("get_permission" \| "request_permission");/,
      },
      { file: "host.ts", site: /& \{ op: ("post") \}\)/ },
    ],
  },
  {
    rust: "NotificationPermission",
    sites: [
      { file: "host.ts", site: /\btype NotificationPermission =\s*\|([^;]*);/ },
    ],
  },
  // Events
  { rust: "DisclosureAction", sites: [keyed("action")] },
  { rust: "DisclosureInput", sites: [tagged("kind", "disclosure", "input")] },
  { rust: "ReorderInput", sites: [tagged("kind", "reorder", "input")] },
  { rust: "ImageErrorCode", sites: [tagged("kind", "image_error", "code")] },
  // Apply errors
  { rust: "MenuBarError", sites: [tagged("code", "menu_bar", "reason")] },
  {
    rust: "StatusItemsError",
    sites: [tagged("code", "status_items", "reason")],
  },
  { rust: "WindowReason", sites: [tagged("code", "window", "reason")] },
  {
    rust: "Resource",
    sites: [keyed("resource")],
    unordered:
      "Rust groups the budgets by subsystem; the schema lists the tree budgets first as protocol.ts does",
  },
];

/** Wire enums no TypeScript list spells, and why. */
const NO_LIST: Readonly<Record<string, string>> = {
  Priority:
    "each event schema writes its own priority as a z.literal; no list names all three",
};

/** Schema `z.enum`s that are tags of a tagged union, not a `wire_enum!` table. */
const NOT_WIRE_ENUMS: readonly { readonly why: string; readonly site: Site }[] =
  [
    {
      why: "the kinds of events that carry nothing but their node (EventKind has data)",
      site: { file: SCHEMA, site: /\bkind: z\.enum\(\[\s*"press"/ },
    },
    {
      why: "the two value-request op tags (Op has data)",
      site: { file: SCHEMA, site: /\bop: z\.enum\(\["set_slider_value"/ },
    },
    {
      why: "the apply-error codes that carry only an id (Reason has data)",
      site: { file: SCHEMA, site: /\bcode: z\.enum\(\[\s*"input_text"/ },
    },
  ];

const RUST = readRustWireEnums();

describe("wire enum spellings match dekto-core's wire_enum! tables", () => {
  test.each(ROWS)("$rust", ({ rust, sites, unordered }) => {
    const declaration = RUST.get(rust);
    expect(declaration, `no wire_enum! ${rust} in dekto-core`).toBeDefined();
    const typescript = sites.flatMap(
      (site) => readSiteSpellings(site).spellings,
    );
    const expected = declaration?.spellings ?? [];
    if (unordered === undefined) expect(typescript).toEqual(expected);
    else {
      expect(typescript).not.toEqual(expected);
      expect([...typescript].sort()).toEqual([...expected].sort());
    }
  });

  test("every wire_enum! has a row or a stated reason it has no list", () => {
    const listed = new Set([
      ...ROWS.map(({ rust }) => rust),
      ...Object.keys(NO_LIST),
    ]);
    expect([...RUST.keys()].filter((name) => !listed.has(name))).toEqual([]);
    expect([...listed].filter((name) => !RUST.has(name))).toEqual([]);
    for (const name of Object.keys(NO_LIST))
      expect(
        ROWS.some(({ rust }) => rust === name),
        name,
      ).toBe(false);
  });

  test("every z.enum in the schema is pinned or is a tagged union's tag", () => {
    const source = readFileSync(new URL(SCHEMA, import.meta.url), "utf8");
    const ranges = [
      ...ROWS.flatMap(({ sites }) => sites),
      ...NOT_WIRE_ENUMS.map(({ site }) => site),
    ]
      .filter(({ file }) => file === SCHEMA)
      .flatMap((site) => {
        if (NOT_WIRE_ENUMS.some((exempt) => exempt.site === site)) {
          const hits = [...source.matchAll(new RegExp(site.site, "g"))];
          expect(hits, String(site.site)).toHaveLength(1);
          return hits.map((hit) => ({
            start: hit.index,
            end: hit.index + hit[0].length,
          }));
        }
        return readSiteSpellings(site).ranges;
      });
    const unpinned = [...source.matchAll(/z\.enum\(/g)]
      .filter(
        ({ index }) =>
          !ranges.some(({ start, end }) => index >= start && index < end),
      )
      .map(
        ({ index }) => `${SCHEMA}:${source.slice(0, index).split("\n").length}`,
      );
    expect(unpinned).toEqual([]);
  });
});

describe("the readers fail loudly on what they do not recognise", () => {
  test("a wire_enum! line outside the grammar throws with its place", () => {
    const source =
      'wire_enum! {\n    pub enum A {\n        B = "b",\n        C,\n    }\n}\n';
    expect(() => rustWireEnums(source, "a.rs")).toThrow(
      "a.rs:4: unrecognised wire_enum! line: C,",
    );
  });

  test("a wire_enum! invocation reads its spellings in declaration order", () => {
    const source =
      'wire_enum! {\n    /// Doc.\n    #[derive(Debug)]\n    pub enum A {\n        /// One.\n        #[default]\n        One = "one",\n        TwoWords = "two_words",\n    }\n}\n';
    expect(rustWireEnums(source, "a.rs")).toEqual([
      { name: "A", file: "a.rs", spellings: ["one", "two_words"] },
    ]);
  });

  test("a capture that is not a list of string literals throws", () => {
    expect(stringList('\n  "a",\n  "b",\n', "x")).toEqual(["a", "b"]);
    expect(stringList('"a" | "b"', "x")).toEqual(["a", "b"]);
    expect(() => stringList('"a", other', "x")).toThrow(
      "not a list of string literals",
    );
    expect(() => stringList("", "x")).toThrow("empty list");
  });

  test("a site that matches another number of times throws", () => {
    expect(() => readSiteSpellings(keyed("axis"))).toThrow(
      "expected 1 match of",
    );
  });
});
