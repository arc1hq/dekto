import { readdirSync, readFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { describe, expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import { readFixture } from "./fixture.test-helper.js";
import type { Host } from "./host.js";
import { enUSLocale } from "./locale.test-helper.js";
import {
  type Batch,
  MAX_ASPECT_RATIO,
  MAX_KEY_BYTES,
  MAX_LIST_COUNT,
  MAX_REQUEST_ROWS,
  MAX_SPLIT_PANES,
  MAX_TABLE_COLUMN,
  MAX_TEXT_BYTES,
  MIN_ASPECT_RATIO,
  PROTOCOL_VERSION,
} from "./protocol.js";
import {
  accessibilityRole,
  acknowledgementSchema,
  alignSelf,
  applyErrorSchema,
  batchSchema,
  chevron as chevronSchema,
  clipboardRequestSchema,
  environmentSchema,
  eventSchema,
  flexWrap,
  fontFamily,
  fontWeight,
  layer,
  propsPatch,
  props as propsSchema,
  reasonSchema,
  startupSchema,
  styleSchema,
  tableCell as tableCellSchema,
  table as tableSchema,
  urlSchema,
} from "./protocol.schema.js";
import { startupEnvironment } from "./realm.test-helper.js";
import {
  isBatch,
  isClipboardRequest,
  isEnvironmentSnapshot,
  isLinkRequest,
  isStartup,
} from "./validate.js";
import {
  type LocalePatternKind,
  localePatternError,
  localeWireBytes,
} from "./validate-locale.js";

const directory = new URL("../../../fixtures/protocol/", import.meta.url);
const files = readdirSync(directory).filter((name) => name.endsWith(".json"));
describe("shared decode outcomes", () => {
  test("discovers fixtures", () => expect(files.length).toBeGreaterThan(0));
  for (const name of files) {
    const fixture = readFixture<{
      steps: { batch: unknown; decode_error?: boolean; error?: unknown }[];
      events?: { event: unknown; decode_error?: boolean }[];
      startup?: unknown;
      acknowledgement?: unknown;
    }>(`protocol/${name}`);
    for (const [index, step] of fixture.steps.entries()) {
      if (step.error)
        test(`${name} error ${index}`, () =>
          expect(applyErrorSchema.safeParse(step.error).success).toBe(true));
      test(`${name} step ${index}`, () =>
        expect(isBatch(step.batch)).toBe(step.decode_error !== true));
    }
    for (const [index, entry] of (fixture.events ?? []).entries()) {
      test(`${name} event ${index}`, () => {
        const decoded = eventSchema.safeParse(entry.event);
        expect(decoded.success).toBe(entry.decode_error !== true);
        // A valid event decodes to exactly the fixture value, so it re-encodes unchanged.
        if (decoded.success)
          expect(JSON.parse(JSON.stringify(decoded.data))).toStrictEqual(
            entry.event,
          );
      });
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

// The loaders fill in the current version only where a fixture leaves it out, and only
// at the places they name; elsewhere a stated version is the point of the case.
test("the fixture loader fills in the current version at its places only", () => {
  const map = readFixture<
    Record<string, readonly { value: Record<string, unknown> }[]>
  >("protocol/root-map-only.json");
  expect(map.acknowledgement_cases?.[0]?.value).toEqual({
    version: PROTOCOL_VERSION,
  });
  expect(map.startup_cases?.[0]?.value.version).toBe(PROTOCOL_VERSION);
  expect(map.reason_cases?.[0]?.value).toEqual({
    code: "version",
    actual: 1,
    expected: 34,
  });
  const host = readFixture<
    Record<string, readonly { value: { version: number } }[]>
  >("protocol/host-api.json");
  const current = PROTOCOL_VERSION;
  expect(host.startup_cases?.map(({ value }) => value.version)).toEqual([
    current,
    30,
    30,
    current,
    current,
    current,
    current,
    current,
    30,
    // The font family cases.
    ...Array.from({ length: 18 }, () => current),
  ]);
  const table = readFixture<{
    steps: { batch: { version: number }; error?: unknown }[];
  }>("protocol/table.json");
  const refused = table.steps.filter(({ batch }) => batch.version === 38);
  expect(refused.map(({ error }) => error)).toEqual([
    {
      level: "batch",
      reason: { code: "version", actual: 38, expected: PROTOCOL_VERSION },
    },
  ]);
});

// The fixture loader adds the version, so no fixture can hold a batch without one.
test("a batch without a version is an invalid version", () => {
  expect(isBatch({ version: PROTOCOL_VERSION, ops: [] })).toBe(true);
  for (const batch of [{ ops: [] }, { version: undefined, ops: [] }]) {
    expect(isBatch(batch)).toBe(false);
    expect(batchSchema.safeParse(batch).error?.issues).toMatchObject([
      { code: "invalid_type", expected: "number", path: ["version"] },
    ]);
  }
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
          version: PROTOCOL_VERSION,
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

describe("change_text event schema", () => {
  const event = {
    node: 65536,
    kind: "change_text",
    priority: "discrete",
    text: "a\u{1F600}é",
    revision: 1,
    selection: { anchor: 0, head: 4 },
    composing: null,
    sync: false,
  };
  const parses = (changes: Record<string, unknown>) =>
    eventSchema.safeParse({ ...event, ...changes }).success;

  test("accepts selection endpoints only on scalar boundaries", () => {
    // "a😀é" is 1 + 2 + 1 UTF-16 units; offset 2 splits the surrogate pair.
    for (const offset of [0, 1, 3, 4]) {
      expect(parses({ selection: { anchor: offset, head: 4 - offset } })).toBe(
        true,
      );
    }
    for (const selection of [
      { anchor: 2, head: 0 },
      { anchor: 0, head: 2 },
      { anchor: 5, head: 0 },
      { anchor: 0, head: 1.5 },
      { anchor: -1, head: 0 },
      [0, 4],
      { start: 0, end: 4 },
      { anchor: 0, head: 4, direction: "forward" },
    ])
      expect(parses({ selection })).toBe(false);
  });

  test("bounds text by UTF-8 bytes and rejects unpaired surrogates", () => {
    const caret = { anchor: 0, head: 0 };
    expect(parses({ text: "a".repeat(MAX_TEXT_BYTES), selection: caret })).toBe(
      true,
    );
    expect(
      parses({ text: "é".repeat(MAX_TEXT_BYTES / 2), selection: caret }),
    ).toBe(true);
    for (const text of [
      "a".repeat(MAX_TEXT_BYTES + 1),
      `${"é".repeat(MAX_TEXT_BYTES / 2)}a`,
      "\ud800",
      "\udc00",
      "a\ude00\ud83d",
      "\ud83d\ud83d\ude00",
    ])
      expect(parses({ text, selection: caret })).toBe(false);
  });

  test("accepts composing only as an ordered scalar range or null", () => {
    for (const [start, end] of [
      [0, 0],
      [1, 3],
      [3, 4],
      [0, 4],
      [4, 4],
    ])
      expect(parses({ composing: { start, end } })).toBe(true);
    for (const composing of [
      { start: 3, end: 1 },
      { start: 0, end: 2 },
      { start: 2, end: 3 },
      { start: 0, end: 5 },
      { start: 0, end: 1.5 },
      { start: -1, end: 1 },
      { start: 0 },
      { start: 0, end: 1, extra: 1 },
      [1, 3],
      false,
      true,
      undefined,
    ])
      expect(parses({ composing })).toBe(false);
    const { composing: _, ...missing } = event;
    expect(eventSchema.safeParse(missing).success).toBe(false);
  });

  test("requires a boolean sync flag", () => {
    expect(parses({ sync: true })).toBe(true);
    for (const sync of [null, undefined, 0, 1, "true"])
      expect(parses({ sync })).toBe(false);
    const { sync: _, ...missing } = event;
    expect(eventSchema.safeParse(missing).success).toBe(false);
  });

  test("bounds revision to a safe integer", () => {
    expect(parses({ revision: Number.MAX_SAFE_INTEGER })).toBe(true);
    for (const revision of [
      Number.MAX_SAFE_INTEGER + 1,
      -1,
      0.5,
      Number.NaN,
      "1",
      null,
      undefined,
    ])
      expect(parses({ revision })).toBe(false);
  });
});

test("shared Image source byte boundaries", () => {
  const fixture: { source_boundaries: { variant: string; limit: number }[] } =
    JSON.parse(readFileSync(new URL("image.json", directory), "utf8"));
  for (const { variant, limit } of fixture.source_boundaries) {
    for (const excess of [0, 1]) {
      const batch = {
        version: PROTOCOL_VERSION,
        ops: [
          {
            op: "create",
            id: 65536,
            kind: {
              image: {
                source: {
                  request: 1,
                  value: { [variant]: "a".repeat(limit + excess) },
                },
              },
            },
          },
        ],
      };
      expect(isBatch(batch)).toBe(excess === 0);
    }
  }
});

describe("set_input_state schema", () => {
  const op = {
    op: "set_input_state",
    id: 65536,
    expected_revision: 3,
    text: "a\u{1F600}",
    selection: { anchor: 3, head: 1 },
  };
  const accepts = (changes: Record<string, unknown>, remove: string[] = []) => {
    const candidate: Record<string, unknown> = { ...op, ...changes };
    for (const key of remove) delete candidate[key];
    return isBatch({ version: PROTOCOL_VERSION, ops: [candidate] });
  };

  test("accepts text, selection or both", () => {
    expect(accepts({})).toBe(true);
    expect(accepts({}, ["selection"])).toBe(true);
    expect(accepts({}, ["text"])).toBe(true);
    expect(accepts({ expected_revision: Number.MAX_SAFE_INTEGER })).toBe(true);
    // Scalar boundaries depend on the resulting text, which may be the native one,
    // so the schema checks only integer shape; Rust applies the boundary rule.
    expect(accepts({ selection: { anchor: 2, head: 2 } })).toBe(true);
  });

  test("rejects a request with neither text nor selection", () =>
    expect(accepts({}, ["text", "selection"])).toBe(false));

  test("rejects null, undefined and wrongly typed fields", () => {
    for (const [field, value] of [
      ["text", null],
      ["text", undefined],
      ["text", 1],
      ["text", "\ud800"],
      ["selection", null],
      ["selection", undefined],
      ["selection", [3, 1]],
      ["selection", { anchor: 3 }],
      ["selection", { anchor: 3, head: 1, direction: "backward" }],
      ["selection", { anchor: 0.5, head: 0 }],
      ["selection", { anchor: -1, head: 0 }],
      ["selection", { anchor: Number.MAX_SAFE_INTEGER + 1, head: 0 }],
      ["expected_revision", null],
      ["expected_revision", "3"],
      ["expected_revision", 1.5],
      ["expected_revision", -1],
      ["expected_revision", Number.MAX_SAFE_INTEGER + 1],
      ["expected_revision", Number.NaN],
      ["id", 1.5],
    ] as const)
      expect(accepts({ [field]: value }), `${field}: ${String(value)}`).toBe(
        false,
      );
  });

  test("rejects missing required fields and extra keys", () => {
    expect(accepts({}, ["expected_revision"])).toBe(false);
    expect(accepts({}, ["id"])).toBe(false);
    expect(accepts({ value: "a" })).toBe(false);
    expect(accepts({ revision: 3 })).toBe(false);
  });

  test("controlled value keeps the string rules of default_value", () => {
    const create = (text_input: Record<string, unknown>) =>
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [{ op: "create", id: 65536, kind: { text_input } }],
      });
    expect(create({ value: "a\u{1F600}" })).toBe(true);
    // Both together decode; Rust rejects the combination with `input_mode`.
    expect(create({ value: "a", default_value: "b" })).toBe(true);
    for (const value of [null, undefined, 1, "\udfff"])
      expect(create({ value })).toBe(false);
  });

  test("input_revision is a stable op-level apply error", () => {
    expect(
      applyErrorSchema.safeParse({
        level: "op",
        op: 1,
        reason: { code: "input_revision", id: 65536 },
      }).success,
    ).toBe(true);
    expect(
      applyErrorSchema.safeParse({
        level: "op",
        op: 1,
        reason: { code: "input_revision" },
      }).success,
    ).toBe(false);
  });
});

test("indicator fixture batches round trip through the TypeScript schema", () => {
  const fixture = readFixture<{
    steps: { batch: unknown; decode_error?: boolean }[];
  }>("protocol/activity-indicator.json");
  for (const step of fixture.steps) {
    if (!step.decode_error)
      expect(batchSchema.parse(step.batch)).toEqual(step.batch);
  }
});

for (const fields of [
  {},
  { item_extent: 40, estimated_item_extent: 40 },
  { estimated_item_extent: null },
  { estimated_item_extent: undefined },
  { estimated_item_extent: 40, item_extent: undefined },
  { estimated_item_extent: 40, extra: 1 },
  ...[0, -1, NaN, Infinity, 16777217].map((estimated_item_extent) => ({
    estimated_item_extent,
  })),
]) {
  test(`estimated list rejects ${JSON.stringify(fields)}`, () => {
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [
          {
            op: "create",
            id: 65536,
            kind: { view: { list: { axis: "vertical", ...fields } } },
          },
        ],
      }),
    ).toBe(false);
  });
}

test("transition wire values reject nonfinite live numbers and round-trip boundaries", () => {
  for (const value of [NaN, Infinity, -Infinity, -1, 1.5, 10001, "100", null]) {
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [
          {
            op: "create",
            id: 65536,
            kind: { view: { style: { transition_duration: value } } },
          },
        ],
      }),
    ).toBe(false);
  }
  for (const duration of [0, 10000]) {
    for (const easing of ["linear", "ease_in", "ease_out", "ease_in_out"]) {
      const batch = {
        version: PROTOCOL_VERSION,
        ops: [
          {
            op: "create",
            id: 65536,
            kind: {
              view: {
                style: {
                  transition_duration: duration,
                  transition_easing: easing,
                },
              },
            },
          },
        ],
      };
      expect(JSON.parse(JSON.stringify(batchSchema.parse(batch)))).toEqual(
        batch,
      );
    }
  }
});

