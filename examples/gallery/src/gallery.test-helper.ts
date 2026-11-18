import { build } from "esbuild";
import {
  createRealm,
  type Realm,
  type RealmOptions,
} from "../../../packages/tansy/src/realm.test-helper.js";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";

/**
 * The production gallery bundle and the realm it runs in, for the gallery's tests.
 * Dev-only: `index.tsx` never imports this file, so no app bundle reaches it.
 */

/** How the gallery bundle is built. */
export interface GalleryBuildOptions {
  /** Minifies, as `scripts/bundle.mjs` does for a shipped app. */
  readonly minify?: boolean;
}

/**
 * Bundles `index.tsx` as a production IIFE with the host defines and plugins every
 * app bundle gets. Throws "Missing gallery bundle" when esbuild emits nothing.
 */
export async function compileGallery(
  options: GalleryBuildOptions = {},
): Promise<string> {
  const compiled = await build({
    entryPoints: [new URL("./index.tsx", import.meta.url).pathname],
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    jsx: "automatic",
    ...(options.minify === undefined ? {} : { minify: options.minify }),
    define: hostDefines(true),
    plugins: hostPlugins(),
  });
  const script = compiled.outputFiles[0]?.text ?? "";
  if (!script) throw new Error("Missing gallery bundle");
  return script;
}

/**
 * Runs the gallery `script` in a realm whose host serves the environment (host
 * interface 3) and whose queue has drained once after the bundle's top level, so the
 * mount batch is committed on return. Every other realm option is the caller's.
 */
export function createGalleryRealm(
  script: string,
  options: Omit<RealmOptions, "environmentService" | "settle"> = {},
): Realm {
  return createRealm(script, {
    ...options,
    environmentService: true,
    settle: true,
  });
}
