import { execFileSync, spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { PassThrough } from "node:stream";
import { runInNewContext } from "node:vm";
import { build, transformSync } from "esbuild";
import { describe, expect, test } from "vitest";
import {
  expectQuiet,
  labelled,
  typed,
} from "../../../examples/gallery/src/gallery.test-helper.js";
import { opsOf, texts } from "../../dekto/src/batch-ops.test-helper.js";
import { createRealm } from "../../dekto/src/realm.test-helper.js";
import { isAppId } from "../../dekto-cli/src/app-id.js";
import { bundleOptions } from "../../dekto-cli/src/bundler.js";
import { parseConfig } from "../../dekto-cli/src/config.js";
import {
  appNameProblem,
  isBundleVersion,
} from "../../dekto-cli/src/macos-bundle.js";
import { temporaryDirectory } from "../../dekto-cli/src/temporary-directory.test-helper.js";
import {
  appManifest,
  appNames,
  create,
  nameProblem,
  nextSteps,
  PNPM_SETTINGS,
  packageManager,
  TEMPLATE,
  terminalAsker,
  versionsOf,
} from "./create.mjs";

const PACKAGE = new URL("..", import.meta.url).pathname;
const ROOT = new URL("../../..", import.meta.url).pathname;
const readJson = (path: string) => JSON.parse(readFileSync(path, "utf8"));
const OWN = readJson(join(PACKAGE, "package.json"));
const VERSIONS = versionsOf(OWN);

/** What one run of the command printed and how it ended. */
interface Run {
  readonly code: number;
  readonly out: string;
  readonly err: string;
  readonly asked: readonly string[];
}

interface RunOptions {
  readonly cwd: string;
  readonly userAgent?: string;
  readonly platform?: string;
  readonly arch?: string;
  readonly template?: string;
  /** The answer to the question a terminal is asked; no terminal when absent. */
  readonly answer?: string | null;
}

async function run(args: readonly string[], options: RunOptions): Promise<Run> {
  const out: string[] = [];
  const err: string[] = [];
  const asked: string[] = [];
  const { answer } = options;
  const code = await create(args, {
    cwd: options.cwd,
    env:
      options.userAgent === undefined
        ? {}
        : { npm_config_user_agent: options.userAgent },
    platform: options.platform ?? "darwin",
    arch: options.arch ?? "arm64",
    template: options.template ?? TEMPLATE,
    ask:
      answer === undefined
        ? null
        : async (question) => {
            asked.push(question);
            return answer;
          },
    print: (text) => out.push(text),
    warn: (text) => err.push(text),
  });
  return { code, out: out.join("\n"), err: err.join("\n"), asked };
}

/** Every file under `directory`, relative to it, sorted. */
function filesUnder(directory: string): string[] {
  return readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) =>
      join(entry.parentPath, entry.name).slice(directory.length + 1),
    )
    .sort();
}

const MADE_FILES = [
  ".gitignore",
  "package.json",
  "src/index.tsx",
  "tsconfig.json",
];

describe("names", () => {
  test("the folder's name gives the package name, the title and a placeholder id", () => {
    expect(appNames("my-app")).toEqual({
      name: "my-app",
      title: "My App",
      appId: "com.example.my-app",
    });
    expect(appNames("notes")).toEqual({
      name: "notes",
      title: "Notes",
      appId: "com.example.notes",
    });
    expect(appNames("2048").title).toBe("2048");
    expect(appNames("a--b-c").title).toBe("A B C");
  });

  const CANDIDATES = [
    "my-app",
    "a",
    "0",
    "2048",
    "a--b",
    "x".repeat(63),
    "x".repeat(64),
    "-a",
    "a-",
    "My-App",
    "my_app",
    "my.app",
    "my app",
    "café",
    "",
    ".",
    "..",
  ];

  test("a name is accepted exactly when dekto-cli accepts the app id it gives", () => {
    for (const name of CANDIDATES) {
      // One label: a name with a dot would give the id a label more.
      const id = `com.example.${name}`;
      expect([name, nameProblem(name) === null]).toEqual([
        name,
        isAppId(id) && id.split(".").length === 3,
      ]);
    }
  });

  test("every accepted name makes a package.json whose dekto settings dekto-cli accepts", () => {
    for (const name of CANDIDATES.filter(
      (name) => nameProblem(name) === null,
    )) {
      const manifest = appManifest(appNames(name), VERSIONS);
      const config = parseConfig(manifest.dekto);
      expect(config.appId).toBe(`com.example.${name}`);
      expect(appNameProblem(config.title ?? "")).toBeNull();
      expect(isBundleVersion(manifest.version)).toBe(true);
    }
  });

  test("a refused name says why and what a name may be", () => {
    expect(nameProblem("My App")).toBe(
      '"My App" cannot name an app; a folder\'s name must be lowercase letters, digits and hyphens, starting and ending with a letter or digit, at most 63 characters, such as my-app',
    );
  });
});

