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

/** The `@dekto/core` an app is bundled with, and the runner it needs. */
export interface DektoPackage {
  /** Absolute directory of its package.json. */
  readonly directory: string;
  readonly version: string;
  /** The op protocol its batches state. */
  readonly protocol: number;
  /** The version of the host functions it calls. */
  readonly hostInterface: number;
}

/**
 * The `@dekto/core` that a build of the app's entry resolves, read from its package.json; nothing
 * of it runs. `null` if it resolves none: such an app either uses none or fails to build.
 */
export async function findDekto(
  settings: DevSettings,
): Promise<DektoPackage | null> {
  const entryModule = await resolveDekto(settings);
  return entryModule === null ? null : readDektoPackage(entryModule);
}

/** Asks esbuild itself, so tsconfig paths, symlinks and NODE_PATH count as in the bundle. */
async function resolveDekto({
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
        name: "dekto-find",
        setup(builder) {
          builder.onStart(async () => {
            const { errors, namespace, path } = await builder.resolve(
              "@dekto/core",
              {
                kind: "import-statement",
                // esbuild resolves an app's imports from where its entry really is.
                resolveDir: dirname(realpathSync(entry)),
              },
            );
            if (errors.length === 0 && namespace === "file") found = path;
          });
        },
      },
    ],
  });
  return found;
}

function readDektoPackage(module: string): DektoPackage {
  const directory = findApp(dirname(module));
  const path = join(directory, "package.json");
  const { version, dektoRunner } = readManifest(path);
  const { protocol, hostInterface } = isObject(dektoRunner) ? dektoRunner : {};
  if (
    typeof version !== "string" ||
    !isVersionNumber(protocol) ||
    !isVersionNumber(hostInterface)
  )
    throw new ConfigError(
      `${path} does not say which runner its @dekto/core needs ("dektoRunner"); install @dekto/core and dekto-cli of the same release`,
    );
  return { directory, version, protocol, hostInterface };
}