describe("slider numeric boundaries", () => {
  for (const field of ["min", "max", "step", "default_value"]) {
    for (const value of [
      NaN,
      Infinity,
      -Infinity,
      Number.MAX_SAFE_INTEGER + 1,
      undefined,
      null,
    ]) {
      test(`${field} rejects ${String(value)}`, () => {
        expect(
          isBatch({
            version: PROTOCOL_VERSION,
            ops: [
              { op: "create", id: 65536, kind: { slider: { [field]: value } } },
            ],
          }),
        ).toBe(false);
        expect(
          isBatch({
            version: PROTOCOL_VERSION,
            ops: [
              { op: "patch", id: 65536, props: { [field]: { set: value } } },
            ],
          }),
        ).toBe(false);
      });
    }
  }
  test("numeric default_value is slider-specific while string remains legal for inputs", () => {
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [
          {
            op: "create",
            id: 65536,
            kind: { slider: { default_value: "text" } },
          },
        ],
      }),
    ).toBe(false);
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [
          {
            op: "create",
            id: 65536,
            kind: { text_input: { default_value: 0.5 } },
          },
        ],
      }),
    ).toBe(false);
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [
          { op: "patch", id: 65536, props: { default_value: { set: 0.5 } } },
        ],
      }),
    ).toBe(true);
  });
  test("nonfinite event values fail validation", () => {
    for (const value of [NaN, Infinity, -Infinity]) {
      expect(
        eventSchema.safeParse({
          node: 65536,
          kind: "value_change",
          priority: "discrete",
          value,
          revision: 0,
          sync: false,
        }).success,
      ).toBe(false);
    }
  });
});

