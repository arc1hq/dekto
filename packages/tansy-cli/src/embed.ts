import type { UpdateSettings } from "./config.js";
import { PackageError } from "./macos-bundle.js";
import {
  type ModuleVersions,
  presentText,
  unmetModule,
} from "./native-modules.js";
import { publicKeyFromText } from "./update-keys.js";
import { type Manifest, UpdateError } from "./update-manifest.js";
import { openSignedPackage, type SignedPackage } from "./update-package.js";

// `tansy package --embed <dir>`: an app with update settings carries a package that
// `tansy publish` signed, byte for byte, as its embedded package. The runner refuses to
// start one whose embedded package does not verify (docs/ota.md "Running with updates"),
// so the package is checked here as the runner checks it, before anything is written.

/**
 * The package at `directory`, which `--embed` names as `name`, read and checked for the app
 * `app` with the update settings `updates`: signed with `updates.key`, a manifest in the
 * form `tansy build` writes that names `app`, and every file as the manifest states it.
 * Whether its protocol and host interface are the runner's is checked once the runner is
 * found.
 */
export function readEmbedded(
  directory: string,
  name: string,
  app: string,
  updates: UpdateSettings,
): SignedPackage {
  let embedded: SignedPackage;
  try {
    embedded = openSignedPackage(directory, publicKeyFromText(updates.key));
  } catch (error) {
    if (error instanceof UpdateError)
      throw new PackageError(`${name}: ${error.message}`);
    throw error;
  }
  if (embedded.manifest.app !== app)
    throw new PackageError(
      `${name}: the package is for the app ${embedded.manifest.app}, not ${app} (package.json "tansy".app); embed a package of this app`,
    );
  return embedded;
}

/**
 * Refuses a runner that lacks a native module the embedded package's manifest needs, or
 * has one older than it needs, by the module's name: the runner would refuse the package
 * at launch. `name` names the package (`--embed <dir>`), `runner` the runner, and
 * `modules` are those it states in `--version --json`, `null` when it states them in a
 * shape this CLI does not read.
 */
export function checkEmbeddedModules(
  name: string,
  manifest: Manifest,
  runner: string,
  modules: ModuleVersions | null,
): void {
  const needs = manifest.modules ?? new Map<string, number>();
  if (needs.size === 0) return;
  if (modules === null)
    throw new PackageError(
      `${name}: the package needs native modules, but ${runner} does not say which it has (--version --json); pass a runner of this release with --runner <path>`,
    );
  const unmet = unmetModule(needs, modules);
  if (unmet === null) return;
  throw new PackageError(
    `${name}: the package needs native module ${unmet.name} ${unmet.needed} or newer, but ${runner} has ${presentText(unmet)}, so the app would not start; pass a runner built with ${unmet.name} ${unmet.needed} or newer with --runner <path>, or embed a package that does not need it`,
  );
}
