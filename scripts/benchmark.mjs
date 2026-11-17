import os from "node:os";
import { performance } from "node:perf_hooks";
import { runInNewContext } from "node:vm";
import { build } from "esbuild";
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
async function loadModule(path) {
  // Bundled, because these sources import sibling modules the bare realm cannot require.
  const result = await build({
    entryPoints: [path],
    bundle: true,
    write: false,
    platform: "neutral",
    format: "cjs",
    define: hostDefines(true),
    plugins: hostPlugins(),
  });
  const module = { exports: {} };
  runInNewContext(result.outputFiles[0].text, {
    module,
    exports: module.exports,
  });
  return module.exports;
}
const after = await loadModule("packages/tansy/src/style.ts");
const { PROTOCOL_VERSION } = await loadModule("packages/tansy/src/protocol.ts");
const before = process.env.TANSY_STYLE_BASELINE
  ? await loadModule(process.env.TANSY_STYLE_BASELINE)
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
      startup: { version: PROTOCOL_VERSION, roots: [0] },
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

// calendar_page (DESIGN §7): the JS emit cost of paging a mounted, controlled
// DateCalendar one month, from render to the drained commit, alternating Nov and Dec
// 2026. Each page must be one batch; its op counts are printed beside the timings.
const calendarBundle = await build({
  stdin: {
    contents: `import React from 'react'; import {createRoot,DateCalendar} from './src/index.ts';
import {enUSLocale} from './src/locale.test-helper.ts';
const root=createRoot(0);
globalThis.locale=enUSLocale;
globalThis.page=(value)=>root.render(React.createElement(DateCalendar,{value}));`,
    resolveDir: `${process.cwd()}/packages/tansy`,
  },
  bundle: true,
  write: false,
  platform: "neutral",
  format: "iife",
  define: hostDefines(true),
  plugins: hostPlugins(),
});
{
  const batches = [];
  const tasks = [];
  // The calendar's midnight timer has a delay; it is held and never run.
  const delayed = new Map();
  let timer = 0;
  const schedule = (callback, delay) => {
    timer++;
    if (delay > 0) delayed.set(timer, callback);
    else tasks.push(callback);
    return timer;
  };
  const globals = {
    __tansy: {
      startup: { version: PROTOCOL_VERSION, roots: [0] },
      acknowledge() {},
      caught() {},
      listen() {},
      commit(batch) {
        batches.push(batch);
      },
      getEnvironment: () => ({
        root: 0,
        revision: 0,
        color_scheme: null,
        titlebar: { style: "standard", height: 0, leading: 0 },
        locale: globals.locale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      }),
      listenEnvironment() {},
    },
    console,
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id) => delayed.delete(id),
    setImmediate: schedule,
    clearImmediate() {},
    queueMicrotask: schedule,
  };
  runInNewContext(calendarBundle.outputFiles[0].text, globals);
  const drain = () => {
    while (tasks.length) tasks.shift()();
  };
  globals.page("2026-11-15");
  drain();
  const samples = [];
  const most = {};
  for (let index = 0; index < 120; index++) {
    batches.length = 0;
    const start = performance.now();
    globals.page(index % 2 === 0 ? "2026-12-15" : "2026-11-15");
    drain();
    const elapsed = performance.now() - start;
    if (batches.length !== 1)
      throw new Error(`calendar_page: ${batches.length} batches in one page`);
    const counts = {};
    for (const op of batches[0].ops) counts[op.op] = (counts[op.op] ?? 0) + 1;
    for (const [kind, count] of Object.entries(counts))
      most[kind] = Math.max(most[kind] ?? 0, count);
    if (index >= 20) samples.push(elapsed);
  }
  samples.sort((left, right) => left - right);
  const median = (samples[49] + samples[50]) / 2;
  const p95 = samples[94];
  const ops = Object.entries(most)
    .map(([kind, count]) => `${count} ${kind}`)
    .join(", ");
  console.log(
    `calendar_page: p50 ${median.toFixed(3)} ms, p95 ${p95.toFixed(3)} ms (target p50 <= 2 ms), ${samples.length} samples; most ops of one page: ${ops}`,
  );
}