describe("versions", () => {
  test("the made app depends on this release and on what the repository tests dekto with", () => {
    const dekto = readJson(join(ROOT, "packages/dekto/package.json"));
    const cli = readJson(join(ROOT, "packages/dekto-cli/package.json"));
    const root = readJson(join(ROOT, "package.json"));
    expect(VERSIONS).toEqual({
      dekto: dekto.version,
      react: dekto.dependencies.react,
      typesReact: dekto.devDependencies["@types/react"],
      typescript: root.devDependencies.typescript,
    });
    expect(cli.version).toBe(dekto.version);
  });

  test("a version that is not exact is refused", () => {
    expect(() =>
      versionsOf({
        ...OWN,
        devDependencies: { ...OWN.devDependencies, react: "^19.3.1" },
      }),
    ).toThrow(
      'create-dekto\'s package.json gives react as "^19.3.1", not an exact version',
    );
  });
});

describe("making an app", () => {
  test("in a new folder: the template, a .gitignore and a package.json, and the next steps", async () => {
    const cwd = temporaryDirectory();
    const result = await run(["my-app"], { cwd });
    expect(result).toEqual({
      code: 0,
      out: [
        "Made My App in my-app.",
        "",
        'Its app id, com.example.my-app, is a placeholder: change "dekto".app in package.json to a reverse-DNS name of your own before you ship it.',
        "",
        "Next:",
        "  cd my-app",
        "  npm install",
        "  npm run dev",
        "",
        "Dekto needs Node 24 or newer and a Mac with Apple silicon.",
      ].join("\n"),
      err: "",
      asked: [],
    });
    const app = join(cwd, "my-app");
    expect(filesUnder(app)).toEqual(MADE_FILES);
    expect(readFileSync(join(app, ".gitignore"))).toEqual(
      readFileSync(join(TEMPLATE, "gitignore")),
    );
    expect(readFileSync(join(app, "src/index.tsx"))).toEqual(
      readFileSync(join(TEMPLATE, "src/index.tsx")),
    );
    expect(readJson(join(app, "package.json"))).toEqual({
      name: "my-app",
      version: "0.1.0",
      private: true,
      type: "module",
      dekto: {
        title: "My App",
        app: "com.example.my-app",
        width: 440,
        height: 470,
        minWidth: 360,
        minHeight: 380,
        titlebar: "transparent:40",
      },
      scripts: {
        dev: "dekto dev",
        "build:app": "dekto package",
        typecheck: "tsc --noEmit",
      },
      dependencies: { "@dekto/core": VERSIONS.dekto, react: VERSIONS.react },
      devDependencies: {
        "@types/react": VERSIONS.typesReact,
        "dekto-cli": VERSIONS.dekto,
        typescript: VERSIONS.typescript,
      },
    });
  });

  test('in "." and in an empty folder, and in a new folder under new folders', async () => {
    const cwd = temporaryDirectory();
    mkdirSync(join(cwd, "here"));
    const here = await run(["."], { cwd: join(cwd, "here") });
    expect(here.code).toBe(0);
    expect(here.out).toMatch(/^Made Here in this folder\.\n/);
    expect(here.out).not.toContain("cd ");
    expect(filesUnder(join(cwd, "here"))).toEqual(MADE_FILES);
    mkdirSync(join(cwd, "empty"));
    expect((await run(["empty"], { cwd })).code).toBe(0);
    expect(filesUnder(join(cwd, "empty"))).toEqual(MADE_FILES);
    const deep = await run(["some folder/apps/notes"], { cwd });
    expect(deep.code).toBe(0);
    expect(deep.out).toContain("  cd 'some folder/apps/notes'\n");
    expect(filesUnder(join(cwd, "some folder/apps/notes"))).toEqual(MADE_FILES);
  });

  test("without a folder, a terminal is asked once", async () => {
    const cwd = temporaryDirectory();
    const result = await run([], { cwd, answer: " notes " });
    expect(result.code).toBe(0);
    expect(result.asked).toEqual(["Folder of the new app, such as my-app: "]);
    expect(filesUnder(join(cwd, "notes"))).toEqual(MADE_FILES);
    for (const answer of ["", null]) {
      const none = await run([], { cwd, answer });
      expect([none.code, none.err, none.asked.length]).toEqual([
        1,
        "create-dekto: no folder was given",
        1,
      ]);
    }
  });

  test("the next steps are in the words of the package manager that ran it", async () => {
    expect(packageManager(undefined)).toBe("npm");
    expect(packageManager("npm/11.6.2 node/v24.11.1 darwin arm64")).toBe("npm");
    expect(
      packageManager("pnpm/10.33.0 npm/? node/v24.11.1 darwin arm64"),
    ).toBe("pnpm");
    expect(
      packageManager("yarn/1.22.22 npm/? node/v24.11.1 darwin arm64"),
    ).toBe("yarn");
    expect(packageManager("bun/1.3.0 npm/? node/v24.11.1 darwin arm64")).toBe(
      "bun",
    );
    expect(packageManager("cnpm/9.0.0 node/v24.11.1")).toBe("npm");
    expect(nextSteps("pnpm", "my-app")).toEqual([
      "cd my-app",
      "pnpm install",
      "pnpm dev",
    ]);
    expect(nextSteps("yarn", "")).toEqual(["yarn", "yarn dev"]);
    expect(nextSteps("bun", "it's")).toEqual([
      "cd 'it'\\''s'",
      "bun install",
      "bun run dev",
    ]);
    const cwd = temporaryDirectory();
    const result = await run(["my-app"], {
      cwd,
      userAgent: "pnpm/10.33.0 npm/? node/v24.11.1 darwin arm64",
    });
    expect(result.out).toContain("  cd my-app\n  pnpm install\n  pnpm dev\n");
  });

  test("only pnpm gets its settings file, which refuses esbuild's install script", async () => {
    for (const [userAgent, extra] of [
      ["pnpm/12.30.1 npm/? node/v24.11.1 darwin arm64", [PNPM_SETTINGS.path]],
      ["npm/11.6.2 node/v24.11.1 darwin arm64", []],
      ["yarn/1.22.22 npm/? node/v24.11.1 darwin arm64", []],
    ] as const) {
      const cwd = temporaryDirectory();
      await run(["my-app"], { cwd, userAgent });
      expect(filesUnder(join(cwd, "my-app"))).toEqual(
        [...MADE_FILES, ...extra].sort(),
      );
    }
    expect(PNPM_SETTINGS.bytes).toContain("allowBuilds:\n  esbuild: false\n");
  });

  test("elsewhere than a Mac with Apple silicon it warns, and still makes the app", async () => {
    for (const [platform, arch] of [
      ["linux", "x64"],
      ["darwin", "x64"],
      ["win32", "arm64"],
    ] as const) {
      const cwd = temporaryDirectory();
      const result = await run(["my-app"], { cwd, platform, arch });
      expect([result.code, result.err]).toEqual([
        0,
        `create-dekto: warning: this is ${platform} on ${arch}, so the app is made but will not start here; Dekto runs only on a Mac with Apple silicon.`,
      ]);
      expect(filesUnder(join(cwd, "my-app"))).toEqual(MADE_FILES);
    }
  });
});

