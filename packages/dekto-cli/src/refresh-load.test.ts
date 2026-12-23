import { spawnSync } from "node:child_process";
import { realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { afterAll, beforeAll, expect, test } from "vitest";
import {
  type InstalledCli,
  installCli,
  linkDekto,
} from "./dev-run.test-helper.js";
import { recordOxcLoads } from "./oxc-loads.test-helper.js";
import { filesNaming, REFRESH_GLOBAL } from "./refresh-globals.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

// oxc-transform is for `dekto dev` alone. The installed CLI has it here, and every command
// that makes something to ship runs without asking for it. `dekto package` needs a real
// runner, so package-real.test.ts looks at it the same way.

let cli: InstalledCli;

beforeAll(async () => {
  cli = await installCli();
});

afterAll(() => cli.remove());

/** Runs a script of the installed CLI, and says what it printed and asked of oxc. */
function run(script: string, args: readonly string[], cwd: string) {
  const oxc = recordOxcLoads();
  const { status, stdout, stderr } = spawnSync(
    process.execPath,
    [script, ...args],
    {
      cwd,
      encoding: "utf8",
      env: { ...process.env, ...oxc.environment, NODE_PATH: "" },
    },
  );
  return { status, stdout, stderr, loads: oxc.loads() };
}

test("build and publish never load oxc-transform, and nothing of Fast Refresh is in what they make", () => {
  const cwd = realpathSync(temporaryDirectory());
  writeFiles(cwd, {
    "package.json": JSON.stringify({ dekto: { app: "com.example.notes" } }),
    "src/index.tsx":
      'import { render, Text } from "@dekto/core";\nrender(<Text>packaged</Text>);\n',
  });
  linkDekto(cwd);
  for (const args of [
    ["keygen", "--out", "key.pem"],
    ["build", "--sequence", "1", "--out", "update"],
    ["publish", "update", "--key", "key.pem", "--to", "updates"],
  ])
    expect([args[0], run(cli.bin, args, cwd)]).toEqual([
      args[0],
      { status: 0, stdout: expect.any(String), stderr: "", loads: [] },
    ]);
  for (const directory of ["update", "updates"])
    expect(filesNaming(REFRESH_GLOBAL, join(cwd, directory))).toEqual([]);
  // The text of the app is found there, so it is not packed.
  for (const directory of ["update", "updates"])
    expect(filesNaming(/packaged/, join(cwd, directory))).not.toEqual([]);
});

test("the compiler's module loads oxc-transform when asked, and not by being imported", async () => {
  // Bundled as the CLI is, where one static import would load it for every command.
  const probe = join(dirname(cli.bin), "../dist/probe.js");
  await build({
    stdin: {
      contents: `
        import { loadRefreshTransform } from "./refresh-compile.js";
        console.log(process.argv[2] === "load" ? (await loadRefreshTransform()).type : "imported");
      `,
      loader: "ts",
      resolveDir: fileURLToPath(new URL(".", import.meta.url)),
    },
    outfile: probe,
    bundle: true,
    format: "esm",
    platform: "node",
    target: "node24",
    packages: "external",
  });
  const cwd = temporaryDirectory();
  expect(run(probe, [], cwd)).toEqual({
    status: 0,
    stdout: "imported\n",
    stderr: "",
    loads: [],
  });
  const loaded = run(probe, ["load"], cwd);
  expect(loaded).toMatchObject({ status: 0, stdout: "loaded\n", stderr: "" });
  expect(loaded.loads[0]).toBe("oxc-transform");
});
