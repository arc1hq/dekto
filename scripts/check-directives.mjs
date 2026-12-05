import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import ts from "typescript";

// Biome bans ignore, any and non-null assertions. Its directive rule does not
// require explanations for expect-error, so scan comment tokens to close that gap.
const SKIPPED_DIRECTORIES = new Set(["node_modules", ".git", "target"]);
const files = process.argv.slice(2);
if (files.length === 0) {
  // pnpm supplies the workspace inventory, including future package patterns.
  const { execFileSync } = await import("node:child_process");
  const workspaces = JSON.parse(
    execFileSync("pnpm", ["-r", "list", "--depth", "-1", "--json"], {
      encoding: "utf8",
    }),
  );
  for (const workspace of workspaces) collect(workspace.path, files);
}

/**
 * Pushes every TypeScript file under `directory`. Dependencies, git's store and cargo's
 * build output are never entered: `pnpm check` builds Rust beside this scan, and cargo
 * deletes files under `target` while it runs.
 */
function collect(directory, into) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      if (!SKIPPED_DIRECTORIES.has(entry.name)) collect(path, into);
    } else if (/\.[cm]?tsx?$/.test(entry.name)) {
      into.push(path);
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
