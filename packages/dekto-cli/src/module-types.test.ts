import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { describe, expect, test } from "vitest";
import {
  MAX_DEFINITIONS,
  MAX_EVENTS,
  MAX_FUNCTIONS,
  MAX_MODULES,
  MAX_NAME_BYTES,
  MAX_PARAMETERS,
  MAX_SAFE_INTEGER,
  MAX_TYPE_NODES,
  MAX_VALUE_DEPTH,
} from "./module-limits.js";
import {
  GENERATED_LINE,
  isGeneratedModuleTypes,
  MAX_MODULE_TYPES_BYTES,
  MODULE_TYPES_RENDERER,
  ModuleTypesError,
  moduleTypesVersions,
  readModuleTypes,
  readModuleTypesHeader,
  renderModuleTypes,
} from "./module-types.js";
import { MODULE_NAME_RULE } from "./native-modules.js";

// fixtures/module-types/example.json is format 1 written by hand to cover every kind, and
// example.d.ts.golden is what the CLI renders from its exact bytes. DEKTO_UPDATE_GOLDENS=1
// writes the golden again.

const FIXTURES = new URL("../../../fixtures/module-types/", import.meta.url);
const EXAMPLE = new URL("example.json", FIXTURES);
const GOLDEN = new URL("example.d.ts.golden", FIXTURES);

const exampleBytes = () => new Uint8Array(readFileSync(EXAMPLE));

type Json = unknown;

/** A fresh copy of the example document. */
const example = (): { readonly modules: readonly Json[] } =>
  JSON.parse(readFileSync(EXAMPLE, "utf8"));

const encode = (value: unknown) =>
  new TextEncoder().encode(JSON.stringify(value));

/** The module types of `value` printed compactly, as the runner prints them. */
const read = (value: unknown) => readModuleTypes(encode(value));

/** The message `readModuleTypes` refuses `output` with. */
function refusal(output: Uint8Array): string {
  try {
    readModuleTypes(output);
  } catch (error) {
    if (error instanceof ModuleTypesError) return error.message;
    throw error;
  }
  throw new Error("the output was accepted");
}

/** A typed module with the given members over an empty one. */
const typedModule = (members: Record<string, unknown> = {}) => ({
  name: "probe",
  version: 1,
  typed: true,
  functions: [],
  events: [],
  definitions: [],
  ...members,
});

const document = (...modules: unknown[]) => ({ format: 1, modules });

/** A typed module whose one function takes one parameter of `type`. */
const takesModule = (type: Json, definitions: Json[] = [], name = "probe") =>
  typedModule({
    name,
    functions: [
      {
        name: "run",
        parameters: [{ name: "value", type }],
        result: { kind: "null" },
      },
    ],
    definitions,
  });

/** A document of one `takesModule`. */
const takes = (type: Json, definitions: Json[] = []) =>
  document(takesModule(type, definitions));

const nested = (depth: number): Json =>
  depth === 1
    ? { kind: "string" }
    : { kind: "array", items: nested(depth - 1) };

/** A typed module with each edge of the rendering. */
const SHAPES = document(
  typedModule({
    name: "shapes",
    functions: [
      {
        name: "draw",
        parameters: [
          {
            name: "default",
            type: { kind: "optional", of: { kind: "string" } },
          },
          { name: "class", type: { kind: "number" } },
          {
            name: "grid",
            type: {
              kind: "array",
              items: { kind: "array", items: { kind: "null" } },
            },
          },
          {
            name: "holes",
            type: {
              kind: "array",
              items: { kind: "optional", of: { kind: "bytes" } },
            },
          },
          {
            name: "maybe",
            type: {
              kind: "optional",
              of: { kind: "optional", of: { kind: "null" } },
            },
          },
          {
            name: "rest",
            type: {
              kind: "optional",
              of: { kind: "map", values: { kind: "boolean" } },
            },
          },
        ],
        result: {
          kind: "array",
          items: {
            kind: "map",
            values: { kind: "integer", min: 0, max: 1 },
          },
        },
      },
    ],
    definitions: [
      { name: "empty_record", kind: "record", fields: [] },
      { name: "Nothing", kind: "enum", values: [] },
      {
        name: "Quoted",
        kind: "enum",
        values: ['say "hi"', "back\\slash", "top-left"],
      },
    ],
  }),
);

