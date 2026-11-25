import { cpSync, rmSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

// Node refuses to strip types inside node_modules, so an installed CLI is JavaScript.

/**
 * Bundles the CLI for Node into `outdir`; `esbuild` stays an import. The error screen's
 * sources go with it, as they are: the CLI bundles them on the app's `tansy`.
 */
export async function buildCli(outdir: string): Promise<void> {
  await build({
    entryPoints: [fileURLToPath(new URL("./src/main.ts", import.meta.url))],
    outdir,
    bundle: true,
    format: "esm",
    platform: "node",
    target: "node24",
    packages: "external",
  });
  const screen = join(outdir, "error-screen");
  // A file that is gone from the sources must not stay in the package.
  rmSync(screen, { recursive: true, force: true });
  cpSync(
    fileURLToPath(new URL("./src/error-screen", import.meta.url)),
    screen,
    { recursive: true },
  );
}

if (process.argv[1] === fileURLToPath(import.meta.url))
  await buildCli(fileURLToPath(new URL("./dist", import.meta.url)));