describe("the question at a terminal", () => {
  /** Asks at a terminal whose person types `keys`; the answer and what was shown. */
  async function answered(keys: string) {
    const input = new PassThrough();
    const output = Object.assign(new PassThrough(), { isTTY: true });
    let shown = "";
    output.setEncoding("utf8").on("data", (text: string) => {
      shown += text;
    });
    const answer = terminalAsker(input, output)("Folder: ");
    input.write(keys);
    return { answer: await answer, endsLine: shown.endsWith("\n") };
  }

  test("gives what was typed, and nothing after Ctrl+D or Ctrl+C", async () => {
    expect(await answered("notes\r")).toEqual({
      answer: "notes",
      endsLine: true,
    });
    expect(await answered("\x04")).toEqual({ answer: null, endsLine: true });
    expect(await answered("no\x03")).toEqual({ answer: null, endsLine: true });
  });
});

describe("refusals write nothing", () => {
  test("--help and --version", async () => {
    const cwd = temporaryDirectory();
    const help = await run(["--help", "my-app"], { cwd });
    expect([help.code, help.err]).toEqual([0, ""]);
    expect(help.out).toMatch(/^Usage: create-dekto \[folder\]\n/);
    expect(await run(["-v"], { cwd })).toEqual({
      code: 0,
      out: OWN.version,
      err: "",
      asked: [],
    });
    expect(readdirSync(cwd)).toEqual([]);
  });

  test("an unknown option, two folders, no folder without a terminal", async () => {
    const cwd = temporaryDirectory();
    const cases = [
      [["--yes", "my-app"], "create-dekto: --yes is not an option"],
      [["a", "b"], "create-dekto: one folder, not 2: a b"],
      [[], "create-dekto: name the folder of the new app, such as my-app"],
    ] as const;
    for (const [args, reason] of cases) {
      const result = await run(args, { cwd });
      expect(result.code).toBe(1);
      expect(result.err).toMatch(/^Usage: create-dekto \[folder\]\n/);
      expect(result.err.split("\n").at(-1)).toBe(reason);
    }
    expect((await run(["--", "-x"], { cwd })).err).toBe(
      'create-dekto: "-x" cannot name an app; a folder\'s name must be lowercase letters, digits and hyphens, starting and ending with a letter or digit, at most 63 characters, such as my-app',
    );
    expect(readdirSync(cwd)).toEqual([]);
  });

  test("a folder that is not empty, a file, a name dekto-cli refuses", async () => {
    const cwd = temporaryDirectory();
    mkdirSync(join(cwd, "full"));
    writeFileSync(join(cwd, "full/.DS_Store"), "");
    writeFileSync(join(cwd, "file"), "text");
    const cases = [
      [
        "full",
        "create-dekto: full is not empty; create-dekto writes only into a new or empty folder",
      ],
      ["file", "create-dekto: file is a file, not a folder"],
      [
        "My App",
        'create-dekto: "My App" cannot name an app; a folder\'s name must be lowercase letters, digits and hyphens, starting and ending with a letter or digit, at most 63 characters, such as my-app',
      ],
    ] as const;
    for (const [folder, reason] of cases)
      expect(await run([folder], { cwd })).toEqual({
        code: 1,
        out: "",
        err: reason,
        asked: [],
      });
    expect(filesUnder(cwd)).toEqual(["file", "full/.DS_Store"]);
  });

  test("a failure half way leaves nothing behind, new folders and their parents included", async () => {
    // A template that names .gitignore twice: the second write fails after others were made.
    const template = join(temporaryDirectory(), "template");
    cpSync(TEMPLATE, template, { recursive: true });
    writeFileSync(join(template, ".gitignore"), "twice\n");
    const cwd = temporaryDirectory();
    const fresh = await run(["new/my-app"], { cwd, template });
    expect(fresh.code).toBe(1);
    expect(fresh.err).toMatch(
      /^create-dekto: the app could not be written \(EEXIST: .*\.gitignore'\); nothing was kept$/,
    );
    expect(readdirSync(cwd)).toEqual([]);
    mkdirSync(join(cwd, "my-app"));
    expect((await run(["my-app"], { cwd, template })).code).toBe(1);
    expect(readdirSync(cwd)).toEqual(["my-app"]);
    expect(readdirSync(join(cwd, "my-app"))).toEqual([]);
  });
});

describe("the entry file", () => {
  const BIN = join(PACKAGE, "bin/create-dekto.cjs");
  const source = readFileSync(BIN, "utf8");

  test("is ES5, so that an old Node parses it and prints why it stops", () => {
    const es5 = transformSync(source, { loader: "js", target: "es5" }).code;
    expect(es5).toBe(transformSync(source, { loader: "js" }).code);
    // esbuild prints a comma after a call's last argument away at every target, and Node
    // parses one only from version 8.
    expect(source).not.toMatch(/,\s*\)/);
  });

  test("on Node 23 says Node 24 is needed and loads nothing", () => {
    const written: string[] = [];
    const process = {
      versions: { node: "23.11.0" },
      exitCode: undefined,
      stderr: { write: (text: string) => written.push(text) },
    };
    const required: string[] = [];
    runInNewContext(source.replace(/^#!.*\n/, ""), {
      process,
      require: (path: string) => required.push(path),
    });
    expect([written, process.exitCode, required]).toEqual([
      [
        "create-dekto: Dekto needs Node 24 or newer, and this is Node 23.11.0. Install Node 24 and run the command again.\n",
      ],
      1,
      [],
    ]);
  });

  test("on this Node without a terminal and a folder prints how to use it", () => {
    const { status, stdout, stderr } = spawnSync(process.execPath, [BIN], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    });
    expect([status, stdout]).toEqual([1, ""]);
    expect(stderr).toMatch(
      /^Usage: create-dekto \[folder\]\n[\s\S]*\ncreate-dekto: name the folder of the new app, such as my-app\n$/,
    );
  });

  test("on this Node runs the command", () => {
    expect(
      execFileSync(process.execPath, [BIN, "--version"], {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "pipe"],
      }),
    ).toBe(`${OWN.version}\n`);
  });
});

