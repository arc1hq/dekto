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
  const properties = (mode: string) => {
    const bundle = readFileSync(
      join(directory, `cjs/react-reconciler.${mode}.js`),
      "utf8",
    );
    // Absent hooks are safe only because the reconciler reads each one by name:
    // besides the factory parameter, every `$$$config` is a `$$$config.name` read,
    // with no `in`, spread or key enumeration that could tell absent from undefined.
    expect(bundle.match(/\$\$\$config(?!\.)/g)).toHaveLength(1);
    expect(bundle).toMatch(/function \(\$\$\$config\)/);
    return new Set(
      [...bundle.matchAll(/\$\$\$config\.(\w+)/g)].map((match) => match[1]),
    );
  };
  const development = properties("development");
  expect(properties("production")).toEqual(development);
  expect(properties("profiling")).toEqual(development);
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
  const report = readFileSync(
    new URL("../HOST_CONFIG.md", import.meta.url),
    "utf8",
  );
  // Each row of the report's table: the property and how Tansy handles it.
  const matches = [...report.matchAll(/^\| `(\w+)` +\| (.+?) +\|$/gm)];
  const rows = new Map<string, string>();
  for (const [, property, handling] of matches)
    if (property !== undefined && handling !== undefined)
      rows.set(property, handling);
  expect(rows.size).toBe(matches.length);
  expect(new Set(rows.keys())).toEqual(development);
  const documented = (handling: string) =>
    new Set(
      [...rows]
        .filter(([, text]) => text.startsWith(handling))
        .map(([property]) => property),
    );
  const throwing = new Set(Object.keys(disabledHostConfig));
  // The hooks the config leaves out: neither implemented nor throwing.
  const absent = documented("Disabled: undefined;");
  expect(documented("Implemented:")).toEqual(implemented);
  expect(documented("Disabled: throws")).toEqual(throwing);
  for (const property of absent) {
    expect(implemented.has(property), property).toBe(false);
    expect(throwing.has(property), property).toBe(false);
  }
  for (const property of throwing)
    expect(implemented.has(property), property).toBe(false);
  expect(implemented.size + throwing.size + absent.size).toBe(development.size);
});