describe("controlled slider request bounds", () => {
  const request = {
    op: "set_slider_value",
    id: 65536,
    expected_revision: 0,
    value: 0.5,
  };
  test("accepts finite fractions and safe revision endpoints", () => {
    for (const value of [
      -Number.MAX_SAFE_INTEGER,
      0.5,
      Number.MAX_SAFE_INTEGER,
    ]) {
      expect(
        isBatch({
          version: PROTOCOL_VERSION,
          ops: [
            { ...request, value, expected_revision: Number.MAX_SAFE_INTEGER },
          ],
        }),
      ).toBe(true);
    }
  });
  test("rejects nonfinite numbers on requests, declarations and patches", () => {
    for (const value of [NaN, Infinity, -Infinity]) {
      for (const operation of [
        { ...request, value },
        { op: "create", id: 65536, kind: { slider: { value } } },
        { op: "patch", id: 65536, props: { value: { set: value } } },
      ]) {
        expect(isBatch({ version: PROTOCOL_VERSION, ops: [operation] })).toBe(
          false,
        );
      }
    }
  });
});

test("list range accepts the named cap and an independent focus pin", () => {
  const event = {
    node: 65536,
    kind: "list_range",
    priority: "continuous",
    revision: Number.MAX_SAFE_INTEGER,
    start: 100,
    end: 100 + MAX_REQUEST_ROWS,
    focus: MAX_LIST_COUNT - 1,
    drag: null,
  };
  expect(eventSchema.parse(event)).toEqual(event);
  expect(eventSchema.safeParse({ ...event, end: event.end + 1 }).success).toBe(
    false,
  );
});

describe("layer schema", () => {
  const create = (props: unknown) => ({
    version: PROTOCOL_VERSION,
    ops: [{ op: "create", id: 65536, kind: { view: props } }],
  });
  test("accepts every variant field combination and keeps defaults absent", () => {
    for (const value of [
      { modal: {} },
      { modal: { animation: "none" } },
      { modal: { animation: "fade", open: false } },
      { modal: { animation: "slide", open: true } },
      { modal: { open: false } },
    ]) {
      const decoded = layer.safeParse(value);
      expect(decoded.success).toBe(true);
      // Defaults are native's to fill in; the schema keeps the wire unchanged.
      if (decoded.success) expect(decoded.data).toStrictEqual(value);
      expect(isBatch(create({ layer: value }))).toBe(true);
      expect(propsPatch.safeParse({ layer: { set: value } }).success).toBe(
        true,
      );
    }
    for (const value of ["keep", "reset"])
      expect(propsPatch.safeParse({ layer: value }).success).toBe(true);
  });
  test("rejects explicit undefined, which JSON fixtures cannot express", () => {
    for (const value of [
      undefined,
      { modal: undefined },
      { modal: { animation: undefined } },
      { modal: { open: undefined } },
    ]) {
      expect(layer.safeParse(value).success).toBe(false);
      expect(isBatch(create({ layer: value }))).toBe(false);
    }
    expect(propsPatch.safeParse({ layer: undefined }).success).toBe(false);
    expect(propsPatch.safeParse({ layer: { set: undefined } }).success).toBe(
      false,
    );
  });
  test("rejects every malformed shape and every non-View kind", () => {
    for (const value of [
      null,
      {},
      [],
      "modal",
      { popover: {} },
      { modal: {}, popover: {} },
      { modal: null },
      { modal: [] },
      { modal: { animation: "spin" } },
      { modal: { open: 1 } },
      { modal: { extra: true } },
    ])
      expect(layer.safeParse(value).success).toBe(false);
    for (const kind of [
      { text: { layer: { modal: {} } } },
      { text_input: { layer: { modal: {} } } },
      { activity_indicator: { layer: { modal: {} } } },
      { slider: { layer: { modal: {} } } },
    ])
      expect(
        isBatch({
          version: PROTOCOL_VERSION,
          ops: [{ op: "create", id: 65536, kind }],
        }),
      ).toBe(false);
  });
});

test("dialog roles join the closed catalogue", () => {
  for (const role of ["dialog", "alertdialog"])
    expect(accessibilityRole.safeParse(role).success).toBe(true);
  for (const role of ["Dialog", "alert_dialog", "alertDialog", "modal"])
    expect(accessibilityRole.safeParse(role).success).toBe(false);
});

test("layer events are payload-free and discrete", () => {
  for (const kind of ["request_close", "show", "dismiss"]) {
    const event = { node: 65536, kind, priority: "discrete" };
    expect(eventSchema.safeParse(event).success).toBe(true);
    expect(
      eventSchema.safeParse({ ...event, priority: "default" }).success,
    ).toBe(false);
    expect(
      eventSchema.safeParse({ ...event, payload: undefined }).success,
    ).toBe(false);
  }
});

test("popover fields round trip without inserting absent defaults", () => {
  for (const side of ["top", "bottom", "left", "right"]) {
    for (const align of ["start", "center", "end"]) {
      for (const navigation of ["menu", "tab"]) {
        const value = {
          popover: {
            anchor: { point: [-1.5, 2.25] },
            side,
            align,
            offset: 3.5,
            match_width: true,
            navigation,
          },
        };
        expect(layer.parse(value)).toStrictEqual(value);
      }
    }
  }
  const defaults = { popover: { anchor: { node: 0 } } };
  expect(layer.parse(defaults)).toStrictEqual(defaults);
});

test("popover rejects undefined and nonfinite values in every numeric position", () => {
  for (const value of [
    undefined,
    Number.NaN,
    Number.POSITIVE_INFINITY,
    Number.NEGATIVE_INFINITY,
  ]) {
    for (const popover of [
      { anchor: { point: [value, 0] } },
      { anchor: { point: [0, value] } },
      { anchor: { node: value } },
      { anchor: { node: 0 }, offset: value },
    ])
      expect(layer.safeParse({ popover }).success).toBe(false);
  }
  for (const field of [
    "anchor",
    "side",
    "align",
    "offset",
    "match_width",
    "navigation",
  ]) {
    expect(
      layer.safeParse({ popover: { anchor: { node: 0 }, [field]: undefined } })
        .success,
    ).toBe(false);
  }
});

