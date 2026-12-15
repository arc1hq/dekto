import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

/** Appends every request for oxc-transform or its native package to the file LOADS names. */
const HOOK = `
import { appendFileSync } from "node:fs";
import { registerHooks } from "node:module";
registerHooks({
  resolve(specifier, context, next) {
    if (/^@?oxc-transform(?:\\/|$)/.test(specifier))
      appendFileSync(process.env.OXC_LOADS, specifier + "\\n");
    return next(specifier, context);
  },
});
`;

/**
 * What a Node process started with `environment` asks of oxc-transform, by `import` or
 * `require`, whether it then finds it or not.
 */
export function recordOxcLoads() {
  const directory = temporaryDirectory();
  const hook = join(directory, "hook.mjs");
  const loads = join(directory, "loads");
  writeFileSync(hook, HOOK);
  return {
    environment: {
      NODE_OPTIONS: `--import=${pathToFileURL(hook).href}`,
      OXC_LOADS: loads,
    },
    /** In the order they were made. */
    loads: () =>
      existsSync(loads)
        ? readFileSync(loads, "utf8").trimEnd().split("\n")
        : [],
  };
}
