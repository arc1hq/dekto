import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import {
  afterAll,
  beforeAll,
  describe,
  expect,
  onTestFinished,
  test,
} from "vitest";
import { ConfigError, DEFAULT_MODULE_TYPES } from "./config.js";
import { type InstalledCli, installCli } from "./dev-run.test-helper.js";
import { writeFakeRunner } from "./fake-runner.test-helper.js";
import {
  GENERATED_LINE,
  MAX_MODULE_TYPES_BYTES,
  readModuleTypes,
} from "./module-types.js";
import {
  generateModuleTypes,
  ModuleTypesFileError,
  type ModuleTypesOutcome,
  moduleTypesLine,
  moduleTypesPath,
  requireNative,
} from "./module-types-file.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

/** What a runner whose modules are those of fixtures/module-types prints, byte for byte. */
const EXAMPLE = readFileSync(
  new URL("../../../fixtures/module-types/example.json", import.meta.url),
);

/** The declaration file rendered from `EXAMPLE`. */
const GOLDEN = readFileSync(
  new URL(
    "../../../fixtures/module-types/example.d.ts.golden",
    import.meta.url,
  ),
  "utf8",
);

/** The example's modules, in the runner's order. */
const EXAMPLE_MODULES = new Map([
  ["files", 2],
  ["settings", 1],
  ["legacy", 3],
]);

/** A modules list the example's runner serves. */
const NEEDS = new Map([["files", 2]]);

/** An app directory, with the declaration file's default path in it. */
function app(): { readonly app: string; readonly path: string } {
  const directory = realpathSync(temporaryDirectory());
  return { app: directory, path: join(directory, DEFAULT_MODULE_TYPES) };
}

/** The fake runner, printing `output` for `--module-types`; without it, an older runner. */
function fakeRunner(output?: Uint8Array | string): string {
  const directory = temporaryDirectory();
  if (output === undefined) return writeFakeRunner(directory);
  const file = join(directory, "module-types.json");
  writeFileSync(file, output);
  return writeFakeRunner(directory, file);
}

/** A runner that is the shell `script`. */
function scriptRunner(script: string): string {
  const path = join(temporaryDirectory(), "runner");
  writeFileSync(path, `#!/bin/sh\n${script}\n`);
  chmodSync(path, 0o755);
  return path;
}

/** Writes `text` at `path`, making its directory. */
function place(path: string, text: string): void {
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, text);
}

const generate = (
  path: string,
  runner: string,
  { check = false, needs = NEEDS } = {},
): ModuleTypesOutcome => generateModuleTypes({ path, needs, runner, check });

