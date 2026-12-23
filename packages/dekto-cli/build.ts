import { cpSync, mkdirSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

// Node refuses to strip types inside node_modules, so an installed CLI is JavaScript.

/**
 * Bundles the CLI for Node into `outdir`; `esbuild` stays an import. The error screen's
 * sources go with it, as they are: the CLI bundles them on the app's `@dekto/core`. So do
 * Dekto's build settings, byte for byte, which `dekto native init` copies into an app's
 * runner crate (src/native-init.ts, `BUILT_SETTINGS`), and what {@link buildRefreshRuntime}
 * makes.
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
  await buildRefreshRuntime(join(outdir, "refresh-runtime"));
}

/**
 * Writes the script that gives an engine the registry `__dektoHot` to `outdir/runtime.js`:
 * it starts every bundle that can refresh (docs/decisions/HOT-1.md). React's refresh runtime
 * is in it, so an installed CLI does not depend on react-refresh, and its licence goes along.
 */
export async function buildRefreshRuntime(outdir: string): Promise<void> {
  rmSync(outdir, { recursive: true, force: true });
  await build({
    entryPoints: [
      fileURLToPath(new URL("./src/refresh-runtime/index.ts", import.meta.url)),
    ],
    outfile: join(outdir, "runtime.js"),
    bundle: true,
    // Each bundle of `dekto dev` carries it.
    minify: true,
    legalComments: "inline",
    // As an app's development bundle: it runs in the same engine (src/bundler.ts).
    format: "iife",
    platform: "neutral",
    target: "es2023",
    define: { "process.env.NODE_ENV": JSON.stringify("development") },
    // Without this repository's tsconfig.json, which would put "use strict" first and so
    // make the whole script strict that begins with this one.
    tsconfigRaw: {},
  });
  const manifest = createRequire(import.meta.url).resolve(
    "react-refresh/package.json",
  );
  cpSync(
    join(dirname(manifest), "LICENSE"),
    join(outdir, "LICENSE-react-refresh"),
  );
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const dist = fileURLToPath(new URL("./dist", import.meta.url));
  // `pnpm pack` runs this first (prepack): only what this build writes is packed.
  rmSync(dist, { recursive: true, force: true });
  await buildCli(dist);
}
