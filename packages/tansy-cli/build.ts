import { fileURLToPath } from "node:url";
import { build } from "esbuild";

// Node refuses to strip types inside node_modules, so an installed CLI is JavaScript.

/** Bundles the CLI for Node into `outdir`; `esbuild` stays an import. */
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
}

if (process.argv[1] === fileURLToPath(import.meta.url))
  await buildCli(fileURLToPath(new URL("./dist", import.meta.url)));
