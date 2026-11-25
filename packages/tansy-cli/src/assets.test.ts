import { mkdirSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { listAssets } from "./assets.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// That a change to one of these rebuilds is tested in rebuilds.test.ts and dev.test.ts.

test("lists every directory and file below assets, or nothing without one", () => {
  const app = temporaryDirectory();
  expect(listAssets(app)).toBeNull();
  const assets = join(app, "assets");
  mkdirSync(join(assets, "icons/large"), { recursive: true });
  writeFileSync(join(assets, "logo.png"), "");
  writeFileSync(join(assets, "icons/large/open.png"), "");
  writeFileSync(join(app, "beside.png"), "");
  symlinkSync(join(app, "beside.png"), join(assets, "linked.png"));
  const listed = listAssets(app);
  expect(listed?.directory).toBe(assets);
  expect([...(listed?.directories ?? [])].sort()).toEqual([
    assets,
    join(assets, "icons"),
    join(assets, "icons/large"),
  ]);
  expect([...(listed?.files ?? [])].sort()).toEqual([
    join(assets, "icons/large/open.png"),
    join(assets, "linked.png"),
    join(assets, "logo.png"),
  ]);
});

test("a file named assets is not a directory of assets", () => {
  const app = temporaryDirectory();
  writeFileSync(join(app, "assets"), "");
  expect(listAssets(app)).toBeNull();
});
