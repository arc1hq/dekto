import { existsSync, readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test, vi } from "vitest";
import { PackageError } from "./macos-bundle.js";
import { NOTICES_FILE, type Run, runnerNotices } from "./package.js";
import { app, fakeRun, NOTICES, packageAt } from "./package.test-helper.js";

// The third-party notices every app carries in Contents/Resources: the runner package's
// file, which scripts/third-party-notices.mjs writes and `pnpm check` keeps current.

beforeAll(() => void vi.stubEnv("NODE_PATH", ""));

afterAll(() => void vi.unstubAllEnvs());

const REPOSITORY = fileURLToPath(new URL("../../..", import.meta.url));

test("the app carries the runner's notices byte for byte, written before codesign seals it", async () => {
  const paths = app();
  const fake = fakeRun();
  const atSigning: boolean[] = [];
  const run: Run = (program, args) => {
    if (program === "codesign" && args.includes("--sign"))
      atSigning.push(
        existsSync(join(args.at(-1) ?? "", "Contents/Resources", NOTICES_FILE)),
      );
    return fake.run(program, args);
  };
  const result = await packageAt(paths, { run });
  expect(result.type).toBe("packaged");
  expect(atSigning).toEqual([true]);
  expect(
    readFileSync(
      join(paths.root, "dist/Notes.app/Contents/Resources", NOTICES_FILE),
      "utf8",
    ),
  ).toBe(NOTICES);
});

test("notices that cannot be read stop the package before anything is written", async () => {
  const paths = app();
  const missing = join(paths.root, "no-such-dir", NOTICES_FILE);
  await expect(packageAt(paths, { notices: () => missing })).rejects.toThrow(
    new PackageError(
      `reading the runner's third-party notices ${missing} failed (ENOENT)`,
    ),
  );
  expect(existsSync(join(paths.root, "dist"))).toBe(false);
});

test("the runner package this CLI resolves holds the notices file the repository commits", () => {
  expect(realpathSync(runnerNotices())).toBe(
    realpathSync(
      join(REPOSITORY, "packages/runner-darwin-arm64", NOTICES_FILE),
    ),
  );
});
