import { runInNewContext } from "node:vm";
import { gzipSync } from "node:zlib";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { AlertButton, AlertOptions } from "./alert.js";
import type { AlertRequest, AlertResult, ServiceHost } from "./host.js";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";
import { enUSLocale } from "./locale.test-helper.js";

async function compile(contents: string) {
  return build({
    stdin: {
      contents,
      resolveDir: new URL("..", import.meta.url).pathname,
      loader: "tsx",
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    minify: true,
    metafile: true,
    define: hostDefines(true),
    plugins: hostPlugins(),
  });
}
const compiled = await compile(`
import React, {useState} from 'react';
import {Alert, createRoot, Text} from './src/index.ts';
const root = createRoot(0);
let update;
function App() { const [value,setValue]=useState('before'); update=setValue; return <Text>{value}</Text>; }
root.render(<App/>);
globalThis.api={Alert, update: () => update('after')};
`);
interface Api {
  Alert: {
    show(
      title: string,
      message?: string,
      buttons?: readonly AlertButton[],
      options?: AlertOptions,
    ): Promise<AlertResult>;
    alert(
      title: string,
      message?: string,
      buttons?: readonly AlertButton[],
      options?: AlertOptions,
    ): void;
  };
  update(): void;
}
function realm(code = compiled.outputFiles[0]?.text ?? "") {
  const requests: AlertRequest[] = [];
  const batches: Batch[] = [];
  const errors: unknown[] = [];
  const caught: unknown[] = [];
  const tasks = new Map<number, () => void>();
  let nextTask = 0;
  let resolve: ((value: AlertResult) => void) | undefined;
  let reject: ((error: Error) => void) | undefined;
  let busy = false;
  let receivers: Parameters<ServiceHost["listen"]>[0] | undefined;
  const host: Pick<
    ServiceHost,
    | keyof import("./host.js").Host
    | "alert"
    | "getEnvironment"
    | "listenEnvironment"
  > = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: null,
        titlebar: { style: "standard" as const, height: 0, leading: 0 },
        locale: enUSLocale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      },
      version: PROTOCOL_VERSION,
      roots: [0],
    },
    getEnvironment: () => host.startup.environment,
    listenEnvironment() {},
    acknowledge() {},
    listen(handlers) {
      receivers = handlers;
    },
    caught(error) {
      caught.push(error);
    },
    commit(batch) {
      batches.push(batch);
    },
    alert(request) {
      if (busy) throw new Error("Busy");
      if (!request.title || request.buttons.some((button) => !button.text))
        throw new TypeError("invalid input");
      requests.push(request);
      busy = true;
      return new Promise((accept, fail) => {
        resolve = accept;
        reject = fail;
      });
    },
  };
  const schedule = (task: () => void) => {
    tasks.set(++nextTask, task);
    return nextTask;
  };
  const globals = {
    __tansy: host,
    console: {
      error: (...args: unknown[]) => errors.push(args),
      log() {},
      warn() {},
    },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id: number) => tasks.delete(id),
    setImmediate: schedule,
    clearImmediate: (id: number) => tasks.delete(id),
    queueMicrotask: schedule,
    api: undefined as Api | undefined,
  };
  runInNewContext(code, globals);
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Tasks did not settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  drain();
  const api = globals.api;
  if (!api && code === compiled.outputFiles[0]?.text)
    throw new Error("Missing API");
  return {
    api: api as Api,
    host,
    requests,
    batches,
    errors,
    caught,
    drain,
    press(node: number) {
      receivers?.event({ kind: "press", node, priority: "discrete" });
    },
    complete(result: AlertResult) {
      busy = false;
      resolve?.(result);
    },
    fail(error: Error) {
      busy = false;
      reject?.(error);
    },
  };
}

test.each([{ buttons: undefined }, { buttons: [] }])(
  "default buttons normalize %j without emitting batches",
  async ({ buttons }) => {
    const runtime = realm();
    const before = runtime.batches.length;
    const promise = runtime.api.Alert.show("Title", undefined, buttons);
    expect(runtime.requests).toEqual([
      { root: 0, title: "Title", buttons: [{ text: "OK" }], level: "info" },
    ]);
    runtime.complete({ kind: "button", index: 0 });
    await expect(promise).resolves.toEqual({ kind: "button", index: 0 });
    expect(runtime.batches).toHaveLength(before);
  },
);

