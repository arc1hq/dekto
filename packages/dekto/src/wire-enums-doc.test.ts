import { describe, expect, test } from "vitest";
import { readRepoFile } from "./rust-constants.test-helper.js";
import { readRustWireEnums } from "./wire-enums.test-helper.js";

// docs/protocol.md's tables that list a wire enum's spellings, pinned to dekto-core's
// `wire_enum!` table for that enum (WIRE-ENUMS), in both directions: a spelling the doc
// lists that Rust lacks fails, and so does one Rust declares that the doc leaves out.
// Order is not compared; the doc groups values for the reader. A table lists them either
// in one row's values cell or one per row, as the rows' keys.

const DOC = "docs/protocol.md";

/**
 * One table row: the heading above it, its table's first header cell, its key (the
 * first cell) and its cells.
 */
interface DocRow {
  readonly section: string;
  readonly table: string;
  readonly key: string;
  readonly cells: readonly string[];
  readonly line: number;
}

/**
 * Every table row of `source` below its header. The key is the first cell without
 * backticks and without a trailing version note such as ` (v42)`.
 */
function docRows(source: string): DocRow[] {
  const rows: DocRow[] = [];
  let section = "";
  let table: string | undefined;
  let header = true;
  for (const [index, line] of source.split("\n").entries()) {
    const heading = /^#+ (.+)$/.exec(line);
    if (heading?.[1] !== undefined) section = heading[1];
    if (!line.startsWith("|")) {
      header = true;
      table = undefined;
      continue;
    }
    if (/^\|[\s|:-]+\|$/.test(line)) {
      header = false;
      continue;
    }
    const cells = line
      .slice(1, -1)
      .split("|")
      .map((cell) => cell.trim());
    const key = (cells[0] ?? "").replaceAll("`", "").replace(/ \(v\d+\)$/, "");
    table ??= key;
    if (!header) rows.push({ section, table, key, cells, line: index + 1 });
  }
  return rows;
}

/** The string literals a cell writes as code: `"row"`, `"column"`. */
function spellings(cell: string): string[] {
  return [...cell.matchAll(/`"([^"`\\]*)"`/g)].map(([, value]) => value ?? "");
}

/** A table row whose values cell lists every spelling of the Rust enum `rust`. */
interface Row {
  readonly rust: string;
  readonly section: string;
  readonly key: string;
  /** Another enum whose spellings the cell names by reference instead of listing. */
  readonly with?: string;
}

const STYLE: readonly [string, string][] = [
  ["direction", "Direction"],
  ["justify", "Justify"],
  ["align", "Align"],
  ["flex_wrap", "FlexWrap"],
  ["align_self", "AlignSelf"],
  ["position", "Position"],
  ["border_style", "BorderStyle"],
  ["transition_easing", "TransitionEasing"],
  ["font_weight", "FontWeight"],
  ["font_family", "GenericFontFamily"],
  ["font_style", "FontStyle"],
  ["font_numeric_spacing", "FontNumericSpacing"],
  ["text_align", "TextAlign"],
  ["text_decoration_line", "TextDecorationLine"],
  ["overflow", "Overflow"],
  ["cursor", "Cursor"],
];

const ROWS: readonly Row[] = [
  { rust: "EllipsizeMode", section: "Text props", key: "ellipsize_mode" },
  { rust: "ChevronDirection", section: "Chevron", key: "direction" },
  ...STYLE.map(([key, rust]) => ({ rust, section: "Style values", key })),
  // "`justify`'s values or `"stretch"`".
  {
    rust: "AlignContent",
    section: "Style values",
    key: "align_content",
    with: "Justify",
  },
  { rust: "Direction", section: "Split views", key: "direction" },
  { rust: "DividerDrag", section: "Split views", key: "drag" },
  // The `item` role's cell says which priorities it takes.
  { rust: "ToolbarPriority", section: "Toolbars", key: "item" },
];

/** A table whose rows are keyed by the spellings of `rust`, one row each. */
interface Column {
  readonly rust: string;
  readonly section: string;
  /** The table's first header cell. */
  readonly table: string;
}

const COLUMNS: readonly Column[] = [
  { rust: "ResizeMode", section: "Image", table: "Mode" },
  { rust: "SystemColor", section: "Colour names", table: "System colour" },
  { rust: "Resource", section: "Atomicity and limits", table: "Budget name" },
];