describe("context menus", () => {
  const MAX = 2 ** 24;
  const create = (kind: unknown) =>
    isBatch({
      version: PROTOCOL_VERSION,
      ops: [{ op: "create", id: 65536, kind }],
    });
  const patched = (value: unknown) =>
    isBatch({
      version: PROTOCOL_VERSION,
      ops: [{ op: "patch", id: 65536, props: { context_menu: value } }],
    });

  test("the prop decodes on View and Text only", () => {
    for (const shape of ["view", "text"]) {
      for (const value of [true, false])
        expect(create({ [shape]: { context_menu: value } })).toBe(true);
      for (const value of [undefined, null, 1, "true", {}, []])
        expect(create({ [shape]: { context_menu: value } })).toBe(false);
    }
    const source = { request: 1, value: { bundle: "a.png" } };
    for (const kind of [
      { text_input: { context_menu: false } },
      { image: { source, context_menu: true } },
      { activity_indicator: { context_menu: true } },
      { slider: { context_menu: true } },
    ])
      expect(create(kind)).toBe(false);
  });

  test("patches keep, reset or set a boolean", () => {
    for (const value of ["keep", "reset", { set: true }, { set: false }])
      expect(patched(value)).toBe(true);
    for (const value of [
      undefined,
      null,
      true,
      "Keep",
      "set",
      {},
      { set: null },
      { set: 1 },
      { set: true, extra: 1 },
    ])
      expect(patched(value)).toBe(false);
    expect(propsPatch.parse({ context_menu: { set: true } })).toStrictEqual({
      context_menu: { set: true },
    });
  });

  const event = (fields: Record<string, unknown>) =>
    eventSchema.safeParse({
      node: 65536,
      kind: "context_menu",
      priority: "discrete",
      ...fields,
    }).success;

  test("the event carries bounded finite coordinates", () => {
    for (const [x, y] of [
      [120.5, 44],
      [-MAX, MAX],
      [0, -0],
    ])
      expect(event({ x, y })).toBe(true);
    const value = {
      node: 65536,
      kind: "context_menu",
      x: 1.5,
      y: 2,
      priority: "discrete",
    };
    expect(eventSchema.parse(value)).toStrictEqual(value);
    for (const bad of [
      undefined,
      null,
      Number.NaN,
      Number.POSITIVE_INFINITY,
      Number.NEGATIVE_INFINITY,
      MAX + 1,
      -(MAX + 1),
      "1",
      true,
      [1],
    ]) {
      expect(event({ x: bad, y: 1 })).toBe(false);
      expect(event({ x: 1, y: bad })).toBe(false);
    }
  });

  test("the event rejects missing, extra and contradictory fields", () => {
    expect(event({ y: 1 })).toBe(false);
    expect(event({ x: 1 })).toBe(false);
    expect(event({})).toBe(false);
    expect(event({ x: 1, y: 1, z: 0 })).toBe(false);
    expect(event({ x: 1, y: 1, button: "secondary" })).toBe(false);
    for (const priority of ["default", "continuous", null, undefined])
      expect(event({ x: 1, y: 1, priority })).toBe(false);
    for (const kind of ["contextMenu", "context-menu", "contextmenu"])
      expect(event({ x: 1, y: 1, kind })).toBe(false);
  });

  test("menu item roles join the closed catalogue", () => {
    for (const role of ["menuitemcheckbox", "menuitemradio"]) {
      expect(accessibilityRole.safeParse(role).success).toBe(true);
      expect(
        create({
          view: { accessibility: { role, state: { checked: "mixed" } } },
        }),
      ).toBe(true);
    }
    for (const role of [
      "menuItemCheckbox",
      "MenuItemRadio",
      "menuitem_radio",
      "menuitem-checkbox",
      "menuitemcheck",
    ])
      expect(accessibilityRole.safeParse(role).success).toBe(false);
  });
});

describe("scroll_list live numeric bounds", () => {
  const accepts = (target: object) =>
    batchSchema.safeParse({
      version: PROTOCOL_VERSION,
      ops: [{ op: "scroll_list", id: 65536, ...target }],
    }).success;

  test("accepts negative zero and exact bounds", () => {
    for (const target of [
      { index: -0, view_position: -0, view_offset: -0 },
      { index: MAX_LIST_COUNT - 1, view_position: 1, view_offset: 2 ** 24 },
      { index: 0, view_offset: -(2 ** 24) },
      { offset: -0 },
      { offset: 2 ** 50 },
      { end: true },
    ])
      expect(accepts(target)).toBe(true);
  });

  test("rejects nonfinite values and explicit undefined in every numeric slot", () => {
    for (const value of [NaN, Infinity, -Infinity, undefined, null]) {
      for (const target of [
        { index: value },
        { index: 0, view_position: value },
        { index: 0, view_offset: value },
        { offset: value },
      ])
        expect(accepts(target)).toBe(false);
    }
  });
});

// Whole messages given as arrays (positional or led by their tag) must fail decode.
describe("message roots decode from objects only", () => {
  const fixture = readFixture<
    Record<string, { value: unknown; valid: boolean }[]>
  >("protocol/root-map-only.json");
  for (const [name, accepts] of [
    [
      "acknowledgement_cases",
      (value: unknown) => acknowledgementSchema.safeParse(value).success,
    ],
    ["startup_cases", (value: unknown) => isStartup(value)],
    ["environment_cases", (value: unknown) => isEnvironmentSnapshot(value, 0)],
    ["clipboard_cases", (value: unknown) => isClipboardRequest(value, 0)],
    ["linking_cases", (value: unknown) => isLinkRequest(value, 0)],
    ["reason_cases", (value: unknown) => reasonSchema.safeParse(value).success],
    [
      "apply_error_cases",
      (value: unknown) => applyErrorSchema.safeParse(value).success,
    ],
  ] as const) {
    test(`shared ${name}`, () => {
      const entries = fixture[name];
      expect(entries?.length).toBeGreaterThan(0);
      for (const entry of entries ?? [])
        expect(accepts(entry.value), JSON.stringify(entry.value)).toBe(
          entry.valid,
        );
    });
  }
});