describe("readModuleTypes", () => {
  test("reads the example as written, hashing the exact bytes", () => {
    const bytes = exampleBytes();
    const types = readModuleTypes(bytes);
    expect(types.modules).toEqual(example().modules);
    expect(types.hash).toBe(
      `sha256:${createHash("sha256").update(bytes).digest("hex")}`,
    );
    // The same document printed another way is another hash.
    expect(read(example()).hash).not.toBe(types.hash);
    expect(read(example()).modules).toEqual(types.modules);
    expect(moduleTypesVersions(types)).toEqual(
      new Map([
        ["files", 2],
        ["settings", 1],
        ["legacy", 3],
      ]),
    );
  });

  test(`reads at most MAX_MODULE_TYPES_BYTES (${MAX_MODULE_TYPES_BYTES})`, () => {
    const padded = (length: number) => {
      const text = JSON.stringify(document());
      return new TextEncoder().encode(text.padEnd(length, " "));
    };
    expect(readModuleTypes(padded(MAX_MODULE_TYPES_BYTES)).modules).toEqual([]);
    expect(refusal(padded(MAX_MODULE_TYPES_BYTES + 1))).toBe(
      `the output is ${MAX_MODULE_TYPES_BYTES + 1} bytes, more than ${MAX_MODULE_TYPES_BYTES}`,
    );
  });

  test("refuses output that is not UTF-8 JSON", () => {
    expect(refusal(new Uint8Array([0x7b, 0xff, 0x7d]))).toBe(
      "the output is not UTF-8",
    );
    expect(refusal(new TextEncoder().encode('{"format": 1,'))).toBe(
      "the output is not JSON",
    );
    // The runner prints no byte order mark, so one is not skipped.
    const marked = new TextEncoder().encode(`﻿${JSON.stringify(document())}`);
    expect(refusal(marked)).toBe("the output is not JSON");
    expect(refusal(encode([]))).toBe("the output: not an object");
    expect(refusal(encode(null))).toBe("the output: not an object");
  });

  test.each([
    [2, "format: not 1, the only format this CLI reads"],
    ["1", "format: not 1, the only format this CLI reads"],
    [0, "format: not 1, the only format this CLI reads"],
  ])("refuses format %j", (format, message) => {
    expect(refusal(encode({ format, modules: [] }))).toBe(message);
  });

  test("refuses a member format 1 lacks, never naming it, and a missing one", () => {
    const cases: [Json, string][] = [
      [
        { format: 1, modules: [], extra: 1 },
        "the output: 1 member that format 1 does not define",
      ],
      [{ modules: [] }, "the output: missing format"],
      [{ format: 1 }, "the output: missing modules"],
      [
        document(typedModule({ "\u001b[31mred": 1, other: 2 })),
        "modules[0]: 2 members that format 1 does not define",
      ],
      [
        document({
          name: "a",
          version: 1,
          typed: false,
          functions: [],
          events: [],
        }),
        "modules[0]: 1 member that format 1 does not define",
      ],
      [
        document({
          name: "a",
          version: 1,
          typed: false,
          functions: [{ name: "f", parameters: [] }],
        }),
        "modules[0].functions[0]: 1 member that format 1 does not define",
      ],
      [
        document({
          name: "a",
          version: 1,
          typed: true,
          functions: [],
          events: [],
        }),
        "modules[0]: missing definitions",
      ],
      [
        document({ name: "a", version: 1, functions: [] }),
        "modules[0].typed: not true or false",
      ],
      [
        document({ name: "a", version: 1, typed: "yes", functions: [] }),
        "modules[0].typed: not true or false",
      ],
      [
        takes({ kind: "string", min: 0 }),
        "modules[0].functions[0].parameters[0].type: 1 member that format 1 does not define",
      ],
      [
        takes({ kind: "array" }),
        "modules[0].functions[0].parameters[0].type: missing items",
      ],
      [
        takes({ kind: "tuple" }),
        "modules[0].functions[0].parameters[0].type.kind: not a kind of format 1",
      ],
      [
        takes({}),
        "modules[0].functions[0].parameters[0].type.kind: not a kind of format 1",
      ],
      [
        takes("string"),
        "modules[0].functions[0].parameters[0].type: not an object",
      ],
      [
        document(
          typedModule({
            functions: [
              { name: "f", parameters: [], result: { kind: "null" }, doc: "" },
            ],
          }),
        ),
        "modules[0].functions[0]: 1 member that format 1 does not define",
      ],
      [
        document(
          typedModule({
            events: [{ name: "tick", type: { kind: "null" }, doc: "" }],
          }),
        ),
        "modules[0].events[0]: 1 member that format 1 does not define",
      ],
      [
        takes({ kind: "ref", name: "R" }, [
          {
            name: "R",
            kind: "record",
            fields: [{ key: "a", type: { kind: "null" }, doc: "" }],
          },
        ]),
        "modules[0].definitions[0].fields[0]: 1 member that format 1 does not define",
      ],
      [
        takes({ kind: "ref", name: "R" }, [
          { name: "R", kind: "enum", values: ["a"], fields: [] },
        ]),
        "modules[0].definitions[0]: 1 member that format 1 does not define",
      ],
      [
        takes({ kind: "ref", name: "R" }, [
          { name: "R", kind: "struct", fields: [] },
        ]),
        "modules[0].definitions[0].kind: not record or enum",
      ],
      [
        document(typedModule({ functions: {} })),
        "modules[0].functions: not an array",
      ],
    ];
    for (const [value, message] of cases)
      expect(refusal(encode(value))).toBe(message);
  });

  test("refuses a name that breaks the rule wherever a name stands", () => {
    const bad = `not a name (${MODULE_NAME_RULE})`;
    const record = (fields: unknown[]) =>
      takes({ kind: "ref", name: "R" }, [
        { name: "R", kind: "record", fields },
      ]);
    const cases: [Json, string][] = [
      [document(typedModule({ name: "1a" })), `modules[0].name: ${bad}`],
      [document(typedModule({ name: "__proto__" })), `modules[0].name: ${bad}`],
      [document(typedModule({ name: 7 })), `modules[0].name: ${bad}`],
      [
        document(typedModule({ name: "a".repeat(MAX_NAME_BYTES + 1) })),
        `modules[0].name: ${bad}`,
      ],
      [
        document({
          name: "a",
          version: 1,
          typed: false,
          functions: [{ name: "a-b" }],
        }),
        `modules[0].functions[0].name: ${bad}`,
      ],
      [
        document(
          typedModule({
            functions: [{ name: "", parameters: [], result: { kind: "null" } }],
          }),
        ),
        `modules[0].functions[0].name: ${bad}`,
      ],
      [
        document(
          typedModule({
            functions: [
              {
                name: "f",
                parameters: [{ name: "é", type: { kind: "null" } }],
                result: { kind: "null" },
              },
            ],
          }),
        ),
        `modules[0].functions[0].parameters[0].name: ${bad}`,
      ],
      [
        document(
          typedModule({
            events: [{ name: "on tick", type: { kind: "null" } }],
          }),
        ),
        `modules[0].events[0].name: ${bad}`,
      ],
      [
        takes({ kind: "ref", name: "R" }, [
          { name: "_R", kind: "enum", values: ["a"] },
        ]),
        `modules[0].definitions[0].name: ${bad}`,
      ],
      [
        record([{ key: "a b", type: { kind: "null" } }]),
        `modules[0].definitions[0].fields[0].key: ${bad}`,
      ],
      [
        takes({ kind: "ref", name: "R.x" }),
        `modules[0].functions[0].parameters[0].type.name: ${bad}`,
      ],
    ];
    for (const [value, message] of cases)
      expect(refusal(encode(value))).toBe(message);
  });

  test("refuses a version that is not a u32", () => {
    const message = "modules[0].version: not an integer from 0 to 4294967295";
    for (const version of [-1, 1.5, 2 ** 32, "1", null])
      expect(refusal(encode(document(typedModule({ version }))))).toBe(message);
    for (const version of [0, 2 ** 32 - 1])
      expect(read(document(typedModule({ version }))).modules[0]?.version).toBe(
        version,
      );
  });

  test("refuses each duplicate in its scope", () => {
    const fn = (name: string, parameters: unknown[] = []) => ({
      name,
      parameters,
      result: { kind: "null" },
    });
    const parameter = (name: string) => ({ name, type: { kind: "null" } });
    const cases: [Json, string][] = [
      [
        document(typedModule({ name: "a" }), {
          name: "a",
          version: 2,
          typed: false,
          functions: [],
        }),
        "modules[1].name: a is declared twice",
      ],
      [
        document(typedModule({ functions: [fn("f"), fn("g"), fn("f")] })),
        "modules[0].functions[2].name: f is declared twice",
      ],
      [
        document({
          name: "a",
          version: 1,
          typed: false,
          functions: [{ name: "f" }, { name: "f" }],
        }),
        "modules[0].functions[1].name: f is declared twice",
      ],
      [
        document(
          typedModule({
            functions: [fn("f", [parameter("x"), parameter("x")])],
          }),
        ),
        "modules[0].functions[0].parameters[1].name: x is declared twice",
      ],
      [
        document(
          typedModule({
            events: [
              { name: "tick", type: { kind: "null" } },
              { name: "tick", type: { kind: "number" } },
            ],
          }),
        ),
        "modules[0].events[1].name: tick is declared twice",
      ],
      [
        takes({ kind: "ref", name: "R" }, [
          { name: "R", kind: "enum", values: ["a"] },
          { name: "R", kind: "enum", values: ["b"] },
        ]),
        "modules[0].definitions[1].name: R is declared twice",
      ],
      [
        takes({ kind: "ref", name: "R" }, [
          {
            name: "R",
            kind: "record",
            fields: [
              { key: "a", type: { kind: "null" } },
              { key: "a", type: { kind: "null" } },
            ],
          },
        ]),
        "modules[0].definitions[0].fields[1].key: a is declared twice",
      ],
      [
        takes({ kind: "ref", name: "R" }, [
          { name: "R", kind: "enum", values: ["a", "b", "a"] },
        ]),
        "modules[0].definitions[0].values[2]: a text the enum already has",
      ],
    ];
    for (const [value, message] of cases)
      expect(refusal(encode(value))).toBe(message);
    // A name may repeat across scopes: a function, its parameter, an event and a field.
    expect(() =>
      read(
        document(
          typedModule({
            functions: [fn("same", [parameter("same")])],
            events: [{ name: "same", type: { kind: "ref", name: "same" } }],
            definitions: [
              {
                name: "same",
                kind: "record",
                fields: [{ key: "same", type: { kind: "null" } }],
              },
            ],
          }),
          {
            name: "other",
            version: 1,
            typed: false,
            functions: [{ name: "same" }],
          },
        ),
      ),
    ).not.toThrow();
  });

  test("refuses a ref to no definition of its own module", () => {
    expect(refusal(encode(takes({ kind: "ref", name: "Missing" })))).toBe(
      "modules[0].functions[0].parameters[0].type.name: Missing is not a definition of the module",
    );
    // A definition of another module does not count.
    const value = document(
      typedModule({
        name: "a",
        definitions: [{ name: "R", kind: "enum", values: ["x"] }],
      }),
      takesModule({ kind: "ref", name: "R" }),
    );
    expect(refusal(encode(value))).toBe(
      "modules[1].functions[0].parameters[0].type.name: R is not a definition of the module",
    );
    // Records may refer to themselves and to each other.
    expect(() =>
      read(
        takes({ kind: "ref", name: "A" }, [
          {
            name: "A",
            kind: "record",
            fields: [{ key: "b", type: { kind: "ref", name: "B" } }],
          },
          {
            name: "B",
            kind: "record",
            fields: [
              {
                key: "a",
                type: { kind: "optional", of: { kind: "ref", name: "A" } },
              },
            ],
          },
        ]),
      ),
    ).not.toThrow();
  });

  test("refuses an integer range outside the safe integers or upside down", () => {
    const at = "modules[0].functions[0].parameters[0].type";
    const range = `not an integer from -${MAX_SAFE_INTEGER} to ${MAX_SAFE_INTEGER}`;
    const integer = (min: unknown, max: unknown) =>
      encode(takes({ kind: "integer", min, max }));
    expect(refusal(integer(0, MAX_SAFE_INTEGER + 1))).toBe(
      `${at}.max: ${range}`,
    );
    expect(refusal(integer(-MAX_SAFE_INTEGER - 1, 0))).toBe(
      `${at}.min: ${range}`,
    );
    expect(refusal(integer(0.5, 1))).toBe(`${at}.min: ${range}`);
    expect(refusal(integer("0", 1))).toBe(`${at}.min: ${range}`);
    expect(refusal(integer(2, 1))).toBe(`${at}: min is more than max`);
    expect(
      read(
        takes({
          kind: "integer",
          min: -MAX_SAFE_INTEGER,
          max: MAX_SAFE_INTEGER,
        }),
      ).modules,
    ).toHaveLength(1);
    expect(
      read(takes({ kind: "integer", min: 3, max: 3 })).modules,
    ).toHaveLength(1);
  });

  test(`refuses an enum text that is empty, over ${MAX_NAME_BYTES} bytes, not well formed or has a control character`, () => {
    const enumeration = (text: string) =>
      encode(
        takes({ kind: "ref", name: "E" }, [
          { name: "E", kind: "enum", values: [text] },
        ]),
      );
    const message = `modules[0].definitions[0].values[0]: not an enum text (1 to ${MAX_NAME_BYTES} bytes of UTF-8 without control characters)`;
    for (const text of [
      "",
      // 33 characters, but 66 bytes.
      "é".repeat(MAX_NAME_BYTES / 2 + 1),
      "a\u0007",
      "a\u007f",
      "a\u0085",
      "\ud800",
    ])
      expect(refusal(enumeration(text))).toBe(message);
    expect(
      refusal(
        encode(
          takes({ kind: "ref", name: "E" }, [
            { name: "E", kind: "enum", values: [1] },
          ]),
        ),
      ),
    ).toBe(message);
    for (const text of [
      "é".repeat(MAX_NAME_BYTES / 2),
      "top-left",
      'say "hi"',
      "a b",
    ])
      expect(() => readModuleTypes(enumeration(text))).not.toThrow();
  });

  test(`refuses inline types nested deeper than MAX_VALUE_DEPTH (${MAX_VALUE_DEPTH})`, () => {
    expect(() => read(takes(nested(MAX_VALUE_DEPTH)))).not.toThrow();
    const at = `modules[0].functions[0].parameters[0].type${".items".repeat(MAX_VALUE_DEPTH)}`;
    expect(refusal(encode(takes(nested(MAX_VALUE_DEPTH + 1))))).toBe(
      `${at}: inline types nested deeper than ${MAX_VALUE_DEPTH}`,
    );
    // Each kind that holds a type is a level, and so is a record field's type.
    const optional = (depth: number): Json =>
      depth === 1
        ? { kind: "null" }
        : { kind: "optional", of: optional(depth - 1) };
    const map = (depth: number): Json =>
      depth === 1 ? { kind: "null" } : { kind: "map", values: map(depth - 1) };
    expect(refusal(encode(takes(optional(MAX_VALUE_DEPTH + 1))))).toMatch(
      /deeper than/,
    );
    expect(refusal(encode(takes(map(MAX_VALUE_DEPTH + 1))))).toMatch(
      /deeper than/,
    );
    expect(
      refusal(
        encode(
          takes({ kind: "ref", name: "R" }, [
            {
              name: "R",
              kind: "record",
              fields: [{ key: "a", type: nested(MAX_VALUE_DEPTH + 1) }],
            },
          ]),
        ),
      ),
    ).toMatch(
      /^modules\[0\]\.definitions\[0\]\.fields\[0\]\.type(\.items)+: inline types nested deeper than/,
    );
    // JSON far deeper than any type is refused without recursing through all of it.
    const levels = 100_000;
    const deep = `${'{"kind":"array","items":'.repeat(levels)}{"kind":"string"}${"}".repeat(levels)}`;
    const text = JSON.stringify(takes("DEEP")).replace('"DEEP"', deep);
    expect(refusal(new TextEncoder().encode(text))).toMatch(/deeper than/);
  });

  test("refuses counts over the limits a runner obeys", () => {
    const untyped = (index: number) => ({
      name: `m${index}`,
      version: 1,
      typed: false,
      functions: [],
    });
    const fns = (count: number) =>
      Array.from({ length: count }, (_, index) => ({
        name: `f${index}`,
        parameters: [],
        result: { kind: "null" },
      }));
    const parameters = (count: number) =>
      Array.from({ length: count }, (_, index) => ({
        name: `p${index}`,
        type: { kind: "null" },
      }));
    const events = (count: number) =>
      Array.from({ length: count }, (_, index) => ({
        name: `e${index}`,
        type: { kind: "null" },
      }));
    const accepted: Json[] = [
      document(
        ...Array.from({ length: MAX_MODULES }, (_, index) => untyped(index)),
      ),
      document(typedModule({ functions: fns(MAX_FUNCTIONS) })),
      document({
        name: "a",
        version: 1,
        typed: false,
        functions: fns(MAX_FUNCTIONS).map(({ name }) => ({ name })),
      }),
      document(
        typedModule({
          functions: [
            {
              name: "f",
              parameters: parameters(MAX_PARAMETERS),
              result: { kind: "null" },
            },
          ],
        }),
      ),
      document(typedModule({ events: events(MAX_EVENTS) })),
    ];
    for (const value of accepted) expect(() => read(value)).not.toThrow();
    const cases: [Json, string][] = [
      [
        document(
          ...Array.from({ length: MAX_MODULES + 1 }, (_, index) =>
            untyped(index),
          ),
        ),
        `modules: ${MAX_MODULES + 1} modules, more than ${MAX_MODULES}`,
      ],
      [
        document(typedModule({ functions: fns(MAX_FUNCTIONS + 1) })),
        `modules[0].functions: ${MAX_FUNCTIONS + 1} functions, more than ${MAX_FUNCTIONS}`,
      ],
      [
        document({
          name: "a",
          version: 1,
          typed: false,
          functions: fns(MAX_FUNCTIONS + 1).map(({ name }) => ({ name })),
        }),
        `modules[0].functions: ${MAX_FUNCTIONS + 1} functions, more than ${MAX_FUNCTIONS}`,
      ],
      [
        document(
          typedModule({
            functions: [
              {
                name: "f",
                parameters: parameters(MAX_PARAMETERS + 1),
                result: { kind: "null" },
              },
            ],
          }),
        ),
        `modules[0].functions[0].parameters: ${MAX_PARAMETERS + 1} parameters, more than ${MAX_PARAMETERS}`,
      ],
      [
        document(typedModule({ events: events(MAX_EVENTS + 1) })),
        `modules[0].events: ${MAX_EVENTS + 1} events, more than ${MAX_EVENTS}`,
      ],
    ];
    for (const [value, message] of cases)
      expect(refusal(encode(value))).toBe(message);
  });

  test(`refuses a module of more than MAX_TYPE_NODES (${MAX_TYPE_NODES}) type nodes`, () => {
    // The parameter's ref and the null result are a node each, and each enum text one
    // more.
    const texts = (count: number) =>
      Array.from({ length: count }, (_, index) => `t${index}`);
    const enumeration = (count: number) =>
      takes({ kind: "ref", name: "E" }, [
        { name: "E", kind: "enum", values: texts(count) },
      ]);
    expect(() => read(enumeration(MAX_TYPE_NODES - 2))).not.toThrow();
    expect(refusal(encode(enumeration(MAX_TYPE_NODES - 1)))).toBe(
      `modules[0]: more than ${MAX_TYPE_NODES} type nodes`,
    );
    // A field is a node, and so is its type: 2 per field, plus the ref and the result.
    const fields = (count: number) =>
      Array.from({ length: count }, (_, index) => ({
        key: `k${index}`,
        type: { kind: "null" },
      }));
    const record = (count: number) =>
      takes({ kind: "ref", name: "R" }, [
        { name: "R", kind: "record", fields: fields(count) },
      ]);
    expect(() => read(record(MAX_TYPE_NODES / 2 - 1))).not.toThrow();
    expect(refusal(encode(record(MAX_TYPE_NODES / 2)))).toBe(
      `modules[0]: more than ${MAX_TYPE_NODES} type nodes`,
    );
    // Inline types count each level: 8 functions of 2 types 32 deep and 16 events of 1
    // are 1,024 nodes, and one more event is one too many.
    const wide = (extra: Json[]) =>
      document(
        typedModule({
          functions: Array.from({ length: 8 }, (_, index) => ({
            name: `f${index}`,
            parameters: [{ name: "p", type: nested(MAX_VALUE_DEPTH) }],
            result: nested(MAX_VALUE_DEPTH),
          })),
          events: [
            ...Array.from({ length: 16 }, (_, index) => ({
              name: `e${index}`,
              type: nested(MAX_VALUE_DEPTH),
            })),
            ...extra,
          ],
        }),
      );
    expect(() => read(wide([]))).not.toThrow();
    expect(
      refusal(encode(wide([{ name: "last", type: { kind: "null" } }]))),
    ).toBe(`modules[0]: more than ${MAX_TYPE_NODES} type nodes`);
    // Each module has its own count.
    const full = (name: string) =>
      takesModule(
        { kind: "ref", name: "E" },
        [{ name: "E", kind: "enum", values: texts(MAX_TYPE_NODES - 2) }],
        name,
      );
    expect(() => read(document(full("a"), full("b")))).not.toThrow();
    // Definitions have their own limit, since an empty enum holds no type node.
    const definitions = Array.from(
      { length: MAX_DEFINITIONS + 1 },
      (_, index) => ({ name: `D${index}`, kind: "enum", values: [] }),
    );
    expect(refusal(encode(document(typedModule({ definitions }))))).toBe(
      `modules[0].definitions: ${MAX_DEFINITIONS + 1} definitions, more than ${MAX_DEFINITIONS}`,
    );
  });

  test("refuses two definitions with one type alias, and an alias the file itself uses", () => {
    const withDefinition = (module: string, definition: string) =>
      typedModule({
        name: module,
        definitions: [{ name: definition, kind: "enum", values: ["a"] }],
      });
    expect(
      refusal(
        encode(
          document(
            withDefinition("my_files", "Options"),
            withDefinition("myFiles", "Options"),
          ),
        ),
      ),
    ).toBe(
      "modules[1].definitions[0]: its type alias MyFilesOptions is also the alias of modules[0].definitions[0]",
    );
    expect(
      refusal(
        encode(
          document(
            withDefinition("files", "Read_options"),
            withDefinition("filesRead", "options"),
          ),
        ),
      ),
    ).toBe(
      "modules[1].definitions[0]: its type alias FilesReadOptions is also the alias of modules[0].definitions[0]",
    );
    for (const [module, definition, alias] of [
      ["native", "Value", "NativeValue"],
      ["native", "ModuleTypes", "NativeModuleTypes"],
      ["uint8", "Array", "Uint8Array"],
    ] as const)
      expect(
        refusal(encode(document(withDefinition(module, definition)))),
      ).toBe(
        `modules[0].definitions[0]: its type alias ${alias} is a name the declaration file uses`,
      );
  });
});

