import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { expect, test } from "vitest";

function runtimeDependencies(entry: URL): Set<string> {
  const visited = new Set<string>();
  const dependencies = new Set<string>();
  function visit(file: URL) {
    if (visited.has(file.href)) return;
    visited.add(file.href);
    const emitted = ts.transpileModule(readFileSync(file, "utf8"), {
      compilerOptions: {
        module: ts.ModuleKind.ESNext,
        target: ts.ScriptTarget.ES2022,
      },
      fileName: fileURLToPath(file),
    }).outputText;
    for (const imported of ts.preProcessFile(emitted, true, true)
      .importedFiles) {
      const specifier = imported.fileName;
      if (specifier.startsWith(".")) {
        visit(new URL(specifier.replace(/\.js$/, ".ts"), file));
      } else {
        dependencies.add(
          specifier.startsWith("@")
            ? specifier.split("/").slice(0, 2).join("/")
            : (specifier.split("/")[0] ?? specifier),
        );
      }
    }
  }
  visit(entry);
  return dependencies;
}

test("entry runtime imports stay within declared dependencies", () => {
  const manifest: { dependencies: Record<string, string> } = JSON.parse(
    readFileSync(new URL("../package.json", import.meta.url), "utf8"),
  );
  const dependencies = runtimeDependencies(
    new URL("./index.ts", import.meta.url),
  );
  expect(
    [...dependencies].filter((name) => !(name in manifest.dependencies)),
  ).toEqual([]);
});

test("Menu reaches only React and the reconciler at runtime", () => {
  expect(runtimeDependencies(new URL("./menu.ts", import.meta.url))).toEqual(
    new Set(["react", "react-reconciler"]),
  );
});

test("List selection reaches only React at runtime", () => {
  expect(runtimeDependencies(new URL("./list.ts", import.meta.url))).toEqual(
    new Set(["react"]),
  );
  expect(
    runtimeDependencies(new URL("./list-selection.ts", import.meta.url)),
  ).toEqual(new Set());
});

test("SplitView reaches only React at runtime", () => {
  expect(
    runtimeDependencies(new URL("./split-view.ts", import.meta.url)),
  ).toEqual(new Set(["react"]));
});

test("runtime scanner follows validation module into zod", () => {
  expect(
    runtimeDependencies(new URL("./validate.ts", import.meta.url)),
  ).toEqual(new Set(["zod"]));
});

test("DatePicker reaches only React at runtime and its helpers nothing", () => {
  expect(
    runtimeDependencies(new URL("./date-picker.ts", import.meta.url)),
  ).toEqual(new Set(["react"]));
  expect(
    runtimeDependencies(new URL("./date-calendar.ts", import.meta.url)),
  ).toEqual(new Set(["react"]));
  expect(
    runtimeDependencies(new URL("./date-iso.ts", import.meta.url)),
  ).toEqual(new Set());
});

test("Picker reaches only React and the reconciler at runtime", () => {
  expect(runtimeDependencies(new URL("./picker.ts", import.meta.url))).toEqual(
    new Set(["react", "react-reconciler"]),
  );
});

test("Button controls reach only React and the reconciler at runtime", () => {
  expect(
    runtimeDependencies(new URL("./controls.ts", import.meta.url)),
  ).toEqual(new Set(["react", "react-reconciler"]));
});

test("window hooks reach only React at runtime", () => {
  expect(
    runtimeDependencies(new URL("./menu-bar.ts", import.meta.url)),
  ).toEqual(new Set(["react"]));
});

test("environment facades reach only React at runtime", () => {
  for (const facade of ["./appearance.ts", "./dimensions.ts"])
    expect(runtimeDependencies(new URL(facade, import.meta.url))).toEqual(
      new Set(["react"]),
    );
});

test("selection components reach only React and the reconciler at runtime", () => {
  for (const component of ["./segmented-control.ts", "./radio-group.ts"])
    expect(runtimeDependencies(new URL(component, import.meta.url))).toEqual(
      new Set(["react", "react-reconciler"]),
    );
});

test("SearchField reaches only React and the reconciler at runtime", () => {
  expect(
    runtimeDependencies(new URL("./search-field.ts", import.meta.url)),
  ).toEqual(new Set(["react", "react-reconciler"]));
});

test("OutlineList reaches only React at runtime", () => {
  expect(
    runtimeDependencies(new URL("./outline-list.ts", import.meta.url)),
  ).toEqual(new Set(["react"]));
});

test("Sheet reaches only React at runtime", () => {
  expect(runtimeDependencies(new URL("./sheet.ts", import.meta.url))).toEqual(
    new Set(["react"]),
  );
});

test("Stepper and its emitter and renderer support reach only React and the reconciler at runtime", () => {
  expect(
    runtimeDependencies(new URL("./shadow-tree.ts", import.meta.url)),
  ).toEqual(new Set());
  for (const module of ["./op-emitter.ts", "./renderer.ts"]) {
    const reached = runtimeDependencies(new URL(module, import.meta.url));
    expect(
      [...reached].filter(
        (name) => name !== "react" && name !== "react-reconciler",
      ),
    ).toEqual([]);
  }
});
