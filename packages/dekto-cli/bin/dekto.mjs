#!/usr/bin/env node
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const built = new URL("../dist/main.js", import.meta.url);
if (existsSync(built)) {
  const { main } = await import(built.href);
  process.exitCode = await main(
    process.argv.slice(2),
    fileURLToPath(new URL("..", import.meta.url)),
  );
} else {
  // Only a checkout of the Dekto repository has the package without `dist`.
  console.error(
    "dekto: the CLI is not built; run `pnpm build` at the repo root",
  );
  process.exitCode = 1;
}