describe("renderModuleTypes", () => {
  test("renders fixtures/module-types/example.json as example.d.ts.golden", () => {
    const rendered = renderModuleTypes(readModuleTypes(exampleBytes()));
    if (process.env.DEKTO_UPDATE_GOLDENS === "1")
      writeFileSync(GOLDEN, rendered);
    expect(rendered).toBe(readFileSync(GOLDEN, "utf8"));
  });

  test("renders the same types to the same text", () => {
    const first = renderModuleTypes(readModuleTypes(exampleBytes()));
    expect(renderModuleTypes(readModuleTypes(exampleBytes()))).toBe(first);
    // Modules keep the runner's order, so another order is another file.
    const text = renderModuleTypes(
      read(document(...[...example().modules].reverse())),
    );
    expect(text.indexOf("    legacy: {")).toBeLessThan(
      text.indexOf("    files: {"),
    );
  });

  test("is a module even with no other import or export, and only then has an empty export", () => {
    const none = renderModuleTypes(read(document()));
    const hash = read(document()).hash;
    expect(none).toBe(
      `${GENERATED_LINE}\n// dekto-module-types ${MODULE_TYPES_RENDERER} ${hash}\n\nexport {};\n`,
    );
    const plain = renderModuleTypes(
      read(
        document(
          typedModule({
            functions: [
              { name: "f", parameters: [], result: { kind: "boolean" } },
            ],
          }),
        ),
      ),
    );
    expect(plain).toContain(
      '\n\nexport {};\n\ndeclare module "@dekto/core" {\n',
    );
    expect(plain).not.toContain("import");
    const aliased = renderModuleTypes(
      read(
        takes({ kind: "ref", name: "E" }, [
          { name: "E", kind: "enum", values: ["a"] },
        ]),
      ),
    );
    expect(aliased).not.toContain("export {}");
    expect(aliased).not.toContain("import");
    const any = renderModuleTypes(
      read(takes({ kind: "map", values: { kind: "any" } })),
    );
    expect(any).toContain(
      '\n\nimport type { NativeValue } from "@dekto/core";\n\ndeclare module',
    );
    expect(any).not.toContain("export {}");
  });

  test("types an untyped module's function names and leaves its arguments and events untyped", () => {
    const text = renderModuleTypes(
      read(
        document({ name: "plain", version: 1, typed: false, functions: [] }),
      ),
    );
    expect(text).toContain(
      [
        "    plain: {",
        "      functions: Record<never, never>;",
        "      events: {",
        "        [event: string]: NativeValue;",
        "      };",
        "    };",
      ].join("\n"),
    );
    expect(text).toContain('import type { NativeValue } from "@dekto/core";');
  });

  test("renders each parameter, field and kind", () => {
    const text = renderModuleTypes(read(SHAPES));
    expect(text).toContain(
      "          args: [default_: string | null, class_: number, grid: readonly (readonly null[])[], holes: readonly (Uint8Array | null)[], maybe?: null, rest?: { readonly [key: string]: boolean } | null];\n" +
        "          result: readonly { readonly [key: string]: number }[];\n",
    );
    expect(text).toContain(
      "export type ShapesEmptyRecord = Record<string, never>;\n",
    );
    expect(text).toContain("export type ShapesNothing = never;\n");
    expect(text).toContain(
      'export type ShapesQuoted = "say \\"hi\\"" | "back\\\\slash" | "top-left";\n',
    );
    // No events: addListener takes no name at all.
    expect(text).toContain("      events: Record<never, never>;\n");
  });
});

