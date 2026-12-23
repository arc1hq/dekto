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
  for (const [name, folder] of [
    ["counter", "examples/counter"],
    ["stall", "examples/stall"],
    ["chat", "examples/chat"],
    ["menu-bar", "examples/menu-bar"],
    ["gallery", "examples/gallery"],
    ["testbench", "testbench"],
  ])
    for (const production of [true, false])
      await bundle({
        entry: fileURLToPath(
          new URL(`../${folder}/src/index.tsx`, import.meta.url),
        ),
        outfile: fileURLToPath(
          new URL(
            `../${folder}/dist/${name}${production ? "" : ".development"}.js`,
            import.meta.url,
          ),
        ),
        production,
      });
}
