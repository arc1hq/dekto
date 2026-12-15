import { fileURLToPath } from "node:url";
import {
  bundle,
  hostDefines,
  hostPlugins,
  patchReconciler,
  RECONCILER_PATCH_BASE,
} from "../packages/dekto-cli/src/bundler.ts";

export {
  bundle,
  hostDefines,
  hostPlugins,
  patchReconciler,
  RECONCILER_PATCH_BASE,
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  for (const example of ["counter", "stall", "gallery", "chat", "menu-bar"])
    for (const production of [true, false])
      await bundle({
        entry: fileURLToPath(
          new URL(`../examples/${example}/src/index.tsx`, import.meta.url),
        ),
        outfile: fileURLToPath(
          new URL(
            `../examples/${example}/dist/${example}${production ? "" : ".development"}.js`,
            import.meta.url,
          ),
        ),
        production,
      });
}
