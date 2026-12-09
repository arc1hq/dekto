import { spawnSync } from "node:child_process";
import { readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import { type InstalledCli, installCli } from "./dev-run.test-helper.js";
import { releaseProfile } from "./native-init.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

// The installed CLI, outside any checkout of Dekto, writes an app's runner crate with the
// build settings its build copied, and Cargo resolves the crate against this checkout.

const REPOSITORY = realpathSync(
  fileURLToPath(new URL("../../..", import.meta.url)),
);

let cli: InstalledCli;

beforeAll(async () => {
  cli = await installCli();
});

afterAll(() => cli.remove());

/** An app named `notes` with a package.json and nothing else; its path is real. */
function app(): string {
  const directory = join(realpathSync(temporaryDirectory()), "notes");
  writeFiles(directory, { "package.json": '{ "name": "notes" }\n' });
  return directory;
}

function dekto(args: readonly string[], cwd: string) {
  return spawnSync(process.execPath, [cli.bin, ...args], {
    cwd,
    encoding: "utf8",
  });
}

const root = (file: string) => readFileSync(join(REPOSITORY, file), "utf8");

test("an installed CLI copies Dekto's build settings byte for byte", () => {
  const notes = app();
  const made = dekto(
    [
      "native",
      "init",
      "--dekto-git",
      "https://example.com/dekto.git",
      "--dekto-rev",
      "6a0d4fbe",
    ],
    notes,
  );
  expect(made).toMatchObject({
    status: 0,
    stdout: `Wrote the app's runner crate in native: Cargo.toml, .cargo/config.toml, rust-toolchain.toml, src/main.rs, .gitignore.
Added "dekto".native to package.json, so dekto dev and dekto package build this runner: {"native":{"crate":"native","modules":{"greeting":1}}}
The first dekto dev builds the runner and writes its module types to src/native-modules.d.ts; include that file in tsconfig.json, so NativeModules.get("greeting") is typed.
`,
    stderr: "",
  });
  const read = (file: string) =>
    readFileSync(join(notes, "native", file), "utf8");
  expect(read("rust-toolchain.toml")).toBe(root("rust-toolchain.toml"));
  expect(read(".cargo/config.toml")).toBe(root(".cargo/config.toml"));
  const profile = `\n${releaseProfile(root("Cargo.toml"))}`;
  expect(read("Cargo.toml").slice(-profile.length)).toBe(profile);
});

test("a second init of the same crate is refused and changes nothing", () => {
  const notes = app();
  const args = ["native", "init", "--dekto-path", REPOSITORY];
  expect(dekto(args, notes).status).toBe(0);
  const packageJson = readFileSync(join(notes, "package.json"), "utf8");
  const again = dekto(args, notes);
  expect(again).toMatchObject({
    status: 1,
    stdout: "",
    stderr: `dekto: ${join(notes, "native")} already holds Cargo.toml, Cargo.lock, .cargo/config.toml, rust-toolchain.toml, src/main.rs, .gitignore; dekto native init never replaces a file: remove them or pass another --crate\n`,
  });
  expect(readFileSync(join(notes, "package.json"), "utf8")).toBe(packageJson);
});

/** A package in `cargo metadata`'s output. */
interface Package {
  readonly name: string;
  readonly manifest_path: string;
}

test("cargo resolves the crate against this checkout's dekto-runner and dekto-module, offline", async ({
  skip,
}) => {
  skip(
    spawnSync("cargo", ["--version"]).error !== undefined,
    "cargo is not on PATH",
  );
  const notes = app();
  expect(
    dekto(["native", "init", "--dekto-path", REPOSITORY], notes).status,
  ).toBe(0);
  const crate = join(notes, "native");
  // In the crate's directory, as dekto dev runs cargo, so that rustup takes its pin.
  const metadata = spawnSync(
    "cargo",
    [
      "metadata",
      "--offline",
      "--format-version",
      "1",
      "--manifest-path",
      join(crate, "Cargo.toml"),
    ],
    { cwd: crate, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  expect([metadata.status, metadata.stderr]).toEqual([0, expect.any(String)]);
  const { packages }: { packages: Package[] } = JSON.parse(metadata.stdout);
  const manifestOf = (name: string) =>
    packages
      .filter((found) => found.name === name)
      .map((found) => found.manifest_path);
  expect(manifestOf("dekto-runner")).toEqual([
    join(REPOSITORY, "crates/dekto-runner/Cargo.toml"),
  ]);
  expect(manifestOf("dekto-module")).toEqual([
    join(REPOSITORY, "crates/dekto-module/Cargo.toml"),
  ]);
  // The path dekto dev passes to cargo build and finds its binary by.
  expect(manifestOf("notes-runner")).toEqual([join(crate, "Cargo.toml")]);
});