test("selected cancel invokes only its snapshot callback and flushes before show resolves", async () => {
  const runtime = realm();
  const calls: string[] = [];
  const buttons = [
    { text: "Continue", onPress: () => calls.push("continue") },
    {
      text: "Cancel",
      style: "cancel" as const,
      onPress: () => {
        calls.push("cancel");
        runtime.api.update();
      },
    },
  ];
  const before = runtime.batches.length;
  const promise = runtime.api.Alert.show("Title", "Message", buttons, {
    level: "warning",
    onDismiss: () => calls.push("dismiss"),
  });
  buttons[1] = {
    text: "Changed",
    style: "cancel",
    onPress: () => calls.push("changed"),
  };
  expect(runtime.requests[0]?.buttons).toEqual([
    { text: "Continue" },
    { text: "Cancel", style: "cancel" },
  ]);
  runtime.complete({ kind: "button", index: 1 });
  await promise;
  expect(calls).toEqual(["cancel"]);
  expect(runtime.batches).toHaveLength(before + 1);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("after");
});

test.each(["window_closed", "native_cancelled"] as const)(
  "%s calls onDismiss only",
  async (reason) => {
    const runtime = realm();
    const calls: string[] = [];
    const promise = runtime.api.Alert.show(
      "Title",
      undefined,
      [{ text: "OK", onPress: () => calls.push("press") }],
      { onDismiss: () => calls.push("dismiss") },
    );
    runtime.complete({ kind: "dismissed", reason });
    await promise;
    expect(calls).toEqual(["dismiss"]);
  },
);

test("Busy and invalid input throw synchronously before host side effects", () => {
  const runtime = realm();
  for (const [buttons, options] of [
    [[{ text: "OK", isPreferred: true }], {}],
    [[{ text: "OK", onPress: 3 }], {}],
    [[], { cancelable: true }],
    [[], { onDismiss: 3 }],
    [new Array(1000), {}],
    [[{ text: "" }], {}],
  ]) {
    expect(() =>
      runtime.api.Alert.show(
        "Title",
        undefined,
        buttons as AlertButton[],
        options as AlertOptions,
      ),
    ).toThrow();
    expect(runtime.requests).toHaveLength(0);
  }
  runtime.api.Alert.alert("Title");
  expect(() => runtime.api.Alert.show("Next")).toThrow("Busy");
  expect(runtime.requests).toHaveLength(1);
});

test.each(["submission", "invalid_button"])(
  "%s errors reject show or call onError; missing onError logs once",
  async (code) => {
    const runtime = realm();
    const error = Object.assign(new Error(code), { code });
    const promise = runtime.api.Alert.show("Title");
    runtime.fail(error);
    await expect(promise).rejects.toBe(error);
    const failures: Error[] = [];
    expect(
      runtime.api.Alert.alert("Title", undefined, undefined, {
        onError: (error) => failures.push(error),
      }),
    ).toBeUndefined();
    runtime.fail(error);
    await Promise.resolve();
    await Promise.resolve();
    expect(failures).toEqual([error]);
    runtime.api.Alert.alert("Title");
    runtime.fail(error);
    await Promise.resolve();
    await Promise.resolve();
    expect(runtime.errors).toHaveLength(1);
  },
);

test("throwing callback rejects show, reports alert, and never wedges next admission", async () => {
  const runtime = realm();
  const failure = new Error("callback");
  const buttons = [
    {
      text: "OK",
      onPress() {
        throw failure;
      },
    },
  ];
  const promise = runtime.api.Alert.show("Title", undefined, buttons);
  runtime.complete({ kind: "button", index: 0 });
  await expect(promise).rejects.toBe(failure);
  runtime.api.Alert.alert("Title", undefined, buttons);
  runtime.complete({ kind: "button", index: 0 });
  await Promise.resolve();
  await Promise.resolve();
  expect(runtime.caught).toContain(failure);
  expect(runtime.errors).toHaveLength(1);
  runtime.api.Alert.alert("Next");
  expect(runtime.requests).toHaveLength(3);
});

test("callback may open the next alert before public Promise settlement", async () => {
  const runtime = realm();
  const promise = runtime.api.Alert.show("First", undefined, [
    {
      text: "Next",
      onPress() {
        runtime.api.Alert.alert("Second");
      },
    },
  ]);
  runtime.complete({ kind: "button", index: 0 });
  await promise;
  expect(runtime.requests.map((request) => request.title)).toEqual([
    "First",
    "Second",
  ]);
});

