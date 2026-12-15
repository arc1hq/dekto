import { gzipSync } from "node:zlib";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { compileGallery } from "../../../examples/gallery/src/gallery.test-helper.js";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { AlertButton, AlertOptions } from "./alert.js";
import type { AlertRequest, AlertResult } from "./host.js";
import { createRealm } from "./realm.test-helper.js";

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
  let resolve: ((value: AlertResult) => void) | undefined;
  let reject: ((error: Error) => void) | undefined;
  let busy = false;
  const realm = createRealm(code, {
    environmentService: true,
    intrinsics: "own",
    settle: true,
    services: ({ batches }) => ({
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
    }),
  });
  const api = realm.globals.api as Api | undefined;
  if (!api && code === compiled.outputFiles[0]?.text)
    throw new Error("Missing API");
  return {
    api: api as Api,
    host: realm.host,
    requests,
    batches: realm.batches,
    errors: realm.errors,
    caught: realm.caught,
    drain: realm.drain,
    press(node: number) {
      realm.deliver({ kind: "press", node, priority: "discrete" });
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

/** The realm has a `TypeError` of its own, so only the name tells it. */
const TYPE_ERROR = { name: "TypeError" };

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

test("alert throws and show rejects for Busy and invalid input, before host side effects", async () => {
  const runtime = realm();
  for (const [buttons, options] of [
    [[{ text: "OK", isDefault: true }], {}],
    [[{ text: "OK", onPress: 3 }], {}],
    [[], { cancelable: true }],
    [[], { onDismiss: 3 }],
    [new Array(1000), {}],
    [[{ text: "" }], {}],
  ]) {
    const refused = [
      "Title",
      undefined,
      buttons as AlertButton[],
      options as AlertOptions,
    ] as const;
    expect(() => runtime.api.Alert.alert(...refused)).toThrow();
    await expect(runtime.api.Alert.show(...refused)).rejects.toMatchObject(
      TYPE_ERROR,
    );
    expect(runtime.requests).toHaveLength(0);
  }
  runtime.api.Alert.alert("Title");
  expect(() => runtime.api.Alert.alert("Next")).toThrow("Busy");
  await expect(runtime.api.Alert.show("Next")).rejects.toThrow("Busy");
  expect(runtime.requests).toHaveLength(1);
});

test("a destructive style and the place of the preferred button reach the host, and no default does", async () => {
  const runtime = realm();
  for (const [buttons, expected] of [
    [
      [
        { text: "Cancel", style: "cancel" },
        { text: "Delete", style: "destructive" },
      ],
      {
        buttons: [
          { text: "Cancel", style: "cancel" },
          { text: "Delete", style: "destructive" },
        ],
      },
    ],
    [
      [{ text: "Keep" }, { text: "Save", style: "default", isPreferred: true }],
      {
        buttons: [{ text: "Keep" }, { text: "Save", style: "default" }],
        preferred: 1,
      },
    ],
    [
      [{ text: "Save", isPreferred: true }, { text: "Keep" }],
      { buttons: [{ text: "Save" }, { text: "Keep" }], preferred: 0 },
    ],
    [[{ text: "OK", isPreferred: false }], { buttons: [{ text: "OK" }] }],
  ] as const) {
    const promise = runtime.api.Alert.show("Title", undefined, buttons);
    const request = runtime.requests.at(-1);
    expect(request).toEqual({
      root: 0,
      title: "Title",
      level: "info",
      ...expected,
    });
    // Native refuses a `preferred` that is there and undefined.
    expect("preferred" in (request ?? {})).toBe("preferred" in expected);
    runtime.complete({ kind: "button", index: 0 });
    await promise;
  }
});

test("isPreferred is refused on a cancel, a destructive, an unknown or a second button, and unless it is a boolean", async () => {
  const runtime = realm();
  for (const [buttons, message] of [
    [
      [{ text: "Cancel", style: "cancel", isPreferred: true }],
      "Alert button 0: isPreferred",
    ],
    [
      [
        { text: "Keep" },
        { text: "A", style: "destructive", isPreferred: true },
      ],
      "Alert button 1: isPreferred",
    ],
    [
      [{ text: "A", style: "unknown", isPreferred: true }],
      "Alert button 0: isPreferred",
    ],
    [
      [
        { text: "A", isPreferred: true },
        { text: "B", isPreferred: true },
      ],
      "Alert button 1: isPreferred",
    ],
    [[{ text: "A", isPreferred: 1 }], "isPreferred must be a boolean"],
    [[{ text: "A", isPreferred: null }], "isPreferred must be a boolean"],
  ] as const) {
    const refused = [
      "Title",
      undefined,
      buttons as readonly unknown[] as AlertButton[],
    ] as const;
    expect(() => runtime.api.Alert.alert(...refused)).toThrow(message);
    await expect(runtime.api.Alert.show(...refused)).rejects.toMatchObject(
      TYPE_ERROR,
    );
    expect(runtime.requests).toHaveLength(0);
  }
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

test("sole startup root is required before submission", async () => {
  for (const roots of [[], [0, 1]]) {
    const runtime = realm();
    runtime.host.startup.roots = roots;
    expect(() => runtime.api.Alert.alert("Title")).toThrow("exactly one");
    await expect(runtime.api.Alert.show("Title")).rejects.toThrow(
      "exactly one",
    );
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
  // The shipped gallery: production and minified, as compile() builds the test app.
  const runtime = realm(await compileGallery({ minify: true }));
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

test("unknown hidden/symbol fields and malformed facade inputs fail before host submission", async () => {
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
    await expect(
      runtime.api.Alert.show(
        "Title",
        undefined,
        buttons as unknown as AlertButton[],
      ),
    ).rejects.toMatchObject(TYPE_ERROR);
    expect(runtime.requests).toHaveLength(0);
  }
});
