import { execFileSync } from "node:child_process";
import { rmSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

// The published package is JavaScript and declarations: Node refuses to strip types inside
// node_modules, and an app's tsc would check `.ts` sources there under the app's options
// (the sources need Node's types). tsconfig.build.json compiles only what src/index.ts
// reaches, so no test, test helper or type test is in dist, and writes no source maps,
// which would name this machine's paths. In the repository everything imports src.

const directory = fileURLToPath(new URL(".", import.meta.url));
// A file that is gone from the sources must not stay in the package.
rmSync(new URL("./dist", import.meta.url), { recursive: true, force: true });
try {
  execFileSync(
    process.execPath,
    [
      createRequire(import.meta.url).resolve("typescript/bin/tsc"),
      "-p",
      "tsconfig.build.json",
    ],
    { cwd: directory, stdio: "inherit" },
  );
} catch {
  // tsc has printed why; a failed build must stop `pnpm pack`.
  process.exitCode = 1;
}