// Service fixtures are separate from Batch/Event: these calls never increment tree revision.
describe("host interface 3", () => {
  const fixture = readFixture<
    Record<string, { value: unknown; valid: boolean }[]>
  >("protocol/host-api.json");
  const environment = {
    root: 0,
    revision: 0,
    color_scheme: null,
    titlebar: { style: "standard" as const, height: 0, leading: 0 },
    locale: enUSLocale,
    window: { width: 0, height: 2 ** 24, scale: 16, font_scale: 1 },
  };
  for (const [name, validator] of [
    ["environment_cases", isEnvironmentSnapshot],
    ["clipboard_cases", isClipboardRequest],
    ["linking_cases", isLinkRequest],
  ] as const) {
    test(`shared ${name}`, () => {
      for (const entry of fixture[name] ?? []) {
        expect(validator(entry.value, 0), JSON.stringify(entry.value)).toBe(
          entry.valid,
        );
      }
    });
  }
  test("shared startup fixtures", () => {
    for (const entry of fixture.startup_cases ?? [])
      expect(isStartup(entry.value)).toBe(entry.valid);
  });
  test("exact startup and version", () => {
    const startup = {
      version: PROTOCOL_VERSION,
      roots: [0],
      environment,
      fonts: [],
    };
    expect(isStartup(startup)).toBe(true);
    expect(isStartup({ ...startup, fonts: ["Inter", "Lora"] })).toBe(true);
    for (const invalid of [
      { ...startup, version: 30 },
      { version: PROTOCOL_VERSION, roots: [0], environment },
      { ...startup, fonts: ["Lora", "Inter"] },
      { ...startup, fonts: ["Monospace"] },
      { ...startup, roots: [1] },
      { ...startup, roots: [] },
      { ...startup, extra: 0 },
      { ...startup, environment: null },
    ])
      expect(startupSchema.safeParse(invalid).success).toBe(false);
  });
  test("rejects symbol and nonenumerable unknown own keys", () => {
    for (const [sample, validator] of [
      [environment, isEnvironmentSnapshot],
      [{ root: 0, op: "get_string" }, isClipboardRequest],
      [{ root: 0, op: "open_url", url: "https://host" }, isLinkRequest],
    ] as const) {
      for (const extra of ["hidden", Symbol("unknown")]) {
        const value = { ...sample };
        Object.defineProperty(value, extra, { value: 1, enumerable: false });
        expect(validator(value, 0)).toBe(false);
      }
    }
  });
  test("numeric bounds and nonfinite values", () => {
    for (const field of ["width", "height"] as const) {
      for (const value of [NaN, Infinity, -Infinity, -1, 2 ** 24 + 1, null])
        expect(
          environmentSchema.safeParse({
            ...environment,
            window: { ...environment.window, [field]: value },
          }).success,
        ).toBe(false);
    }
    for (const scale of [NaN, Infinity, -1, 0, 16.001, null])
      expect(
        environmentSchema.safeParse({
          ...environment,
          window: { ...environment.window, scale },
        }).success,
      ).toBe(false);
    for (const font_scale of [NaN, Infinity, 0, 2, null])
      expect(
        environmentSchema.safeParse({
          ...environment,
          window: { ...environment.window, font_scale },
        }).success,
      ).toBe(false);
    for (const revision of [NaN, Infinity, -1, 0.5, 2 ** 53, null])
      expect(
        environmentSchema.safeParse({ ...environment, revision }).success,
      ).toBe(false);
    expect(
      environmentSchema.safeParse({
        ...environment,
        revision: Number.MAX_SAFE_INTEGER,
      }).success,
    ).toBe(true);
  });
  test("UTF-8 limits, exact text and lone surrogates", () => {
    const text = "😀".repeat(1_048_576 / 4);
    const set = { root: 0, op: "set_string", text };
    expect(clipboardRequestSchema.safeParse(set).success).toBe(true);
    for (const invalid of [`${text}a`, "\ud800", "\udfff"])
      expect(
        clipboardRequestSchema.safeParse({ ...set, text: invalid }).success,
      ).toBe(false);
    const prefix = "https://host/";
    const url = prefix + "a".repeat(8192 - prefix.length);
    expect(urlSchema.safeParse(url).success).toBe(true);
    for (const invalid of [
      `${url}a`,
      "https://host/\ud800",
      "https://host/\u0080",
    ])
      expect(urlSchema.safeParse(invalid).success).toBe(false);
  });
});

test("file-drop event bounds include the combined byte cap", () => {
  const entry = { name: "a", handle: 0xffff_ffff, path: null };
  const event = (
    files: { name: string; handle: number; path: string | null }[],
  ) => ({
    node: 65536,
    kind: "drop_files",
    x: 0,
    y: 0,
    files,
    total: files.length,
    priority: "discrete",
  });
  expect(
    eventSchema.safeParse(event(Array.from({ length: 256 }, () => entry)))
      .success,
  ).toBe(true);
  expect(
    eventSchema.safeParse(event(Array.from({ length: 257 }, () => entry)))
      .success,
  ).toBe(false);
  for (const [field, cap] of [
    ["name", 1024],
    ["path", 4096],
  ] as const) {
    for (const extra of [0, 1]) {
      const value =
        field === "path"
          ? `/${"a".repeat(cap - 1 + extra)}`
          : "a".repeat(cap + extra);
      expect(
        eventSchema.safeParse(event([{ ...entry, [field]: value }])).success,
      ).toBe(extra === 0);
    }
  }
  const entries = Array.from({ length: 64 }, () => ({
    ...entry,
    path: `/${"a".repeat(4094)}`,
  }));
  expect(eventSchema.safeParse(event(entries)).success).toBe(true);
  const first = entries[0];
  if (!first) throw new Error("missing test entry");
  first.name = "aa";
  expect(eventSchema.safeParse(event(entries)).success).toBe(false);
});

test("searchbox patches reject known non-input kinds; unknown targets defer to Rust", () => {
  const patch = {
    op: "patch",
    id: 65536,
    props: { accessibility: { set: { role: "searchbox" } } },
  };
  for (const kind of [{ view: {} }, { text_input: {} }]) {
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [{ op: "create", id: 65536, kind }, patch],
      }),
    ).toBe("text_input" in kind);
  }
  expect(isBatch({ version: PROTOCOL_VERSION, ops: [patch] })).toBe(true);
});

test("outline declarations reject explicit undefined", () => {
  for (const props of [
    { outline_row: undefined },
    { outline_row: { level: undefined, expandable: true, expanded: false } },
    { outline_row: { level: 1, expandable: undefined, expanded: false } },
    { outline_row: { level: 1, expandable: true, expanded: undefined } },
    { list: { axis: "vertical", item_extent: 20, outline: undefined } },
  ]) {
    expect(
      batchSchema.safeParse({
        version: PROTOCOL_VERSION,
        ops: [{ op: "create", id: 65536, kind: { view: props } }],
      }).success,
    ).toBe(false);
  }
});

test("sheet open rejects explicit undefined", () => {
  expect(layer.safeParse({ sheet: { open: undefined } }).success).toBe(false);
});

describe("stepper wire v38", () => {
  test("rejects nonfinite numbers and explicit undefined optional fields", () => {
    for (const field of ["min", "max", "step", "value", "default_value"]) {
      for (const value of [NaN, Infinity, -Infinity, undefined]) {
        expect(
          isBatch({
            version: PROTOCOL_VERSION,
            ops: [
              {
                op: "create",
                id: 65536,
                kind: { stepper: { [field]: value } },
              },
            ],
          }),
        ).toBe(false);
      }
    }
    for (const field of [
      "wraps",
      "autorepeat",
      "disabled",
      "value_change",
      "hidden",
      "focusable",
    ]) {
      expect(
        isBatch({
          version: PROTOCOL_VERSION,
          ops: [
            {
              op: "create",
              id: 65536,
              kind: { stepper: { [field]: undefined } },
            },
          ],
        }),
      ).toBe(false);
    }
  });
  test("startup refuses another version; a batch decodes at any version", () => {
    const fixture = readFixture<{ startup: Record<string, unknown> }>(
      "protocol/startup.json",
    );
    expect(startupSchema.safeParse(fixture.startup).success).toBe(true);
    expect(
      startupSchema.safeParse({
        ...fixture.startup,
        version: PROTOCOL_VERSION - 1,
      }).success,
    ).toBe(false);
    // Batch version disagreement is checked during application, preserving the shared envelope.
    expect(isBatch({ version: PROTOCOL_VERSION, ops: [] })).toBe(true);
    expect(isBatch({ version: 45, ops: [] })).toBe(true);
  });
});

test("stepper reasons require exactly code and id", () => {
  for (const code of ["stepper_range", "stepper_mode", "stepper_revision"]) {
    expect(reasonSchema.safeParse({ code, id: 65536 }).success).toBe(true);
    expect(reasonSchema.safeParse({ code }).success).toBe(false);
    expect(reasonSchema.safeParse({ code, id: null }).success).toBe(false);
    expect(
      reasonSchema.safeParse({ code, id: 65536, extra: true }).success,
    ).toBe(false);
  }
});