describe("the declaration file header", () => {
  const types = () => readModuleTypes(exampleBytes());

  test("states the renderer, the hash and each module's version in the runner's order", () => {
    const text = renderModuleTypes(types());
    expect(text.split("\n").slice(0, 2)).toEqual([
      GENERATED_LINE,
      `// dekto-module-types ${MODULE_TYPES_RENDERER} ${types().hash} files@2 settings@1 legacy@3`,
    ]);
    const header = readModuleTypesHeader(text);
    expect(header).toEqual({
      renderer: MODULE_TYPES_RENDERER,
      hash: types().hash,
      modules: new Map([
        ["files", 2],
        ["settings", 1],
        ["legacy", 3],
      ]),
    });
    expect([...(header?.modules.keys() ?? [])]).toEqual([
      "files",
      "settings",
      "legacy",
    ]);
    expect(readModuleTypesHeader(text.replaceAll("\n", "\r\n"))).toEqual(
      header,
    );
    expect(
      readModuleTypesHeader(renderModuleTypes(read(document())))?.modules,
    ).toEqual(new Map());
  });

  test("reads no header from a file whose first two lines are not one the renderer writes", () => {
    const [, second = "", ...rest] = renderModuleTypes(types()).split("\n");
    const withSecond = (line: string) =>
      [GENERATED_LINE, line, ...rest].join("\n");
    expect(readModuleTypesHeader(withSecond(second))).not.toBeNull();
    for (const line of [
      "",
      second.replace("// dekto-module-types", "// dekto-module-type"),
      second.replace("// dekto-module-types 1", "// dekto-module-types  1"),
      second.replace("// dekto-module-types 1", "// dekto-module-types 0"),
      second.replace("// dekto-module-types 1", "// dekto-module-types x"),
      second.replace("sha256:", "sha1:"),
      second.replace(/sha256:[0-9a-f]{4}/, "sha256:"),
      second.replace("files@2", "files@-2"),
      second.replace("files@2", "files@4294967296"),
      second.replace("files@2", "files@02"),
      second.replace("files@2", "1files@2"),
      second.replace("settings@1", "files@1"),
      `${second} `,
    ])
      expect(readModuleTypesHeader(withSecond(line))).toBeNull();
    expect(readModuleTypesHeader(`// My own types.\n${second}\n`)).toBeNull();
    expect(readModuleTypesHeader(GENERATED_LINE)).toBeNull();
  });

  test("marks a file as generated by its first line only", () => {
    const text = renderModuleTypes(types());
    expect(isGeneratedModuleTypes(text)).toBe(true);
    expect(isGeneratedModuleTypes(text.replaceAll("\n", "\r\n"))).toBe(true);
    expect(isGeneratedModuleTypes(`${GENERATED_LINE}\n`)).toBe(true);
    expect(isGeneratedModuleTypes(GENERATED_LINE)).toBe(false);
    expect(isGeneratedModuleTypes(`${GENERATED_LINE} And mine.\n`)).toBe(false);
    expect(isGeneratedModuleTypes(`\n${text}`)).toBe(false);
    expect(isGeneratedModuleTypes('declare module "@dekto/core" {}\n')).toBe(
      false,
    );
  });
});

