import { readFileSync } from "node:fs";
import { expect, test } from "vitest";

// The example's runner crate is a Cargo workspace of its own with a committed Cargo.lock,
// and it depends on the repository's crates by path. Without --locked, a cargo command
// that resolves it rewrites that lock when one of those crates changes (its version or
// its dependencies) and still passes, leaving the check green with a modified tracked
// file. cargo fmt does not resolve dependencies, so it needs no flag.

const MANIFEST = "examples/native/native/Cargo.toml";

/** The commands of the root package.json's `check` script, as split on `&&`. */
function checkCommands() {
  const { scripts } = JSON.parse(
    readFileSync(new URL("../package.json", import.meta.url), "utf8"),
  );
  return scripts.check
    .split("&&")
    .map((command) => command.trim().split(/\s+/));
}

test("pnpm check runs cargo on the example's runner crate with --locked, so a stale Cargo.lock fails it instead of being rewritten", () => {
  const resolving = checkCommands().filter(
    (words) =>
      words[0] === "cargo" && words.includes(MANIFEST) && words[1] !== "fmt",
  );
  expect(resolving.map((words) => words[1])).toEqual(["clippy", "test"]);
  for (const words of resolving) expect(words).toContain("--locked");
});

test("pnpm check documents the workspace, private items included, so the rustdoc lints in Cargo.toml fail it on a broken doc link", () => {
  const doc = checkCommands().filter(
    (words) => words[0] === "cargo" && words[1] === "doc",
  );
  expect(doc).toEqual([
    ["cargo", "doc", "--workspace", "--no-deps", "--document-private-items"],
  ]);
  const manifest = readFileSync(
    new URL("../Cargo.toml", import.meta.url),
    "utf8",
  );
  expect(manifest).toMatch(
    /\[workspace\.lints\.rustdoc\][^[]*broken_intra_doc_links = "deny"/,
  );
});