describe("generateModuleTypes", () => {
  test("writes the rendered types where there is no file, making its directory", () => {
    const { path } = app();
    expect(generate(path, fakeRunner(EXAMPLE))).toEqual({
      type: "written",
      path,
      modules: EXAMPLE_MODULES,
    });
    expect(readFileSync(path, "utf8")).toBe(GOLDEN);
    // Nothing but the file is left beside it.
    expect(readdirSync(join(path, ".."))).toEqual(["native-modules.d.ts"]);
  });

  test("leaves a file whose header states these types as it is, however its body reads", () => {
    const { path } = app();
    const reformatted = `${GOLDEN}\n// A formatter's change.\n`;
    for (const text of [reformatted, GOLDEN.replaceAll("\n", "\r\n")]) {
      place(path, text);
      expect(generate(path, fakeRunner(EXAMPLE))).toEqual({
        type: "fresh",
        path,
        modules: EXAMPLE_MODULES,
      });
      expect(readFileSync(path, "utf8")).toBe(text);
    }
  });

  test.each([
    ["another hash", `sha256:${"0".repeat(64)}`, "// dekto-module-types 1 "],
    ["another renderer", null, "// dekto-module-types 2 "],
  ])("rewrites a generated file with %s", (_, hash, tag) => {
    const { path } = app();
    const { hash: current } = readModuleTypes(EXAMPLE);
    const stale = GOLDEN.replace(current, hash ?? current).replace(
      "// dekto-module-types 1 ",
      tag,
    );
    expect(stale).not.toBe(GOLDEN);
    place(path, stale);
    expect(generate(path, fakeRunner(EXAMPLE)).type).toBe("written");
    expect(readFileSync(path, "utf8")).toBe(GOLDEN);
  });

  test("overwrites a file that starts with the generated line but has no header", () => {
    const { path } = app();
    place(path, `${GENERATED_LINE}\n// edited by hand\n`);
    expect(generate(path, fakeRunner(EXAMPLE)).type).toBe("written");
    expect(readFileSync(path, "utf8")).toBe(GOLDEN);
  });

  test("never replaces a file that does not start with the generated line", () => {
    const { path } = app();
    const own = 'declare module "@dekto/core" {}\nexport {};\n';
    place(path, own);
    for (const check of [false, true])
      expect(() => generate(path, fakeRunner(EXAMPLE), { check })).toThrow(
        new ModuleTypesFileError(
          `${path} does not start with the line dekto writes, so it may be your own file and is left as it is; move it, or name another file in package.json "dekto".native.types`,
        ),
      );
    expect(readFileSync(path, "utf8")).toBe(own);
  });

  test.each([
    [
      "greeting 1",
      new Map([["greeting", 1]]),
      'has no module greeting, but package.json "dekto".native needs greeting 1 or newer',
    ],
    [
      "files 3",
      new Map([["files", 3]]),
      'has files 2, but package.json "dekto".native needs files 3 or newer',
    ],
  ])(
    "writes nothing for a runner that does not serve %s",
    (_, needs, message) => {
      const { path } = app();
      const runner = fakeRunner(EXAMPLE);
      expect(() => generate(path, runner, { needs })).toThrow(
        `the runner ${runner} ${message}`,
      );
      expect(existsSync(path)).toBe(false);
      // Not over a stale file either.
      const stale = `${GENERATED_LINE}\n`;
      place(path, stale);
      expect(() => generate(path, runner, { needs })).toThrow(
        `; ${path} is unchanged`,
      );
      expect(readFileSync(path, "utf8")).toBe(stale);
    },
  );

  test("a runner older than the flag is an outcome, and writes nothing", () => {
    const { path } = app();
    const runner = fakeRunner();
    expect(generate(path, runner)).toEqual({
      type: "unsupported",
      path,
      runner,
    });
    expect(existsSync(path)).toBe(false);
  });

  test("an empty output is a runner that printed no types, not a JSON error", () => {
    const { path } = app();
    const runner = fakeRunner("");
    expect(() => generate(path, runner)).toThrow(
      new ModuleTypesFileError(
        `the runner ${runner} printed no module types (--module-types wrote nothing and exited 0); ${path} is unchanged`,
      ),
    );
    expect(existsSync(path)).toBe(false);
  });

  test.each([
    ["not JSON", "{", "the output is not JSON"],
    ["another format", '{"format":2,"modules":[]}', "format: not 1"],
  ])("refuses output that is %s, naming why", (_, output, reason) => {
    const { path } = app();
    const runner = fakeRunner(output);
    expect(() => generate(path, runner)).toThrow(
      `the runner ${runner} printed module types this dekto-cli refuses: ${reason}`,
    );
    expect(existsSync(path)).toBe(false);
  });

  test("names what a failed runner wrote to stderr, or how it ended", () => {
    const { path } = app();
    const failing = scriptRunner(
      "echo '[fatal] could not write the module types: gone' >&2\nexit 1",
    );
    expect(() => generate(path, failing)).toThrow(
      new ModuleTypesFileError(
        `the runner ${failing} --module-types failed ([fatal] could not write the module types: gone); ${path} is unchanged`,
      ),
    );
    const quiet = scriptRunner("exit 3");
    expect(() => generate(path, quiet)).toThrow(
      `the runner ${quiet} --module-types failed (exited with 3)`,
    );
    const killed = scriptRunner("kill -KILL $$");
    expect(() => generate(path, killed)).toThrow(
      `the runner ${killed} --module-types failed (was stopped by SIGKILL)`,
    );
    expect(existsSync(path)).toBe(false);
  });

  test(`reads at most ${MAX_MODULE_TYPES_BYTES} bytes`, () => {
    const { path } = app();
    const runner = scriptRunner(
      `head -c ${MAX_MODULE_TYPES_BYTES + 1} /dev/zero`,
    );
    expect(() => generate(path, runner)).toThrow(
      `the runner ${runner} --module-types wrote more than ${MAX_MODULE_TYPES_BYTES} bytes, the most this dekto-cli reads; ${path} is unchanged`,
    );
    expect(existsSync(path)).toBe(false);
  });

  test(`reads output of exactly ${MAX_MODULE_TYPES_BYTES} bytes`, () => {
    const { path } = app();
    const document = '{"format":1,"modules":[]}';
    // JSON may end in white space, so this is a document of the largest size read.
    const output = document.padEnd(MAX_MODULE_TYPES_BYTES, " ");
    expect(
      generate(path, fakeRunner(output), { needs: new Map() }),
    ).toMatchObject({ type: "written", modules: new Map() });
  });

  test("a file that cannot be written is left as it was", () => {
    const { path } = app();
    const stale = `${GENERATED_LINE}\n`;
    place(path, stale);
    const directory = join(path, "..");
    chmodSync(directory, 0o555);
    onTestFinished(() => chmodSync(directory, 0o755));
    expect(() => generate(path, fakeRunner(EXAMPLE))).toThrow(
      `cannot write ${path} (EACCES: permission denied, open '${directory}/.native-modules.d.ts.${process.pid}.tmp'); it is unchanged`,
    );
    expect(readFileSync(path, "utf8")).toBe(stale);
    expect(readdirSync(directory)).toEqual(["native-modules.d.ts"]);
  });

  test("a runner that cannot start is named", () => {
    const { path } = app();
    const runner = join(temporaryDirectory(), "runner");
    writeFileSync(runner, "#!/bin/sh\n");
    expect(() => generate(path, runner)).toThrow(
      `cannot run the runner ${runner} --module-types (spawnSync ${runner} EACCES)`,
    );
  });

  test("a directory where the file goes is an error, not a file to replace", () => {
    const { path } = app();
    mkdirSync(path, { recursive: true });
    expect(() => generate(path, fakeRunner(EXAMPLE))).toThrow(
      `cannot read ${path} (EISDIR: illegal operation on a directory, read); it is unchanged`,
    );
  });

  describe("with check", () => {
    test("says a missing file is missing and writes nothing", () => {
      const { path } = app();
      expect(generate(path, fakeRunner(EXAMPLE), { check: true })).toEqual({
        type: "missing",
        path,
      });
      expect(existsSync(join(path, ".."))).toBe(false);
    });

    test("says a stale file is stale and leaves it", () => {
      const { path } = app();
      const stale = `${GENERATED_LINE}\n`;
      place(path, stale);
      expect(generate(path, fakeRunner(EXAMPLE), { check: true })).toEqual({
        type: "stale",
        path,
      });
      expect(readFileSync(path, "utf8")).toBe(stale);
    });

    test("passes a fresh file", () => {
      const { path } = app();
      place(path, GOLDEN);
      expect(generate(path, fakeRunner(EXAMPLE), { check: true }).type).toBe(
        "fresh",
      );
    });
  });
});

