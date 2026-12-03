import { runInNewContext } from "node:vm";
import { gzipSync } from "node:zlib";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { expectWithinBudget } from "./bundle.test-helper.js";
import type { Clipboard } from "./clipboard.js";
import type { Linking } from "./linking.js";

const bundled = await build({
  // Metafile input paths are relative to this: the repository root, whatever the cwd.
  absWorkingDir: new URL("../../..", import.meta.url).pathname,
  stdin: {
    resolveDir: new URL(".", import.meta.url).pathname,
    contents: `import {Clipboard} from './clipboard.ts'; import {Linking} from './linking.ts'; globalThis.api = {Clipboard, Linking};`,
  },
  bundle: true,
  write: false,
  minify: true,
  format: "iife",
  metafile: true,
});
const code = bundled.outputFiles?.[0]?.text ?? "";

type Api = { Clipboard: typeof Clipboard; Linking: typeof Linking };

function setup(roots: number[] = [7], synchronousFailure = true) {
  const calls: unknown[] = [];
  let failure: Error | undefined;
  const host = {
    startup: { roots },
    clipboard(request: { op: string }) {
      calls.push(request);
      if (failure) {
        if (synchronousFailure) throw failure;
        return Promise.reject(failure);
      }
      return Promise.resolve(
        request.op === "get_string" ? "exact\0😀" : undefined,
      );
    },
    linking(request: { op: string }) {
      calls.push(request);
      if (failure) {
        if (synchronousFailure) throw failure;
        return Promise.reject(failure);
      }
      return Promise.resolve(request.op === "can_open_url" ? false : undefined);
    },
  };
  const context = { __dekto: host } as { __dekto: typeof host; api: Api };
  runInNewContext(code, context);
  return {
    api: context.api,
    calls,
    fail(error: Error) {
      failure = error;
    },
  };
}

test("facades forward exact requests without renderer work", async () => {
  const { api, calls } = setup();
  expect(await api.Clipboard.getString()).toBe("exact\0😀");
  expect(await api.Clipboard.setString("\0😀\r\n")).toBeUndefined();
  expect(await api.Linking.openURL("https://example.com")).toBeUndefined();
  expect(await api.Linking.canOpenURL("https://example.com")).toBe(false);
  expect(calls).toEqual([
    { root: 7, op: "get_string" },
    { root: 7, op: "set_string", text: "\0😀\r\n" },
    { root: 7, op: "open_url", url: "https://example.com" },
    { root: 7, op: "can_open_url", url: "https://example.com" },
  ]);
});

for (const errorCode of [
  "busy",
  "too_large",
  "invalid_argument",
  "rate_limited",
  "permission_denied",
  "unavailable",
  "submission",
  "window_closed",
  "stopped",
]) {
  for (const synchronousFailure of [true, false]) {
    test(`${synchronousFailure ? "sync admission" : "async rejection"} preserves ${errorCode}`, async () => {
      const { api, fail } = setup([7], synchronousFailure);
      const error = Object.assign(new Error("generic"), { code: errorCode });
      fail(error);
      for (const call of [
        () => api.Clipboard.getString(),
        () => api.Clipboard.setString("text"),
        () => api.Linking.openURL("https://example.com"),
        () => api.Linking.canOpenURL("https://example.com"),
      ]) {
        let completion: Promise<unknown> | undefined;
        expect(() => {
          completion = call();
        }).not.toThrow();
        await expect(completion).rejects.toBe(error);
        await expect(completion).rejects.toHaveProperty("code", errorCode);
      }
    });
  }
}

for (const roots of [[], [0, 1]]) {
  test(`invalid startup root count ${roots.length} rejects without host call`, async () => {
    const { api, calls } = setup(roots);
    for (const completion of [
      api.Clipboard.getString(),
      api.Clipboard.setString("text"),
      api.Linking.openURL("https://example.com"),
      api.Linking.canOpenURL("https://example.com"),
    ]) {
      await expect(completion).rejects.toHaveProperty("code", "invalid_root");
    }
    expect(calls).toEqual([]);
  });
}

test("service facades add no runtime imports or eager host access", () => {
  expect(Object.keys(bundled.metafile?.inputs ?? {}).sort()).toEqual([
    "<stdin>",
    "packages/dekto/src/clipboard.ts",
    "packages/dekto/src/linking.ts",
  ]);
  expect(() => runInNewContext(code, {})).not.toThrow();
  expectWithinBudget(
    "serviceFacades",
    gzipSync(code).length,
    `Clipboard and Linking gzip of ${code.length} bytes`,
  );
});
