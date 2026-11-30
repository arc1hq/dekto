import { cpSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

// Node refuses to strip types inside node_modules, so an installed CLI is JavaScript.

/**
 * Bundles the CLI for Node into `outdir`; `esbuild` stays an import. The error screen's
 * sources go with it, as they are: the CLI bundles them on the app's `tansy`. So do
 * Tansy's build settings, byte for byte, which `tansy native init` copies into an app's
 * runner crate (src/native-init.ts, `BUILT_SETTINGS`).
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
  const settings = join(outdir, "build-settings");
  rmSync(settings, { recursive: true, force: true });
  mkdirSync(settings);
  for (const [from, to] of [
    ["rust-toolchain.toml", "rust-toolchain.toml"],
    // A file of its own name: a published package need not hold dot directories.
    [".cargo/config.toml", "cargo-config.toml"],
    ["Cargo.toml", "Cargo.toml"],
  ] as const)
    cpSync(
      fileURLToPath(new URL(`../../${from}`, import.meta.url)),
      join(settings, to),
    );
}

if (process.argv[1] === fileURLToPath(import.meta.url))
  await buildCli(fileURLToPath(new URL("./dist", import.meta.url)));