/** Rows that list several quoted values without being one wire enum's table, and why. */
const NOT_ENUMS: readonly {
  readonly section: string;
  readonly key: string;
  readonly why: string;
}[] = [
  {
    section: "Identities and content",
    key: "Patch<T>",
    why: "a patch's forms, two strings beside an object",
  },
];

/** Sections whose tables are history, not the current contract. */
const HISTORY = new Set(["Versions"]);

const RUST = readRustWireEnums();
const ROWS_IN_DOC = docRows(readRepoFile(DOC));

/** The one row at `section` and `key`; throws when there is none or several. */
function rowAt(section: string, key: string): DocRow {
  const found = ROWS_IN_DOC.filter(
    (row) => row.section === section && row.key === key,
  );
  const [row] = found;
  if (found.length !== 1 || row === undefined)
    throw new Error(
      `${DOC}: ${found.length} table rows keyed ${key} under "${section}"`,
    );
  return row;
}

describe("docs/protocol.md enum tables match dekto-core's wire_enum! tables", () => {
  test.each(ROWS)(
    "$section $key ($rust)",
    ({ rust, section, key, with: also }) => {
      const row = rowAt(section, key);
      const listed = spellings(row.cells[1] ?? "");
      expect(new Set(listed).size, `${DOC}:${row.line} repeats a value`).toBe(
        listed.length,
      );
      const included =
        also === undefined ? [] : (RUST.get(also)?.spellings ?? []);
      const declared = RUST.get(rust)?.spellings;
      expect(declared, `no wire_enum! ${rust} in dekto-core`).toBeDefined();
      expect(
        [...listed, ...included].sort(),
        `${DOC}:${row.line} against wire_enum! ${rust}`,
      ).toEqual([...(declared ?? [])].sort());
    },
  );

  test.each(COLUMNS)(
    "$section $table table ($rust)",
    ({ rust, section, table }) => {
      const keys = ROWS_IN_DOC.filter(
        (row) => row.section === section && row.table === table,
      ).map(({ key }) => key);
      expect(
        keys.length,
        `${DOC}: no "${table}" table under "${section}"`,
      ).toBeGreaterThan(0);
      expect(new Set(keys).size, `${DOC}: "${table}" repeats a key`).toBe(
        keys.length,
      );
      const declared = RUST.get(rust)?.spellings;
      expect(declared, `no wire_enum! ${rust} in dekto-core`).toBeDefined();
      expect(
        [...keys].sort(),
        `${DOC} "${table}" against wire_enum! ${rust}`,
      ).toEqual([...(declared ?? [])].sort());
    },
  );

  test("every table cell that lists quoted values is pinned or exempt", () => {
    const covered = (row: DocRow) =>
      ROWS.some(
        ({ section, key }) => row.section === section && row.key === key,
      ) ||
      NOT_ENUMS.some(
        ({ section, key }) => row.section === section && row.key === key,
      );
    const unpinned = ROWS_IN_DOC.filter(
      (row) =>
        !HISTORY.has(row.section) &&
        row.cells.slice(1).some((cell) => spellings(cell).length >= 2) &&
        !covered(row),
    ).map((row) => `${DOC}:${row.line} ${row.section} ${row.key}`);
    expect(unpinned, unpinned.join("; ")).toEqual([]);
    for (const { section, key } of NOT_ENUMS)
      expect(rowAt(section, key)).toBeDefined();
  });
});

describe("the doc table reader", () => {
  test("reads keys, cells, tables and sections, and skips each table's header", () => {
    const source = [
      "## A",
      "",
      "| Field        | Values           |",
      "| ------------ | ---------------- |",
      '| `drag` (v42) | `"a"`, `"b"`     |',
      "",
      "### B",
      "| x | y |",
      "| - | - |",
      '| z | `"c"` or w |',
    ].join("\n");
    expect(docRows(source)).toEqual([
      {
        section: "A",
        table: "Field",
        key: "drag",
        cells: ["`drag` (v42)", '`"a"`, `"b"`'],
        line: 5,
      },
      {
        section: "B",
        table: "x",
        key: "z",
        cells: ["z", '`"c"` or w'],
        line: 10,
      },
    ]);
    expect(
      spellings('`"low"`, `"standard"` (the default) or `"high"`; "x"'),
    ).toEqual(["low", "standard", "high"]);
  });
});