test("stepper requests reject nonfinite values", () => {
  for (const value of [NaN, Infinity, -Infinity, undefined]) {
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [
          { op: "set_stepper_value", id: 65536, expected_revision: 0, value },
        ],
      }),
    ).toBe(false);
  }
});

describe("table wire v39", () => {
  test("declarations are exact objects; column is 0..=255", () => {
    expect(MAX_TABLE_COLUMN).toBe(MAX_SPLIT_PANES - 1);
    for (const value of [{}, { alternating: true }, { alternating: false }])
      expect(tableSchema.safeParse(value).success).toBe(true);
    for (const value of [
      null,
      undefined,
      [],
      { alternating: undefined },
      { alternating: 1 },
      { striped: true },
    ])
      expect(tableSchema.safeParse(value).success).toBe(false);
    for (const column of [0, 1, MAX_TABLE_COLUMN])
      expect(tableCellSchema.safeParse({ column }).success).toBe(true);
    for (const value of [
      null,
      undefined,
      [],
      {},
      { column: undefined },
      { column: MAX_TABLE_COLUMN + 1 },
      { column: -1 },
      { column: 0.5 },
      { column: Number.NaN },
      { column: "0" },
      { column: 0, row: 0 },
    ])
      expect(tableCellSchema.safeParse(value).success).toBe(false);
    for (const props of [{ table: undefined }, { table_cell: undefined }])
      expect(propsSchema.safeParse(props).success).toBe(false);
    for (const patch of [
      { table: undefined },
      { table: { set: undefined } },
      { table_cell: { set: { column: undefined } } },
    ])
      expect(propsPatch.safeParse(patch).success).toBe(false);
  });

  test("table is a batch-level reason with exactly code and id", () => {
    const reason = { code: "table", id: 65536 };
    expect(reasonSchema.safeParse(reason).success).toBe(true);
    expect(applyErrorSchema.safeParse({ level: "batch", reason }).success).toBe(
      true,
    );
    for (const value of [
      { code: "table" },
      { code: "table", id: null },
      { code: "table", id: 65536, parent: 0 },
    ])
      expect(reasonSchema.safeParse(value).success).toBe(false);
  });
});