describe("moduleTypesPath", () => {
  const native = { crate: "native", modules: new Map() };

  test("is src/native-modules.d.ts in the app, or the file the app names", () => {
    const { app: directory, path } = app();
    expect(moduleTypesPath(directory, native)).toBe(path);
    expect(
      moduleTypesPath(directory, { ...native, types: "types/native.d.ts" }),
    ).toBe(join(directory, "types/native.d.ts"));
  });

  test("refuses a file outside the app, through a link too", () => {
    const { app: directory } = app();
    const outside = realpathSync(temporaryDirectory());
    symlinkSync(outside, join(directory, "elsewhere"));
    for (const types of ["../native.d.ts", "elsewhere/native.d.ts"])
      expect(() => moduleTypesPath(directory, { ...native, types })).toThrow(
        ConfigError,
      );
    expect(() =>
      moduleTypesPath(directory, { ...native, types: "../native.d.ts" }),
    ).toThrow(
      `package.json "dekto".native.types (../native.d.ts) resolves to ${join(directory, "../native.d.ts")}, outside the app ${directory}; it must be inside the app`,
    );
  });
});

test("requireNative needs a runner crate", () => {
  const native = { crate: "native", modules: new Map() };
  expect(requireNative({ native })).toBe(native);
  expect(() => requireNative({})).toThrow(
    new ConfigError(
      'package.json has no "dekto".native, so the app has no runner of its own to ask for module types; run dekto native init to make one',
    ),
  );
});