describe("the template", () => {
  /** The template's app after its first render, as `dekto dev` bundles it. */
  async function started() {
    const { outputFiles } = await build({
      ...bundleOptions({
        entry: join(TEMPLATE, "src/index.tsx"),
        outfile: join(temporaryDirectory(), "app.js"),
        production: false,
        write: false,
      }),
      sourcemap: false,
      logLevel: "silent",
    });
    const code = outputFiles?.find(({ path }) => path.endsWith(".js"))?.text;
    return createRealm(code ?? "", {
      environmentService: true,
      settle: true,
    });
  }

  test("renders its first frame without an error or a warning", async () => {
    const realm = await started();
    expectQuiet(realm);
    expect(realm.warnings).toEqual([]);
    expect(texts(realm.batches[0])).toEqual(
      expect.arrayContaining([
        "Welcome to Dekto",
        "Change something in src/index.tsx and save",
      ]),
    );
  });

  test("a task added with the button scrolls into view, and the field has the focus again", async () => {
    const realm = await started();
    const mount = realm.batches[0];
    const created = opsOf(mount, "create");
    const field = created.find(({ kind }) => kind.text_input)?.id;
    const list = created.find(({ kind }) => kind.view?.scroll)?.id;
    if (field === undefined || list === undefined)
      throw new Error("Missing the field or the list");
    realm.event(typed(field, "Buy milk", 1));
    const before = realm.batches.length;
    realm.event({
      node: labelled(mount, "Add"),
      kind: "press",
      priority: "discrete",
    });
    const added = realm.batches.slice(before).flatMap(({ ops }) => ops);
    expect(texts(realm.batches[before])).toContain("Buy milk");
    expect(added).toContainEqual({ op: "focus", id: field, focused: true });
    expect(added).toContainEqual(
      expect.objectContaining({ op: "scroll_list", id: list }),
    );
    expectQuiet(realm);
  });

  test("names no file that a published package would lose", () => {
    expect(existsSync(join(TEMPLATE, ".gitignore"))).toBe(false);
    expect(existsSync(join(TEMPLATE, "package.json"))).toBe(false);
  });
});
