import { realpathSync } from "node:fs";
import { join } from "node:path";
import { transformSync } from "oxc-transform";
import {
  type AppFiles,
  type BuildSettings,
  buildApp,
} from "./refresh-app.test-helper.js";
import { RefreshCompiler } from "./refresh-compile.js";
import {
  patchScript,
  type RefreshBuild,
  type RefreshScript,
  refreshBuild,
} from "./refresh-link.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

/** Where a {@link LinkedApp} starts. */
export const ENTRY = "src/index.ts";

/** An app without Dekto, and its builds. Its code has the global `log`. */
export class LinkedApp {
  readonly directory: string;
  readonly #compiler: RefreshCompiler;
  #builds = 0;

  /** In `below`, a path below a fresh directory. */
  constructor(files: AppFiles, below = "") {
    this.directory = join(realpathSync(temporaryDirectory()), below);
    writeFiles(this.directory, {
      "package.json": '{"type":"module"}',
      ...files,
    });
    this.#compiler = new RefreshCompiler({
      app: this.directory,
      dekto: join(this.directory, "linked/dekto"),
      transform: transformSync,
    });
  }

  /** Writes `edit` and builds. */
  async built(edit: AppFiles = {}, settings: Partial<BuildSettings> = {}) {
    writeFiles(this.directory, edit);
    this.#builds += 1;
    return buildApp(this.directory, this.#compiler, {
      build: this.#builds,
      entry: ENTRY,
      ...settings,
    });
  }

  /** Writes `edit` and builds what scripts are written of. */
  async build(edit: AppFiles = {}, settings: Partial<BuildSettings> = {}) {
    return refreshBuild(await this.built(edit, settings));
  }
}

/** The patch of a save that must not need a reload. */
export function patchOf(
  build: RefreshBuild,
  full: RefreshBuild,
): RefreshScript {
  const patch = patchScript(build, full);
  if ("reload" in patch) throw new Error(`${patch.module} ${patch.reload}`);
  return patch;
}