// The golden type-checks against packages/dekto in a program of its own, as an app's
// src/native-modules.d.ts would: the two virtual files below sit in packages/dekto/src,
// where "@dekto/core" resolves to the package itself, and are never written to disk.

const DEKTO = fileURLToPath(new URL("../../dekto/", import.meta.url));
const DECLARATIONS = `${DEKTO}src/module-types-golden.virtual.d.ts`;
const USE = `${DEKTO}src/module-types-golden-use.virtual.ts`;

/** An app's code that uses every module of the golden. */
const USE_TEXT = `import { NativeModules, type NativeValue } from "@dekto/core";
import type { FilesEntry, FilesReadOptions } from "./module-types-golden.virtual.js";

export async function use(): Promise<readonly unknown[]> {
  const files = NativeModules.get("files");
  const settings = NativeModules.get("settings");
  const legacy = NativeModules.get("legacy");
  if (files === null || settings === null || legacy === null) return [];
  const options: FilesReadOptions = { encoding: "latin1", maxBytes: 4096, range: { start: 0, end: 10 } };
  const text: string = await files.call("readText", "/a.txt", options);
  await files.call("readText", "/a.txt");
  await files.call("readText", "/a.txt", null);
  // @ts-expect-error: "ascii" is not an encoding.
  await files.call("readText", "/a.txt", { encoding: "ascii" });
  // @ts-expect-error: a member ReadOptions does not declare.
  await files.call("readText", "/a.txt", { encoding: "utf8", lines: 3 });
  const bytes: Uint8Array = await files.call("readBytes", "/a.bin");
  const entry: FilesEntry = await files.call("stat", "/a");
  const kind: "file" | "directory" | "symbolic-link" = entry.kind;
  const children: readonly FilesEntry[] | null | undefined = entry.children;
  const found: readonly string[] = await files.call("find", null, "*.txt", 10);
  await files.call("find", "/", "*.txt");
  // @ts-expect-error: root comes before a required parameter, so it is always passed.
  await files.call("find", "*.txt");
  await files.call("write", "/a.bin", bytes, -1);
  // @ts-expect-error: data is bytes, not a string.
  await files.call("write", "/a.bin", "text", 0);
  const sizes: { readonly [key: string]: number | null } = await files.call("sizes", ["/a"]);
  const remove = files.addListener("progress", (progress) => {
    const done: number = progress.done;
    const current: FilesEntry | null | undefined = progress.current;
    return [done, current];
  });
  files.addListener("changed", (paths) => paths.length);
  // @ts-expect-error: an event the module does not declare.
  files.addListener("removed", () => {});
  const value: NativeValue = await settings.call("get", "theme");
  await settings.call("get", "theme", "light");
  await settings.call("set", "theme", { dark: true });
  const all: { readonly [key: string]: NativeValue } = await settings.call("all");
  const ok: boolean = await settings.call("configure", true, 0.5, -3);
  // @ts-expect-error: configure takes three arguments.
  await settings.call("configure", true, 0.5);
  // @ts-expect-error: settings declares no events.
  settings.addListener("changed", () => {});
  await legacy.call("ping", 1, "two", [null]);
  // @ts-expect-error: legacy has no function pang.
  await legacy.call("pang");
  legacy.addListener("anything", (payload: NativeValue) => payload);
  remove();
  return [text, kind, children, found, sizes, value, all, ok];
}
`;