// The real reconciler and emitter in a bare realm, rendering host Views directly.
const emitterSource = `import React from 'react';
import {createRoot} from './src/index.ts';
const root = createRoot(0);
globalThis.api = {render(type, props) { root.render(React.createElement(type, props)); }};`;
const emitterScript = await (async () => {
  const compiled = await build({
    stdin: {
      contents: emitterSource,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    define: hostDefines(true),
    plugins: hostPlugins(),
  });
  const code = compiled.outputFiles[0]?.text;
  if (!code) throw new Error("Missing emitter test bundle");
  return code;
})();

function emitter() {
  const batches: Batch[] = [];
  const caught: unknown[] = [];
  const tasks: (() => void)[] = [];
  const host: Host = {
    startup: {
      environment: startupEnvironment(),
      version: PROTOCOL_VERSION,
      roots: [0],
      fonts: [],
    },
    acknowledge() {},
    caught(error) {
      caught.push(error);
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen() {},
  };
  const schedule = (callback: () => void) => tasks.push(callback);
  const globals: Record<string, unknown> = {
    ...runInNewContext(
      "Object.fromEntries(Object.getOwnPropertyNames(globalThis).map(key => [key, globalThis[key]]))",
    ),
    __dekto: host,
    console: { log() {}, info() {}, warn() {}, debug() {}, error() {} },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout() {},
    setInterval: schedule,
    clearInterval() {},
    setImmediate: schedule,
    clearImmediate() {},
    queueMicrotask: schedule,
  };
  globals.globalThis = globals;
  runInContext(emitterScript, createContext(globals));
  const api = globals.api as {
    render(type: string, props: Record<string, unknown>): void;
  };
  return {
    batches,
    caught,
    render(type: string, props: Record<string, unknown>) {
      api.render(type, props);
      for (let count = 0; tasks.length; count++) {
        if (count > 1000) throw new Error("Task queue failed to settle");
        try {
          tasks.shift()?.();
        } catch (error) {
          // The bundle throws an uncaught React error again after `caught`; native
          // reports it and goes on.
          if (!caught.includes(error)) throw error;
        }
      }
    },
  };
}

describe("table declarations from host props", () => {
  const NODE = 65536;
  test("table is emitted at create, patched on change and reset on removal", () => {
    const runtime = emitter();
    runtime.render("View", { table: {} });
    expect(runtime.batches[0]?.ops[0]).toEqual({
      op: "create",
      id: NODE,
      kind: { view: { table: {} } },
    });
    // The full default form is the same declaration: no batch.
    runtime.render("View", { table: { alternating: false } });
    expect(runtime.batches).toHaveLength(1);
    runtime.render("View", { table: { alternating: true } });
    expect(runtime.batches[1]?.ops).toEqual([
      {
        op: "patch",
        id: NODE,
        props: { table: { set: { alternating: true } } },
      },
    ]);
    runtime.render("View", {});
    expect(runtime.batches[2]?.ops).toEqual([
      { op: "patch", id: NODE, props: { table: "reset" } },
    ]);
    expect(runtime.caught).toEqual([]);
  });

  test("table_cell is emitted at create, patched on change and reset on removal", () => {
    const runtime = emitter();
    runtime.render("View", { tableCell: { column: 2 } });
    expect(runtime.batches[0]?.ops[0]).toEqual({
      op: "create",
      id: NODE,
      kind: { view: { table_cell: { column: 2 } } },
    });
    runtime.render("View", { tableCell: { column: 2 } });
    expect(runtime.batches).toHaveLength(1);
    runtime.render("View", { tableCell: { column: 0 } });
    expect(runtime.batches[1]?.ops).toEqual([
      { op: "patch", id: NODE, props: { table_cell: { set: { column: 0 } } } },
    ]);
    runtime.render("View", {});
    expect(runtime.batches[2]?.ops).toEqual([
      { op: "patch", id: NODE, props: { table_cell: "reset" } },
    ]);
    expect(runtime.caught).toEqual([]);
  });

  test("only a View declares a table or a cell", () => {
    for (const props of [{ table: {} }, { tableCell: { column: 0 } }]) {
      const runtime = emitter();
      runtime.render("Text", props);
      expect(String(runtime.caught[0])).toMatch(
        /Text cannot be a table or a table cell/,
      );
      // No create carrying either declaration reaches native.
      expect(JSON.stringify(runtime.batches)).not.toMatch(/table/);
    }
  });
});

describe("chevron declaration v50", () => {
  const NODE = 65536;
  test("chevron is emitted at create, compared by value, patched on change and reset on removal", () => {
    const runtime = emitter();
    runtime.render("View", { chevron: { color: [34, 34, 34, 255] } });
    expect(runtime.batches[0]?.ops[0]).toEqual({
      op: "create",
      id: NODE,
      kind: { view: { chevron: { color: [34, 34, 34, 255] } } },
    });
    // Components rebuild the declaration each render; an equal one, and the explicit
    // default direction, send nothing.
    runtime.render("View", { chevron: { color: [34, 34, 34, 255] } });
    runtime.render("View", {
      chevron: { direction: "down", color: [34, 34, 34, 255] },
    });
    expect(runtime.batches).toHaveLength(1);
    runtime.render("View", {
      chevron: { direction: "down", color: [230, 230, 230, 255] },
    });
    expect(runtime.batches[1]?.ops).toEqual([
      {
        op: "patch",
        id: NODE,
        props: {
          chevron: { set: { direction: "down", color: [230, 230, 230, 255] } },
        },
      },
    ]);
    runtime.render("View", {
      chevron: { direction: "up_down", color: [230, 230, 230, 255] },
    });
    expect(runtime.batches[2]?.ops).toEqual([
      {
        op: "patch",
        id: NODE,
        props: {
          chevron: {
            set: { direction: "up_down", color: [230, 230, 230, 255] },
          },
        },
      },
    ]);
    runtime.render("View", {});
    expect(runtime.batches[3]?.ops).toEqual([
      { op: "patch", id: NODE, props: { chevron: "reset" } },
    ]);
    expect(runtime.caught).toEqual([]);
  });

  test("only a View draws a chevron", () => {
    const runtime = emitter();
    runtime.render("Text", { chevron: { color: [0, 0, 0, 255] } });
    expect(String(runtime.caught[0])).toMatch(/Text cannot draw a chevron/);
    expect(JSON.stringify(runtime.batches)).not.toMatch(/chevron/);
  });

  test("the schema takes an optional direction and a required colour", () => {
    expect(chevronSchema.safeParse({ color: [0, 0, 0, 255] }).success).toBe(
      true,
    );
    for (const direction of ["down", "up_down"])
      expect(
        chevronSchema.safeParse({ direction, color: [0, 0, 0, 255] }).success,
      ).toBe(true);
    for (const value of [
      {},
      { direction: "down" },
      { direction: "Down", color: [0, 0, 0, 255] },
      { direction: "upDown", color: [0, 0, 0, 255] },
      { color: [0, 0, 0] },
      { color: [0, 0, 256, 255] },
      { color: [0, 0, 0, 255], extra: true },
    ])
      expect(chevronSchema.safeParse(value).success).toBe(false);
  });

  test("inactive_color (v59) is optional, a colour when present, and patched on its own change", () => {
    const black = [0, 0, 0, 255] as const;
    const grey = [181, 181, 181, 255] as const;
    expect(
      chevronSchema.safeParse({ color: black, inactive_color: grey }).success,
    ).toBe(true);
    for (const inactive_color of [null, [0, 0, 0], [0, 0, 256, 255], "#b5b5b5"])
      expect(
        chevronSchema.safeParse({ color: black, inactive_color }).success,
      ).toBe(false);
    expect(
      chevronSchema.safeParse({ color: black, inactiveColor: grey }).success,
    ).toBe(false);
    const runtime = emitter();
    runtime.render("View", { chevron: { color: [...black] } });
    runtime.render("View", {
      chevron: { color: [...black], inactive_color: [...grey] },
    });
    // An equal declaration, rebuilt, sends nothing.
    runtime.render("View", {
      chevron: { color: [...black], inactive_color: [...grey] },
    });
    // Only the inactive channels change.
    runtime.render("View", {
      chevron: { color: [...black], inactive_color: [98, 98, 98, 255] },
    });
    runtime.render("View", { chevron: { color: [...black] } });
    expect(runtime.batches.slice(1).map((batch) => batch.ops)).toEqual([
      [
        {
          op: "patch",
          id: NODE,
          props: {
            chevron: { set: { color: black, inactive_color: grey } },
          },
        },
      ],
      [
        {
          op: "patch",
          id: NODE,
          props: {
            chevron: {
              set: { color: black, inactive_color: [98, 98, 98, 255] },
            },
          },
        },
      ],
      [
        {
          op: "patch",
          id: NODE,
          props: { chevron: { set: { color: black } } },
        },
      ],
    ]);
    expect(runtime.caught).toEqual([]);
  });
});

describe("props only some host kinds carry", () => {
  const press = () => {};
  const chevron = { color: [0, 0, 0, 255] };
  const outlineRow = { level: 0 };
  // Most cases fail two or more checks, and the expected error is the one that wins.
  // Window, drop and context-menu kinds are checked at render before the styles,
  // split, outline, table and chevron kinds at render after them, and Text line
  // limits where each path checks them.
  test("on create, the first failing check wins", () => {
    const cases: [string, Record<string, unknown>, string | null][] = [
      [
        "Text",
        { focusEntry: 0, windowDrag: true },
        "Invalid focusEntry on Text",
      ],
      [
        "Text",
        { windowDrag: true, onFileDrop: press },
        "windowDrag requires true on View",
      ],
      [
        "View",
        { windowDrag: false, onFileDrop: 5 },
        "windowDrag requires true on View",
      ],
      ["TextInput", { onFileDrop: 5 }, "TextInput does not support file drops"],
      [
        "TextInput",
        { dropStyle: {}, onContextMenu: press },
        "TextInput does not support file drops",
      ],
      [
        "View",
        { onFileDrop: 5, numberOfLines: 1 },
        "onFileDrop must be a function",
      ],
      [
        "TextInput",
        { onContextMenu: press, numberOfLines: 1 },
        "TextInput does not support onContextMenu",
      ],
      [
        "View",
        { numberOfLines: 1, focusGroup: { orientation: "diagonal" } },
        "View does not support Text line limits",
      ],
      [
        "Text",
        { scroll: "vertical", windowDrag: true },
        "windowDrag requires true on View",
      ],
      [
        "Text",
        { split: {}, focusGroup: {} },
        "Text does not support focusGroup",
      ],
      [
        "Text",
        { numberOfLines: 0, table: {} },
        "Text numberOfLines must be an integer from 1 through 65535",
      ],
      [
        "ActivityIndicator",
        { animating: 1, split: {} },
        "ActivityIndicator animating must be boolean",
      ],
      [
        "Text",
        { split: {}, outlineRow, table: {}, chevron },
        "Text cannot be a split view or pane",
      ],
      [
        "Text",
        { splitPaneHandle: {}, outlineRow },
        "Text cannot be a split view or pane",
      ],
      ["Text", { outlineRow, table: {} }, "Text cannot be an outline row"],
      [
        "Text",
        { tableCell: { column: 0 }, chevron },
        "Text cannot be a table or a table cell",
      ],
      ["Text", { table: null }, "Text cannot be a table or a table cell"],
      // onContextMenu and chevron ignore falsy values; the other props reject any defined one.
      ["Text", { chevron: null, onContextMenu: press }, null],
      ["TextInput", { onContextMenu: false }, null],
    ];
    for (const [type, props, error] of cases) {
      const runtime = emitter();
      runtime.render(type, props);
      expect(
        runtime.caught.map(String)[0],
        `${type} ${Object.keys(props)}`,
      ).toBe(error === null ? undefined : `TypeError: ${error}`);
    }
  });

  test("on update, the first failing check wins", () => {
    const cases: [string, Record<string, unknown>, string][] = [
      [
        "Text",
        { focusEntry: 0, windowDrag: true },
        "Invalid focusEntry on Text",
      ],
      [
        "Text",
        { scroll: "vertical", windowDrag: true },
        "Text cannot scroll; wrap it in a ScrollView",
      ],
      [
        "Text",
        { windowDrag: true, onFileDrop: press },
        "windowDrag requires true on View",
      ],
      [
        "View",
        { windowDrag: false, onFileDrop: 5 },
        "windowDrag requires true on View",
      ],
      ["TextInput", { onFileDrop: 5 }, "TextInput does not support file drops"],
      [
        "TextInput",
        { onContextMenu: press, split: {} },
        "TextInput does not support onContextMenu",
      ],
      [
        "View",
        { onFileDrop: 5, numberOfLines: 1 },
        "onFileDrop must be a function",
      ],
      [
        "Text",
        { split: {}, outlineRow },
        "Text cannot be a split view or pane",
      ],
      ["Text", { outlineRow, table: {} }, "Text cannot be an outline row"],
      [
        "Text",
        { table: {}, chevron },
        "Text cannot be a table or a table cell",
      ],
      ["Text", { chevron, numberOfLines: 0 }, "Text cannot draw a chevron"],
      [
        "View",
        { numberOfLines: 1, focusGroup: { orientation: "diagonal" } },
        "Invalid focusGroup declaration",
      ],
    ];
    for (const [type, props, error] of cases) {
      const runtime = emitter();
      runtime.render(type, {});
      expect(runtime.caught).toEqual([]);
      runtime.render(type, props);
      expect(
        runtime.caught.map(String)[0],
        `${type} ${Object.keys(props)}`,
      ).toBe(`TypeError: ${error}`);
    }
  });
});

test("flex wraps and align selves are exactly their wire names", () => {
  for (const wrap of ["no_wrap", "wrap"])
    expect(flexWrap.parse(JSON.parse(JSON.stringify(wrap)))).toBe(wrap);
  for (const wrap of [
    "nowrap",
    "wrap_reverse",
    "wrap-reverse",
    "Wrap",
    null,
    0,
  ])
    expect(flexWrap.safeParse(wrap).success).toBe(false);
  for (const align of ["auto", "start", "center", "end", "stretch"])
    expect(alignSelf.parse(JSON.parse(JSON.stringify(align)))).toBe(align);
  for (const align of [
    "baseline",
    "flex-start",
    "flex_start",
    "Center",
    null,
    1,
  ])
    expect(alignSelf.safeParse(align).success).toBe(false);
});

test("an aspect ratio is a number in MIN_ASPECT_RATIO..=MAX_ASPECT_RATIO", () => {
  for (const ratio of [MIN_ASPECT_RATIO, 16 / 9, 1, MAX_ASPECT_RATIO])
    expect(styleSchema.parse({ aspect_ratio: ratio })).toEqual({
      aspect_ratio: ratio,
    });
  for (const ratio of [
    0,
    -1,
    MIN_ASPECT_RATIO / 2,
    MAX_ASPECT_RATIO + 2,
    Number.NaN,
    Number.POSITIVE_INFINITY,
    null,
    "16 / 9",
  ])
    expect(styleSchema.safeParse({ aspect_ratio: ratio }).success).toBe(false);
});

test("font families are exactly the two generic names", () => {
  for (const family of ["system", "monospace"]) {
    const decoded = fontFamily.parse(JSON.parse(JSON.stringify(family)));
    expect(JSON.stringify(decoded)).toBe(JSON.stringify(family));
  }
  for (const family of ["Monospace", "Menlo", "", null, 0]) {
    expect(fontFamily.safeParse(family).success).toBe(false);
  }
});

test("font weights preserve exact spellings through decode and encode", () => {
  for (const weight of ["normal", "medium", "semibold", "bold"]) {
    const decoded = fontWeight.parse(JSON.parse(JSON.stringify(weight)));
    expect(JSON.stringify(decoded)).toBe(JSON.stringify(weight));
  }
  for (const weight of ["SemiBold", 600]) {
    expect(fontWeight.safeParse(weight).success).toBe(false);
  }
});

test("titlebar metrics reject nonfinite logical points", () => {
  const sample = {
    root: 0,
    revision: 0,
    color_scheme: null,
    window: { width: 800, height: 600, scale: 1, font_scale: 1 },
    titlebar: { style: "standard", height: 0, leading: 0 },
    locale: enUSLocale,
  };
  for (const value of [NaN, Infinity, -Infinity, -1, 2 ** 24 + 1]) {
    for (const field of ["height", "leading"]) {
      expect(
        isEnvironmentSnapshot(
          { ...sample, titlebar: { ...sample.titlebar, [field]: value } },
          0,
        ),
      ).toBe(false);
    }
  }
});

describe("environment locale v45", () => {
  interface FieldCase {
    field: string;
    index?: number;
    value: unknown;
    valid: boolean;
  }
  interface FillCase {
    fields: string[];
    value: string;
    valid: boolean;
  }
  interface PatternCase {
    pattern: string;
    kind: LocalePatternKind;
    valid: boolean;
    error?: string;
  }
  const fixture = JSON.parse(
    readFileSync(new URL("locale.json", directory), "utf8"),
  ) as {
    locale: Record<string, unknown>;
    field_cases: FieldCase[];
    fill_cases: FillCase[];
    pattern_cases: PatternCase[];
  };
  const environment = (locale: unknown) => ({
    root: 0,
    revision: 0,
    color_scheme: null,
    titlebar: { style: "standard", height: 0, leading: 0 },
    locale,
    window: { width: 800, height: 600, scale: 1, font_scale: 1 },
  });
  const copy = (): Record<string, unknown> => structuredClone(fixture.locale);
  test("the shared base and the test helper are the same valid en-US locale", () => {
    expect(fixture.locale).toEqual(enUSLocale);
    expect(isEnvironmentSnapshot(environment(enUSLocale), 0)).toBe(true);
  });
  test("per-field accept and reject cases match Rust", () => {
    expect(fixture.field_cases.length).toBe(87);
    for (const entry of fixture.field_cases) {
      const locale = copy();
      if (entry.index === undefined) locale[entry.field] = entry.value;
      else {
        const list = locale[entry.field];
        if (!Array.isArray(list))
          throw new Error(`${entry.field} is not a list`);
        list[entry.index] = entry.value;
      }
      expect(
        isEnvironmentSnapshot(environment(locale), 0),
        JSON.stringify(entry),
      ).toBe(entry.valid);
    }
  });
  test("the 8 KiB rule counts compact JSON bytes", () => {
    for (const entry of fixture.fill_cases) {
      const locale = copy();
      for (const field of entry.fields)
        locale[field] = (locale[field] as unknown[]).map(() => entry.value);
      expect(
        isEnvironmentSnapshot(environment(locale), 0),
        `${entry.fields.join()} ${entry.value.length}`,
      ).toBe(entry.valid);
    }
    expect(localeWireBytes(enUSLocale)).toBe(
      new TextEncoder().encode(JSON.stringify(fixture.locale)).length,
    );
  });
  test("pattern grammar cases match Rust's codes", () => {
    for (const entry of fixture.pattern_cases)
      expect(
        localePatternError(entry.pattern, entry.kind),
        JSON.stringify(entry),
      ).toBe(entry.error);
  });
  test("lone surrogates and missing, null, unknown or array locales fail", () => {
    const locale = copy();
    (locale.months as unknown[])[0] = "\ud800";
    expect(isEnvironmentSnapshot(environment(locale), 0)).toBe(false);
    const { tag: _tag, ...missing } = copy();
    for (const value of [missing, null, [], { ...copy(), extra: 1 }, "en-US"])
      expect(isEnvironmentSnapshot(environment(value), 0)).toBe(false);
    const withoutLocale: Record<string, unknown> = environment(enUSLocale);
    delete withoutLocale.locale;
    expect(isEnvironmentSnapshot(withoutLocale, 0)).toBe(false);
  });
});

test("date mode rejects explicit undefined in config and patches", () => {
  for (const date of [undefined, { arrows: undefined }]) {
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [{ op: "create", id: 65536, kind: { stepper: { date } } }],
      }),
    ).toBe(false);
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [{ op: "patch", id: 65536, props: { date: { set: date } } }],
      }),
    ).toBe(false);
  }
});
