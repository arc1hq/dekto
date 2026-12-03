import { describe, expect, test } from "vitest";
import { ConfigError, parseConfig } from "./config.js";
import { MAX_MODULES, MAX_NAME_BYTES } from "./module-limits.js";
import {
  isModuleName,
  MODULE_NAME_RULE,
  presentText,
  runnerModules,
  sortedModules,
  unmetModule,
} from "./native-modules.js";

const NAME = 'package.json "dekto".native';

const native = (value: unknown) => parseConfig({ native: value }).native;

describe("the module name rule", () => {
  // The cases of the_name_rule in crates/dekto-module/src/tests/names.rs.
  test.each([
    "a",
    "Z",
    "files",
    "readText",
    "a_1_B",
    "a__",
    "a".repeat(MAX_NAME_BYTES),
  ])("%j is a module name", (name) => {
    expect(isModuleName(name)).toBe(true);
  });

  test.each([
    "",
    "a".repeat(MAX_NAME_BYTES + 1),
    "1a",
    "_a",
    "é",
    "a-b",
    "ab c",
    "aé",
    "a\0",
    // Names a plain object holds on its prototype.
    "__proto__",
  ])("%j is not a module name", (name) => {
    expect(isModuleName(name)).toBe(false);
  });
});

describe('"dekto".native', () => {
  test("takes the runner crate and each module with its minimum version", () => {
    expect(
      native({ crate: "native", modules: { files: 1, echo: 4294967295 } }),
    ).toEqual({
      crate: "native",
      modules: new Map([
        ["files", 1],
        ["echo", 4294967295],
      ]),
    });
    expect(native({ crate: "../shared/runner", modules: {} })).toEqual({
      crate: "../shared/runner",
      modules: new Map(),
    });
    expect(parseConfig({})).toEqual({});
  });

  test(`names at most ${MAX_MODULES} modules`, () => {
    const modules = (count: number) =>
      Object.fromEntries(
        Array.from({ length: count }, (_, index) => [`m${index}`, 1]),
      );
    expect(
      native({ crate: "native", modules: modules(MAX_MODULES) })?.modules.size,
    ).toBe(MAX_MODULES);
    expect(() =>
      native({ crate: "native", modules: modules(MAX_MODULES + 1) }),
    ).toThrow(
      `${NAME}.modules names ${MAX_MODULES + 1} modules, more than a runner registers (${MAX_MODULES})`,
    );
  });

  test.each<[unknown, string]>([
    [null, " must be an object"],
    [[], " must be an object"],
    ["native", " must be an object"],
    [{ modules: {} }, ".crate must be the directory"],
    [{ crate: "native" }, ".modules must be an object"],
    [{ crate: "native", modules: [] }, ".modules must be an object"],
    [{ crate: "native", modules: null }, ".modules must be an object"],
    [{ crate: "native", modules: {}, extra: 1 }, ".extra is not a known key"],
    [{ crate: "", modules: {} }, ".crate must be the directory"],
    [{ crate: "/opt/runner", modules: {} }, ".crate must be the directory"],
    [{ crate: "a\0b", modules: {} }, ".crate must be the directory"],
    [{ crate: 7, modules: {} }, ".crate must be the directory"],
    [
      { crate: "native", modules: { "a-b": 1 } },
      `.modules names "a-b", which is not a module name: ${MODULE_NAME_RULE}`,
    ],
    [
      { crate: "native", modules: { "": 1 } },
      '.modules names "", which is not a module name',
    ],
    [{ crate: "native", modules: { echo: 0 } }, ".modules.echo must be"],
    [{ crate: "native", modules: { echo: -1 } }, ".modules.echo must be"],
    [{ crate: "native", modules: { echo: 1.5 } }, ".modules.echo must be"],
    [{ crate: "native", modules: { echo: "1" } }, ".modules.echo must be"],
    [{ crate: "native", modules: { echo: null } }, ".modules.echo must be"],
    [
      { crate: "native", modules: { echo: 4294967296 } },
      ".modules.echo must be a whole number from 1 to 4294967295",
    ],
  ])("%j is refused by name", (value, message) => {
    const call = () => native(value);
    expect(call).toThrow(ConfigError);
    expect(call).toThrow(`${NAME}${message}`);
  });

  test("a module named __proto__ in JSON is refused, not read as a prototype", () => {
    const value: unknown = JSON.parse(
      '{"crate":"native","modules":{"__proto__":1}}',
    );
    expect(() => native(value)).toThrow(
      `${NAME}.modules names "__proto__", which is not a module name`,
    );
  });
});

describe("a runner's modules", () => {
  test("are its --version --json modules object, or none when it states none", () => {
    expect(runnerModules({ echo: 1, files: 0 })).toEqual(
      new Map([
        ["echo", 1],
        ["files", 0],
      ]),
    );
    expect(runnerModules(undefined)).toEqual(new Map());
  });

  test.each([
    null,
    [],
    "echo",
    { echo: -1 },
    { echo: 1.5 },
    { echo: "1" },
    { echo: 4294967296 },
    { "a-b": 1 },
  ])("%j is not read", (value) => {
    expect(runnerModules(value)).toBeNull();
  });

  test("serve a need when present at its minimum version or newer", () => {
    const needs = new Map([["echo", 2]]);
    for (const version of [2, 3])
      expect(unmetModule(needs, new Map([["echo", version]]))).toBeNull();
    expect(unmetModule(needs, new Map([["echo", 1]]))).toEqual({
      name: "echo",
      needed: 2,
      present: 1,
    });
    expect(unmetModule(needs, new Map([["Echo", 2]]))).toEqual({
      name: "echo",
      needed: 2,
      present: null,
    });
    expect(unmetModule(new Map(), new Map())).toBeNull();
  });

  test("report the first unmet need by name, and ignore modules nothing needs", () => {
    const needs = new Map([
      ["zip", 1],
      ["files", 2],
      ["echo", 1],
    ]);
    const all = new Map([
      ["audio", 9],
      ["echo", 1],
      ["files", 2],
      ["zip", 1],
    ]);
    expect(unmetModule(needs, all)).toBeNull();
    for (const name of needs.keys()) {
      const without = new Map(all);
      without.delete(name);
      expect(unmetModule(needs, without)?.name).toBe(name);
    }
    expect(unmetModule(needs, new Map([["files", 1]]))?.name).toBe("echo");
    // A plain object's members are not modules.
    expect(
      unmetModule(
        new Map([["constructor", 1]]),
        runnerModules({}) ?? new Map(),
      ),
    ).toEqual({ name: "constructor", needed: 1, present: null });
  });

  test("are named in messages by what the runner has", () => {
    expect(presentText({ name: "echo", needed: 2, present: null })).toBe(
      "no module echo",
    );
    expect(presentText({ name: "echo", needed: 2, present: 1 })).toBe("echo 1");
  });

  test("sort by name in byte order, capitals first", () => {
    expect(
      sortedModules(
        new Map([
          ["zip", 1],
          ["Zap", 2],
          ["echo", 3],
          ["a_b", 4],
          ["aB", 5],
        ]),
      ).map(([name]) => name),
    ).toEqual(["Zap", "aB", "a_b", "echo", "zip"]);
  });
});