/** The diagnostics of the two virtual files, compiled with packages/dekto's options. */
function diagnostics(declarations: string, use = USE_TEXT): string[] {
  const configPath = `${DEKTO}tsconfig.json`;
  const config = ts.getParsedCommandLineOfConfigFile(configPath, undefined, {
    ...ts.sys,
    onUnRecoverableConfigFileDiagnostic(diagnostic) {
      throw new Error(
        ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n"),
      );
    },
  });
  if (config === undefined) throw new Error(`cannot read ${configPath}`);
  // The base config skips declaration files, which would hide every error in the golden.
  const options = { ...config.options, skipLibCheck: false };
  const virtual = new Map([
    [DECLARATIONS, declarations],
    [USE, use],
  ]);
  const host = ts.createCompilerHost(options);
  const { fileExists, readFile, getSourceFile } = host;
  host.fileExists = (path) => virtual.has(path) || fileExists.call(host, path);
  host.readFile = (path) => virtual.get(path) ?? readFile.call(host, path);
  host.getSourceFile = (path, language, ...rest) => {
    const text = virtual.get(path);
    return text === undefined
      ? getSourceFile.call(host, path, language, ...rest)
      : ts.createSourceFile(path, text, language);
  };
  const program = ts.createProgram([USE], options, host);
  return [DECLARATIONS, USE].flatMap((path) => {
    const source = program.getSourceFile(path);
    if (source === undefined) throw new Error(`${path} is not in the program`);
    return [
      ...program.getSyntacticDiagnostics(source),
      ...program.getSemanticDiagnostics(source),
    ].map((diagnostic) => {
      const { line } = source.getLineAndCharacterOfPosition(
        diagnostic.start ?? 0,
      );
      return `${path.slice(DEKTO.length)}:${line + 1}: ${ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n")}`;
    });
  });
}

