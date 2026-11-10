import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";

// Biome bans ignore, any and non-null assertions. Its directive rule does not
// require explanations for expect-error, so scan comment tokens to close that gap.
const files = process.argv.slice(2);
if (files.length === 0) {
  // pnpm supplies the workspace inventory, including future package patterns.
  const { execFileSync } = await import("node:child_process");
  const workspaces = JSON.parse(
    execFileSync("pnpm", ["-r", "list", "--depth", "-1", "--json"], {
      encoding: "utf8",
    }),
  );
  for (const workspace of workspaces) {
    const root = new URL(`file://${workspace.path}/`);
    for (const name of readdirSync(root, { recursive: true })) {
      if (
        !name.split("/").includes("node_modules") &&
        /\.[cm]?tsx?$/.test(name)
      ) {
        files.push(fileURLToPath(new URL(name, root)));
      }
    }
  }
}
let failed = false;
for (const file of files) {
  const scanner = ts.createScanner(
    ts.ScriptTarget.Latest,
    false,
    ts.LanguageVariant.Standard,
    readFileSync(file, "utf8"),
  );
  for (
    let token = scanner.scan();
    token !== ts.SyntaxKind.EndOfFileToken;
    token = scanner.scan()
  ) {
    if (
      token !== ts.SyntaxKind.SingleLineCommentTrivia &&
      token !== ts.SyntaxKind.MultiLineCommentTrivia
    )
      continue;
    for (const line of scanner.getTokenText().split("\n")) {
      if (
        /@ts-ignore\b/.test(line) ||
        (/@ts-expect-error\b/.test(line) &&
          !/@ts-expect-error\s*:\s*\S.{2,}/.test(line))
      ) {
        console.error(
          `${file}: forbidden ignore or expect-error without ': reason'`,
        );
        failed = true;
      }
    }
  }
}
if (failed) process.exitCode = 1;
