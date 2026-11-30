import { spawnSync } from "node:child_process";
import {
  cpSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import { BUILD_HELP, HELP, NOTARIZE_HELP, PACKAGE_HELP } from "./arguments.js";
import {
  type InstalledCli,
  installCli,
  tansyFiles,
} from "./dev-run.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

// The installed executable, up to the point where it would start a runner.

let cli: InstalledCli;

beforeAll(async () => {
  cli = await installCli();
});

afterAll(() => cli.remove());

function tansy(
  args: readonly string[],
  options: {
    cwd?: string;
    bin?: string;
    runner?: string;
    nodePath?: string;
  } = {},
) {
  const { TANSY_RUNNER: _inherited, ...environment } = process.env;
  const { status, stdout, stderr } = spawnSync(
    process.execPath,
    [options.bin ?? cli.bin, ...args],
    {
      cwd: options.cwd ?? temporaryDirectory(),
      encoding: "utf8",
      env: {
        ...environment,
        NODE_PATH: options.nodePath ?? "",
        ...(options.runner === undefined
          ? {}
          : { TANSY_RUNNER: options.runner }),
      },
    },
  );
  return { status, stdout, stderr };
}

test("--help prints the usage and succeeds", () => {
  expect(tansy(["--help"])).toEqual({
    status: 0,
    stdout: `${HELP}\n`,
    stderr: "",
  });
});

test("a wrong command line exits with 2 and points at the help", () => {
  expect(tansy(["serve"])).toEqual({
    status: 2,
    stdout: "",
    stderr: "tansy: unknown command serve\nRun tansy --help for usage.\n",
  });
});

test.each([
  [{}, "no package.json in"],
  [{ "package.json": '{"tansy":{"width":0}}' }, '"tansy".width must be'],
  [{ "package.json": "{}" }, "src/index.tsx is not a file"],
  [{ "package.json": "{}", "src/index.tsx": "" }, "pass --runner <path>"],
])("%j cannot run, and the one line says why", (files, message) => {
  const cwd = temporaryDirectory();
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(cwd, path)), { recursive: true });
    writeFileSync(join(cwd, path), text);
  }
  const { status, stderr } = tansy(["dev"], { cwd });
  expect(status).toBe(1);
  expect(stderr).toMatch(/^tansy: [^\n]+\n$/);
  expect(stderr).toContain(message);
});

