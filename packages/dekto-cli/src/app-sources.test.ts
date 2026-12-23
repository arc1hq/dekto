import { mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { AppSources } from "./app-sources.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

function write(path: string, text: string): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

test("the packages of this repository are told from its apps", () => {
  const counter = fileURLToPath(
    new URL("../../../examples/counter", import.meta.url),
  );
  const sources = new AppSources(counter);
  const installed = (name: string) =>
    realpathSync(join(counter, "node_modules", name));
  const dekto = installed("@dekto/core");
  // The workspace link leads out of every node_modules.
  expect(dekto).not.toContain("node_modules");
  for (const file of [
    join(dekto, "src/renderer.ts"),
    join(installed("react"), "cjs/react.development.js"),
    realpathSync(
      join(
        dekto,
        "node_modules/react-reconciler/cjs/react-reconciler.development.js",
      ),
    ),
  ])
    expect(sources.isFramework(file), file).toBe(true);
  for (const file of [
    join(counter, "src/index.tsx"),
    fileURLToPath(
      new URL("../../../examples/gallery/src/a.tsx", import.meta.url),
    ),
    fileURLToPath(new URL("./app-sources.ts", import.meta.url)),
    "/nowhere/at/all.ts",
  ])
    expect(sources.isFramework(file), file).toBe(false);
});

test("the nearest named manifest decides, and the app is never framework", () => {
  const root = temporaryDirectory();
  const app = join(root, "app");
  const react = join(app, "node_modules/react");
  write(join(app, "package.json"), '{"name":"@dekto/core"}');
  write(join(react, "package.json"), '{"name":"react"}');
  write(join(react, "esm/package.json"), '{"type":"module"}');
  write(join(react, "bad/package.json"), "null");
  write(join(react, "node_modules/other/package.json"), '{"name":"other"}');
  const sources = new AppSources(app);
  const isFramework = (path: string) => sources.isFramework(join(app, path));
  expect(isFramework("index.ts")).toBe(false);
  expect(isFramework("src/deep/index.ts")).toBe(false);
  expect(isFramework("node_modules/react/index.js")).toBe(true);
  expect(isFramework("node_modules/react/esm/index.js")).toBe(true);
  expect(isFramework("node_modules/react/bad/index.js")).toBe(true);
  expect(isFramework("node_modules/react/node_modules/other/i.js")).toBe(false);
  expect(isFramework("node_modules/react-gone/index.js")).toBe(false);
});

test("files are shown relative to the app and read either way", () => {
  const root = temporaryDirectory();
  const app = join(root, "app");
  write(join(app, "src/a.ts"), "text");
  const sources = new AppSources(app);
  expect(sources.display(join(app, "src/a.ts"))).toBe("src/a.ts");
  expect(sources.display(join(root, "shared/b.ts"))).toBe("../shared/b.ts");
  expect(sources.display("<input>")).toBe("<input>");
  expect(sources.read(join(app, "src/a.ts"))).toBe("text");
  expect(sources.read("src/a.ts")).toBe("text");
  expect(sources.read("src/gone.ts")).toBeNull();
});
