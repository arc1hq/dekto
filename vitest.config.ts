import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    // Forks accept the V8 flag; worker threads reject it in execArgv.
    pool: "forks",
    // Node 24 can segfault in Sparkplug's prologue during GC of the VM realms.
    // https://github.com/nodejs/node/issues/62393
    execArgv: ["--no-sparkplug"],
  },
});