test("sole startup root is required before submission", () => {
  for (const roots of [[], [0, 1]]) {
    const runtime = realm();
    runtime.host.startup.roots = roots;
    expect(() => runtime.api.Alert.show("Title")).toThrow("exactly one");
    expect(runtime.requests).toHaveLength(0);
  }
});

test("forced facade bundle reaches only declared runtime modules", async () => {
  const result = await compile(
    `import {Alert} from './src/index.ts'; globalThis.forcedAlert = Alert;`,
  );
  const imports = Object.keys(result.metafile.inputs).filter((path) =>
    path.includes("node_modules/"),
  );
  expect(imports.length).toBeGreaterThan(0);
  expect(
    imports.every((path) =>
      /node_modules\/(react|react-reconciler|scheduler)\//.test(path),
    ),
  ).toBe(true);
  const code = result.outputFiles[0]?.text ?? "";
  expect(code).not.toContain("zod");
  console.log(
    `Forced Alert bundle: ${Buffer.byteLength(code)} bytes, gzip ${gzipSync(code).length} bytes`,
  );
});

test("gallery Alert card sends all three specimens to the host and displays the last result", async () => {
  const gallery = await compile(
    `import '../../examples/gallery/src/index.tsx';`,
  );
  const runtime = realm(gallery.outputFiles[0]?.text);
  const operations = runtime.batches.flatMap((batch) => batch.ops);
  const parents = new Map<number, number>();
  for (const operation of operations) {
    if (operation.op === "append" || operation.op === "insert")
      parents.set(operation.child, operation.parent);
  }
  for (const [label, title, level, count, index] of [
    ["Info alert", "Information", "info", 1, 0],
    ["Warning alert", "Warning", "warning", 2, 1],
    ["Three-button alert", "Save changes?", "info", 3, 2],
  ] as const) {
    const text = operations.find(
      (operation) =>
        operation.op === "create" &&
        typeof operation.kind === "object" &&
        "raw" in operation.kind &&
        operation.kind.raw === label,
    );
    if (!text || !("id" in text)) throw new Error(`Missing ${label}`);
    const textNode = parents.get(text.id);
    const button = textNode === undefined ? undefined : parents.get(textNode);
    if (button === undefined) throw new Error(`Missing button for ${label}`);
    const before = runtime.batches.length;
    runtime.press(button);
    expect(runtime.requests.at(-1)).toMatchObject({
      title,
      level,
    });
    expect(runtime.requests.at(-1)?.buttons).toHaveLength(count);
    expect(runtime.batches).toHaveLength(before);
    runtime.complete({ kind: "button", index });
    await Promise.resolve();
    await Promise.resolve();
  }
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Last result: Draft: Cancel",
  );
  expect(runtime.errors).toEqual([]);
});

test("callback facade snapshots onError once and reports throwing error handlers", async () => {
  const runtime = realm();
  let reads = 0;
  const failure = new Error("onError failed");
  runtime.api.Alert.alert("Title", undefined, undefined, {
    get onError() {
      reads++;
      return () => {
        throw failure;
      };
    },
  });
  runtime.fail(new Error("submission"));
  await Promise.resolve();
  await Promise.resolve();
  expect(reads).toBe(1);
  expect(runtime.caught).toContain(failure);
  expect(runtime.errors).toHaveLength(1);
  runtime.api.Alert.alert("Next");
  expect(runtime.requests).toHaveLength(2);
});

test("unknown hidden/symbol fields and malformed facade inputs fail before host submission", () => {
  const runtime = realm();
  const invalidOptions: unknown[] = [
    null,
    [],
    { onError: 1 },
    Object.defineProperty({}, "cancelable", { value: true }),
    { [Symbol("extra")]: 1 },
  ];
  for (const options of invalidOptions) {
    expect(() =>
      runtime.api.Alert.alert(
        "Title",
        undefined,
        undefined,
        options as AlertOptions,
      ),
    ).toThrow();
    expect(runtime.requests).toHaveLength(0);
  }
  for (const buttons of [
    null,
    {},
    [null],
    [["OK"]],
    [{ text: "OK", [Symbol("extra")]: 1 }],
  ]) {
    expect(() =>
      runtime.api.Alert.show(
        "Title",
        undefined,
        buttons as unknown as AlertButton[],
      ),
    ).toThrow();
    expect(runtime.requests).toHaveLength(0);
  }
});
