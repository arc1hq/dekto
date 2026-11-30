import type { UpdateSettings } from "./config.js";
import { PackageError } from "./macos-bundle.js";
import { publicKeyFromText } from "./update-keys.js";
import { UpdateError } from "./update-manifest.js";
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
