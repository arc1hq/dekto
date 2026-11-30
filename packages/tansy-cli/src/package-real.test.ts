import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import {
  type InstalledCli,
  installCli,
  tansyFiles,
} from "./dev-run.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

// The installed CLI packages an app with the runner `cargo test` built and the real
// codesign, and the packaged executable, started with no arguments as Finder starts it,
// reads the launch.json and the bundle the CLI wrote. No window opens: the last step runs
// a bundle the runner refuses before it opens one.

/** What `cargo test` built: the windowed runner, a thin arm64 Mach-O. */
const RUNNER = resolve(
  fileURLToPath(new URL("../../..", import.meta.url)),
  process.env.CARGO_TARGET_DIR ?? "target",
  "debug/tansy-runner",
);

// `pnpm check` runs cargo first, so the runner must be there; a TypeScript run alone may
// have no Rust build.
const missing =
  !existsSync(RUNNER) && process.env.npm_lifecycle_event !== "check";

let cli: InstalledCli | undefined;

beforeAll(async () => {
  if (process.platform === "darwin") cli = await installCli();
});

afterAll(() => cli?.remove());

test("tansy package makes an app that codesign verifies and that runs its own bundle with no arguments", ({
  skip,
}) => {
  skip(
    process.platform !== "darwin",
    "codesign and the runner's .app trigger are macOS only",
  );
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const cwd = realpathSync(temporaryDirectory());
  writeFiles(cwd, {
    "package.json": JSON.stringify({
      version: "0.3.1",
      tansy: {
        app: "com.example.notes",
        name: "Field Notes ✎",
        title: "Notes",
        width: 480,
      },
    }),
    "src/index.tsx": 'import "tansy";\nglobalThis.packaged = true;\n',
    "assets/logo.png": "logo",
    ...tansyFiles(),
  });
  const { TANSY_RUNNER: _inherited, ...environment } = process.env;
  const packaged = spawnSync(
    process.execPath,
    [cli?.bin ?? "", "package", "--runner", RUNNER, "--build", "7"],
    {
      cwd,
      encoding: "utf8",
      env: { ...environment, NODE_PATH: "" },
    },
  );
  expect(packaged).toMatchObject({
    status: 0,
    stderr: "",
    stdout:
      "Packaged Field Notes ✎ 0.3.1 (build 7) as dist/Field Notes ✎.app, signed ad hoc: it runs on this Mac, and a copy downloaded onto another Mac is blocked by Gatekeeper.\n",
  });
  // A name with a space and a character outside ASCII, as the name rule allows.
  const app = join(cwd, "dist/Field Notes ✎.app");
  // codesign exits with 0 only if the signature and the sealed resources verify.
  execFileSync("codesign", ["--verify", "--strict", app], { stdio: "pipe" });
  const details = spawnSync("codesign", ["-dv", app], { encoding: "utf8" });
  expect(details.stderr).toContain("Signature=adhoc");
  expect(details.stderr).toContain("Identifier=com.example.notes");
  const plist = join(app, "Contents/Info.plist");
  expect(execFileSync("plutil", ["-lint", plist], { encoding: "utf8" })).toBe(
    `${plist}: OK\n`,
  );
  const minimum = execFileSync(
    "plutil",
    ["-extract", "LSMinimumSystemVersion", "raw", "-o", "-", plist],
    { encoding: "utf8" },
  ).trim();
  expect(execFileSync("otool", ["-l", RUNNER], { encoding: "utf8" })).toMatch(
    new RegExp(`cmd LC_BUILD_VERSION\\n.*\\n.*\\n\\s+minos ${minimum}\\n`),
  );
  const executable = join(app, "Contents/MacOS/Field Notes ✎");
  // The re-signed copy executes, and with arguments the command line is parsed as always.
  const version = spawnSync(executable, ["--version", "--json"], {
    encoding: "utf8",
  });
  expect(version.status).toBe(0);
  expect(JSON.parse(version.stdout)).toHaveProperty("runner");
  // With no arguments it reads the launch.json the CLI wrote and then runs the bundle at
  // Resources/tansy/package/bundle.js. Bytes the runner refuses there stop it before a
  // window opens; that it names the bundle shows launch.json decoded.
  writeFileSync(
    join(app, "Contents/Resources/tansy/package/bundle.js"),
    Buffer.from([0xff, 0xfe]),
  );
  const started = spawnSync(executable, [], { encoding: "utf8" });
  expect({ status: started.status, stderr: started.stderr }).toEqual({
    status: 1,
    stderr:
      "[fatal] bundle is not UTF-8: invalid utf-8 sequence of 1 bytes from index 0\n",
  });
  expect(
    readFileSync(join(app, "Contents/Resources/tansy/launch.json"), "utf8"),
  ).toContain('"width": 480');
}, 120_000);
