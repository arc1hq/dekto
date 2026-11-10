import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import ts from "typescript";
import { expect, test } from "vitest";
import { disabledHostConfig } from "./disabled-host-config.js";

test("every property read by either pinned reconciler bundle is deliberate and documented", () => {
  const directory = dirname(
    createRequire(import.meta.url).resolve("react-reconciler"),
  );
  const properties = (mode: string) =>
    new Set(
      [
        ...readFileSync(
          join(directory, `cjs/react-reconciler.${mode}.js`),
          "utf8",
        ).matchAll(/\$\$\$config\.(\w+)/g),
      ].map((match) => match[1]),
    );
  const development = properties("development");
  const production = properties("production");
  expect(development).toEqual(production);
  const source = ts.createSourceFile(
    "renderer.ts",
    readFileSync(new URL("./host-config.ts", import.meta.url), "utf8"),
    ts.ScriptTarget.Latest,
    true,
  );
  const implemented = new Set<string>();
  function visit(node: ts.Node): void {
    if (
      ts.isVariableDeclaration(node) &&
      node.name.getText(source) === "config" &&
      node.initializer &&
      ts.isObjectLiteralExpression(node.initializer)
    ) {
      for (const property of node.initializer.properties)
        if (property.name) implemented.add(property.name.getText(source));
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  expect(new Set([...implemented, ...Object.keys(disabledHostConfig)])).toEqual(
    development,
  );
  const report = readFileSync(
    new URL("../HOST_CONFIG.md", import.meta.url),
    "utf8",
  );
  for (const property of development)
    expect(
      report.split("\n").some((line) => line.startsWith(`| \`${property}\``)),
    ).toBe(true);
});
