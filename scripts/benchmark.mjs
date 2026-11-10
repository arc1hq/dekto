import { readFile } from "node:fs/promises";
import os from "node:os";
import { performance } from "node:perf_hooks";
import { runInNewContext } from "node:vm";
import { build, transform } from "esbuild";
import { hostDefines, hostPlugins } from "./bundle.mjs";

console.log(
  `${os.platform()} ${os.arch()}, ${os.cpus()[0]?.model}, Node ${process.version}`,
);
const button = {
  paddingHorizontal: 20,
  paddingVertical: 12,
  backgroundColor: "#4169e1",
  borderRadius: 8,
};
const layout = {
  flexDirection: "row",
  justifyContent: "space-between",
  alignItems: "center",
  gap: 8,
  padding: 12,
  margin: 2,
  width: "50%",
  height: 40,
  flexGrow: 1,
  borderWidth: 1,
  borderRadius: 4,
  opacity: 0.9,
};
async function loadStyle(path) {
  const result = await transform(await readFile(path, "utf8"), {
    loader: "ts",
    format: "cjs",
    define: hostDefines(true),
  });
  const module = { exports: {} };
  runInNewContext(result.code, { module, exports: module.exports });
  return module.exports;
}
const after = await loadStyle("packages/tansy/src/style.ts");
const before = process.env.TANSY_STYLE_BASELINE
  ? await loadStyle(process.env.TANSY_STYLE_BASELINE)
  : undefined;
for (const [version, api] of [
  ["before", before],
  ["after", after],
]) {
  if (!api) continue;
  for (const [name, style] of [
    ["button", button],
    ["layout12", layout],
  ]) {
    for (const cached of [false, true]) {
      const input = cached ? api.StyleSheet.create({ style }).style : style;
      for (let iteration = 0; iteration < 10000; iteration++)
        api.normalizeStyle(input, "View");
      const start = performance.now();
      for (let iteration = 0; iteration < 100000; iteration++)
        api.normalizeStyle(input, "View");
      console.log(
        `style ${version} ${name} ${cached ? "registered" : "inline"}: ${((performance.now() - start) * 10).toFixed(0)} ns/call`,
      );
    }
  }
}
const result = await build({
  stdin: {
    contents: `import React from 'react'; import {createRoot,View,Text} from './src/index.ts';
const root=createRoot(0); const h=React.createElement;
globalThis.show=(values,hidden=false)=>root.render(h(View,{hidden},values.map(value=>h(View,{key:value},h(Text,null,String(value))))));
globalThis.visibility=(count,hidden)=>root.render(h(View,{hidden},Array.from({length:count-1},(_,index)=>h(View,{key:index}))));`,
    resolveDir: `${process.cwd()}/packages/tansy`,
  },
  bundle: true,
  write: false,
  platform: "neutral",
  format: "iife",
  define: hostDefines(true),
  plugins: hostPlugins(),
});
for (const count of [1000, 10000]) {
  let opCount = 0;
  const tasks = [];
  const schedule = (callback) => {
    tasks.push(callback);
    return tasks.length;
  };
  const globals = {
    __tansy: {
      startup: { version: 6, roots: [0] },
      acknowledge() {},
      listen() {},
      commit(batch) {
        opCount += batch.ops.length;
      },
    },
    console,
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout() {},
    setImmediate: schedule,
    clearImmediate() {},
    queueMicrotask: schedule,
  };
  runInNewContext(result.outputFiles[0].text, globals);
  const drain = () => {
    while (tasks.length) tasks.shift()();
  };
  const values = Array.from({ length: count }, (_, index) => index);
  function measure(name, callback) {
    opCount = 0;
    const start = performance.now();
    callback();
    console.log(
      `renderer ${count} ${name}: ${(performance.now() - start).toFixed(3)} ms, ${opCount} ops`,
    );
  }
  const show = (rows, hidden = false) => {
    globals.show(rows, hidden);
    drain();
  };
  measure("mount", () => show(values));
  measure("append", () => show([...values, count]));
  show(values);
  measure("remove-first", () => show(values.slice(1)));
  show(values);
  measure("reverse", () => show(values.toReversed()));
  globals.visibility(count, false);
  drain();
  measure("hide", () => {
    globals.visibility(count, true);
    drain();
  });
  measure("reveal", () => {
    globals.visibility(count, false);
    drain();
  });
  show(values);
  measure("remove-all-one-commit-at-a-time", () => {
    for (let remaining = count - 1; remaining >= 0; remaining--)
      show(values.slice(0, remaining));
  });
}