test("an argument or a path cannot drive the terminal", () => {
  expect(tansy(["\u001b[2Jserve\r"])).toEqual({
    status: 2,
    stdout: "",
    stderr: "tansy: unknown command [2Jserve\nRun tansy --help for usage.\n",
  });
  const cwd = temporaryDirectory();
  writeFileSync(join(cwd, "package.json"), "{}");
  const { stderr } = tansy(["dev", "\u001b[2Japp.tsx"], { cwd });
  expect(stderr).toMatch(/\[2Japp\.tsx is not a file/);
  expect(stderr).not.toMatch(/(?!\n)\p{Cc}/u);
});

test("TANSY_RUNNER names the runner", () => {
  const cwd = temporaryDirectory();
  writeFileSync(join(cwd, "package.json"), "{}");
  writeFileSync(join(cwd, "app.tsx"), "");
  const { status, stderr } = tansy(["dev", "app.tsx"], {
    cwd,
    runner: "./none",
  });
  expect(status).toBe(1);
  expect(stderr).toContain("TANSY_RUNNER names");
});

test("only the CLI's own installation provides its runner", () => {
  // NODE_PATH, which pnpm's shims set, can name another installation's packages.
  const elsewhere = temporaryDirectory();
  const platform = `${process.platform}-${process.arch}`;
  const name = `tansy-runner-${platform}`;
  mkdirSync(join(elsewhere, name));
  writeFileSync(join(elsewhere, name, "package.json"), `{"name":"${name}"}`);
  const cwd = temporaryDirectory();
  writeFileSync(join(cwd, "package.json"), "{}");
  writeFileSync(join(cwd, "app.tsx"), "");
  const { status, stderr } = tansy(["dev", "app.tsx"], {
    cwd,
    nodePath: elsewhere,
  });
  expect(status).toBe(1);
  // The second on a platform that has no runner at all.
  expect([
    `tansy: no runner found: ${name} is not installed`,
    `tansy: there is no runner for ${platform}`,
  ]).toContain(stderr.split(/[,;]/)[0]);
});

test("a tansy that does not state its versions stops the command", () => {
  const cwd = temporaryDirectory();
  mkdirSync(join(cwd, "node_modules/tansy"), { recursive: true });
  for (const [path, text] of [
    ["package.json", "{}"],
    ["app.tsx", ""],
    ["node_modules/tansy/package.json", '{"main":"index.js"}'],
    ["node_modules/tansy/index.js", ""],
  ] as const)
    writeFileSync(join(cwd, path), text);
  const { status, stderr } = tansy(["dev", "app.tsx"], { cwd });
  expect(status).toBe(1);
  expect(stderr).toMatch(/^tansy: [^\n]+ does not say which runner [^\n]+\n$/);
});

test("a package without dist says what to run", () => {
  const unbuilt = temporaryDirectory();
  cpSync(dirname(cli.bin), join(unbuilt, "bin"), { recursive: true });
  expect(
    tansy(["--help"], { bin: join(unbuilt, "bin/tansy.mjs") }),
  ).toMatchObject({
    status: 1,
    stderr: "tansy: the CLI is not built; run `pnpm build` at the repo root\n",
  });
});

test("a command's --help prints its own usage", () => {
  expect(tansy(["build", "--help"])).toEqual({
    status: 0,
    stdout: `${BUILD_HELP}\n`,
    stderr: "",
  });
});

test("package's --help prints its own usage", () => {
  expect(tansy(["package", "--help"])).toEqual({
    status: 0,
    stdout: `${PACKAGE_HELP}\n`,
    stderr: "",
  });
});

test("notarize's --help prints its own usage", () => {
  expect(tansy(["notarize", "--help"])).toEqual({
    status: 0,
    stdout: `${NOTARIZE_HELP}\n`,
    stderr: "",
  });
});

test("notarize refuses a path that is not an app tansy package wrote with one line, and exit 1, before running anything", () => {
  const cwd = realpathSync(temporaryDirectory());
  writeFiles(cwd, { "Notes.app/Contents/Info.plist": "plist" });
  const { status, stdout, stderr } = tansy(
    ["notarize", "Notes.app", "--keychain-profile", "notes-notary"],
    { cwd },
  );
  const expected =
    process.platform === "darwin"
      ? `${join(cwd, "Notes.app")} is not an app tansy package wrote (a <Name>.app directory with Contents/Resources/tansy/launch.json); pass the <Name>.app tansy package --sign wrote`
      : `tansy notarize runs macOS's notarytool and stapler, so it runs on macOS only, not ${process.platform}`;
  expect({ status, stdout, stderr }).toEqual({
    status: 1,
    stdout: "",
    stderr: `tansy: ${expected}\n`,
  });
});

test("package refuses an app it cannot name with one line, and exit 1", () => {
  const cwd = temporaryDirectory();
  writeFiles(cwd, {
    "package.json": JSON.stringify({
      version: "1.0.0",
      tansy: { app: "com.example.notes", title: "a/b" },
    }),
    "src/index.tsx": "",
  });
  const { status, stdout, stderr } = tansy(["package"], { cwd });
  expect({ status, stdout }).toEqual({ status: 1, stdout: "" });
  expect(stderr).toMatch(
    /^tansy: package\.json "tansy"\.title holds "\/" or ":", so it cannot name the app; set package\.json "tansy"\.name to [^\n]+\n$/,
  );
});

test.each([
  [["build"], "--sequence is required"],
  [["build", "--sequence", "0"], "--sequence must be a whole number from 1"],
  [["build", "--sequence", "9007199254740992"], "--sequence must be"],
  [["dev", "--sequence", "1"], "'--sequence'"],
  [["keygen"], "--out is required"],
  [["publish", "--key", "k", "--to", "s"], "name the package directory"],
  [["publish", "p", "--to", "s"], "--key is required"],
  [["package", "--build", "1.0.0-beta.1"], "--build must be one to three"],
  [["package", "--sign", ""], "--sign must not be empty"],
  [["package", "--zip=yes"], "'--zip' does not take an argument"],
  [["notarize", "Notes.app"], "--keychain-profile is required"],
  [
    ["notarize", "Notes.app", "--keychain-profile", ""],
    "--keychain-profile must not be empty",
  ],
  [["notarize", "--keychain-profile", "p"], "name the <Name>.app to notarize"],
])("%j is a usage error", (args, message) => {
  const { status, stderr } = tansy(args);
  expect(status).toBe(2);
  expect(stderr).toContain(message);
});

test("keygen, build and publish make a signed update source, and never print the private key", () => {
  const cwd = temporaryDirectory();
  writeFiles(cwd, {
    "package.json": JSON.stringify({ tansy: { app: "com.example.notes" } }),
    "src/index.tsx": 'import "tansy";\nglobalThis.ok = true;\n',
    "assets/logo.png": "logo",
    ...tansyFiles(),
  });
  const keygen = tansy(["keygen", "--out", "update.pem"], { cwd });
  expect(keygen.status).toBe(0);
  const publicKey = /Public key \(the runner's update key\): (\S+)\n/.exec(
    keygen.stdout,
  )?.[1];
  expect(publicKey).toMatch(/^[A-Za-z0-9+/]{43}=$/);
  const pem = readFileSync(join(cwd, "update.pem"), "utf8");
  const secret = pem.split("\n")[1] ?? "";
  expect(secret.length).toBeGreaterThan(0);
  expect(keygen.stdout + keygen.stderr).not.toContain(secret);
  expect(tansy(["keygen", "--out", "update.pem"], { cwd })).toMatchObject({
    status: 1,
    stderr: expect.stringContaining("already exists; keygen never replaces"),
  });
  const built = tansy(["build", "--sequence", "3"], { cwd });
  expect(built).toMatchObject({ status: 0, stderr: "" });
  expect(built.stdout).toContain(
    "Built update 3 of com.example.notes in dist/update",
  );
  const published = tansy(
    ["publish", "dist/update", "--key", "update.pem", "--to", "source"],
    { cwd },
  );
  expect(published).toEqual({
    status: 0,
    stdout: `Published update 3 to source/3, signed by ${publicKey}.\n`,
    stderr: "",
  });
  expect(readFileSync(join(cwd, "source/latest.json"), "utf8")).toBe(
    '{"format":1,"sequence":3,"path":"3"}\n',
  );
  const again = tansy(
    ["publish", "dist/update", "--key", "update.pem", "--to", "source"],
    { cwd },
  );
  expect(again.status).toBe(1);
  expect(again.stderr).toContain("is at 3 already");
  expect(tansy(["build", "--sequence", "4"], { cwd })).toMatchObject({
    status: 1,
    stderr: expect.stringContaining(
      "already exists and is not an empty directory",
    ),
  });
});