test("the golden type-checks against packages/dekto and types every call", () => {
  const golden = readFileSync(GOLDEN, "utf8");
  expect(diagnostics(golden)).toEqual([]);
  // The golden itself is checked: a broken alias in it is reported.
  expect(
    diagnostics(
      golden.replace(
        "children?: readonly FilesEntry[]",
        "children?: readonly FilesEntri[]",
      ),
    ),
  ).toEqual([
    expect.stringMatching(
      /^src\/module-types-golden\.virtual\.d\.ts:\d+: Cannot find name 'FilesEntri'/,
    ),
  ]);
  // Every edge renders as TypeScript: reserved words as labels, arrays of unions and of
  // arrays, quoted enum texts, empty records and enums.
  const shapes = `import { NativeModules } from "@dekto/core";
import type { ShapesEmptyRecord, ShapesNothing, ShapesQuoted } from "./module-types-golden.virtual.js";

export async function use(nothing: ShapesNothing): Promise<readonly unknown[]> {
  const shapes = NativeModules.get("shapes");
  if (shapes === null) return [];
  const quoted: ShapesQuoted = 'say "hi"';
  const empty: ShapesEmptyRecord = {};
  const drawn: readonly { readonly [key: string]: number }[] = await shapes.call("draw", null, 1, [[null]], [null, new Uint8Array()]);
  await shapes.call("draw", "a", 1, [], [], null, { visible: true });
  // @ts-expect-error: draw's first parameter is before a required one.
  await shapes.call("draw", 1, [], []);
  return [nothing, quoted, empty, drawn];
}
`;
  expect(diagnostics(renderModuleTypes(read(SHAPES)), shapes)).toEqual([]);
}, 60_000);
