import { realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { build } from "esbuild";
import { bundleOptions } from "./bundler.js";
import {
  ConfigError,
  type DevSettings,
  findApp,
  isObject,
  readManifest,
} from "./config.js";
import { isVersionNumber } from "./lines.js";

/** The `tansy` an app is bundled with, and the runner it needs. */
export interface TansyPackage {
  /** Absolute directory of its package.json. */
  readonly directory: string;
  readonly version: string;
  /** The op protocol its batches state. */
  readonly protocol: number;
  /** The version of the host functions it calls. */
  readonly hostInterface: number;
}

/**
 * The `tansy` that a build of the app's entry resolves, read from its package.json; nothing
 * of it runs. `null` if it resolves none: such an app either uses none or fails to build.
 */
export async function findTansy(
  settings: DevSettings,
): Promise<TansyPackage | null> {
  const entryModule = await resolveTansy(settings);
  return entryModule === null ? null : readTansyPackage(entryModule);
}

/** Asks esbuild itself, so tsconfig paths, symlinks and NODE_PATH count as in the bundle. */
async function resolveTansy({
  app,
  entry,
}: DevSettings): Promise<string | null> {
  let found: string | null = null;
  const { entryPoints: _entry, ...options } = bundleOptions({
    entry,
    outfile: join(app, "app.js"),
    production: false,
    write: false,
  });
  await build({
    ...options,
    stdin: { contents: "" },
    absWorkingDir: app,
    logLevel: "silent",
    plugins: [
      {
        name: "tansy-find",
        setup(builder) {
          builder.onStart(async () => {
            const { errors, namespace, path } = await builder.resolve("tansy", {
              kind: "import-statement",
              // esbuild resolves an app's imports from where its entry really is.
              resolveDir: dirname(realpathSync(entry)),
            });
            if (errors.length === 0 && namespace === "file") found = path;
          });
        },
      },
    ],
  });
  return found;
}

function readTansyPackage(module: string): TansyPackage {
  const directory = findApp(dirname(module));
  const path = join(directory, "package.json");
  const { version, tansyRunner } = readManifest(path);
  const { protocol, hostInterface } = isObject(tansyRunner) ? tansyRunner : {};
  if (
    typeof version !== "string" ||
    !isVersionNumber(protocol) ||
    !isVersionNumber(hostInterface)
  )
    throw new ConfigError(
      `${path} does not say which runner its tansy needs ("tansyRunner"); install tansy and tansy-cli of the same release`,
    );
  return { directory, version, protocol, hostInterface };
}