test("moduleTypesLine says what happened, relative to the working directory", () => {
  const cwd = "/app";
  const path = "/app/src/native-modules.d.ts";
  const lines = (
    [
      { type: "written", path, modules: EXAMPLE_MODULES },
      { type: "fresh", path, modules: new Map() },
      { type: "missing", path },
      { type: "stale", path },
      { type: "unsupported", path, runner: "/bin/runner\u001b[2J" },
    ] as const
  ).map((outcome) => moduleTypesLine(cwd, outcome));
  expect(lines).toEqual([
    {
      failed: false,
      text: "Wrote src/native-modules.d.ts with the types of the runner's modules: files 2, settings 1, legacy 3.",
    },
    {
      failed: false,
      text: "src/native-modules.d.ts already holds the types of the runner's modules: it has none.",
    },
    {
      failed: true,
      text: "src/native-modules.d.ts does not exist; run dekto native types to write it.",
    },
    {
      failed: true,
      text: "src/native-modules.d.ts does not hold the runner's module types; run dekto native types to write it again.",
    },
    {
      failed: true,
      text: "The runner /bin/runner[2J does not report module types (it is older than this dekto-cli); src/native-modules.d.ts is unchanged.",
    },
  ]);
});

describe("dekto native types", () => {
  let cli: InstalledCli;

  beforeAll(async () => {
    cli = await installCli();
  });

  afterAll(() => cli.remove());

  /** An app with `"dekto"` as its configuration. */
  function nativeApp(
    dekto: object = { native: { crate: "native", modules: { files: 1 } } },
  ) {
    const { app: directory, path } = app();
    writeFileSync(join(directory, "package.json"), JSON.stringify({ dekto }));
    return { app: directory, path };
  }

  function dekto(cwd: string, args: readonly string[]) {
    const { DEKTO_RUNNER: _inherited, ...environment } = process.env;
    const { status, stdout, stderr } = spawnSync(
      process.execPath,
      [cli.bin, "native", "types", ...args],
      { cwd, encoding: "utf8", env: environment },
    );
    return { status, stdout, stderr };
  }

  test("writes the file, then --check passes it and fails a stale one", () => {
    const { app: directory, path } = nativeApp();
    const runner = fakeRunner(EXAMPLE);
    expect(dekto(directory, ["--runner", runner])).toEqual({
      status: 0,
      stdout:
        "Wrote src/native-modules.d.ts with the types of the runner's modules: files 2, settings 1, legacy 3.\n",
      stderr: "",
    });
    expect(readFileSync(path, "utf8")).toBe(GOLDEN);
    expect(dekto(directory, ["--check", "--runner", runner])).toEqual({
      status: 0,
      stdout:
        "src/native-modules.d.ts already holds the types of the runner's modules: files 2, settings 1, legacy 3.\n",
      stderr: "",
    });
    const stale = `${GENERATED_LINE}\n`;
    writeFileSync(path, stale);
    expect(dekto(directory, ["--check", "--runner", runner])).toEqual({
      status: 1,
      stdout: "",
      stderr:
        "dekto: src/native-modules.d.ts does not hold the runner's module types; run dekto native types to write it again.\n",
    });
    expect(readFileSync(path, "utf8")).toBe(stale);
  });

  test("an older runner fails the command and leaves the file", () => {
    const { app: directory, path } = nativeApp();
    const runner = fakeRunner();
    expect(dekto(directory, ["--runner", runner])).toEqual({
      status: 1,
      stdout: "",
      stderr: `dekto: The runner ${runner} does not report module types (it is older than this dekto-cli); src/native-modules.d.ts is unchanged.\n`,
    });
    expect(existsSync(path)).toBe(false);
  });

  test("a refusal is one line", () => {
    const { app: directory, path } = nativeApp();
    const runner = fakeRunner("");
    expect(dekto(directory, ["--runner", runner])).toEqual({
      status: 1,
      stdout: "",
      stderr: `dekto: the runner ${runner} printed no module types (--module-types wrote nothing and exited 0); ${path} is unchanged\n`,
    });
  });

  test('needs "dekto".native, and names the file it is configured with', () => {
    const plain = nativeApp({});
    expect(dekto(plain.app, ["--runner", fakeRunner(EXAMPLE)])).toEqual({
      status: 1,
      stdout: "",
      stderr:
        'dekto: package.json has no "dekto".native, so the app has no runner of its own to ask for module types; run dekto native init to make one\n',
    });
    const named = nativeApp({
      native: { crate: "native", modules: {}, types: "types/native.d.ts" },
    });
    expect(
      dekto(named.app, ["--runner", fakeRunner(EXAMPLE)]).stdout,
    ).toContain("Wrote types/native.d.ts with");
    expect(readFileSync(join(named.app, "types/native.d.ts"), "utf8")).toBe(
      GOLDEN,
    );
  });
});
