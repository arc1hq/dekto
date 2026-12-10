import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import type { FileHandle, Files } from "./files.js";
import type { FilesMember, HostApiErrorCode } from "./host.js";
import { compile, createRealm } from "./realm.test-helper.js";

const code = await compile(`
  import { Files } from "./src/index.ts";
  globalThis.api = { Files };
`);

/** A request the fake member received, as the facade built it. */
type Request = Parameters<FilesMember>[0];

/** An Error carrying a host code, as native constructs one. */
function coded(errorCode: HostApiErrorCode): Error {
  return Object.assign(new Error(`files: ${errorCode}`), { code: errorCode });
}

interface RuntimeOptions {
  /** Whether the host has the member (a runner before host interface 9 lacks it). */
  readonly member?: boolean;
  /**
   * What the member does with a request: return a value or a Promise, or throw, as
   * native admission does synchronously. Resolves `undefined` when absent.
   */
  readonly answer?: (request: Request) => unknown;
}

/** A bundle whose host serves the files member through `answer`. */
function runtime(options: RuntimeOptions = {}) {
  const requests: Request[] = [];
  // One implementation serves every overload of the member's call signature.
  const files = ((request: Request) => {
    requests.push(request);
    const answer = options.answer?.(request);
    return answer instanceof Promise ? answer : Promise.resolve(answer);
  }) as FilesMember;
  const realm = createRealm(code, {
    settle: true,
    services: () => (options.member === false ? {} : { files }),
  });
  return {
    api: (realm.globals.api as { Files: typeof Files }).Files,
    requests,
  };
}

// Handles come from native; a test makes its own.
const handle = 7 as FileHandle;

const bytes = new Uint8Array([1, 2, 3]);

/** Each method, called on `handle`, and the exact request native must get for it. */
const CALLS = [
  {
    name: "readText",
    call: (files: typeof Files) => files.readText(handle),
    request: { op: "read", handle, text: true },
    answer: "text",
  },
  {
    name: "readBytes",
    call: (files: typeof Files) => files.readBytes(handle),
    request: { op: "read", handle, text: false },
    answer: bytes,
  },
  {
    name: "writeText",
    call: (files: typeof Files) => files.writeText(handle, "text"),
    request: { op: "write", handle, text: "text" },
    answer: undefined,
  },
  {
    name: "writeBytes",
    call: (files: typeof Files) => files.writeBytes(handle, bytes),
    request: { op: "write", handle, bytes },
    answer: undefined,
  },
  {
    name: "list",
    call: (files: typeof Files) => files.list(handle),
    request: { op: "list", handle },
    answer: {
      entries: [{ handle: 8, name: "a.png", kind: "file", path: null }],
      total: 3,
    },
  },
] as const;

test.each(CALLS)(
  "$name sends exactly its request and resolves native's answer",
  async ({ call, request, answer }) => {
    const { api, requests } = runtime({ answer: () => answer });
    await expect(call(api)).resolves.toBe(answer);
    expect(requests).toEqual([request]);
    expect(Reflect.ownKeys(requests[0] ?? {})).toEqual(
      Reflect.ownKeys(request),
    );
  },
);

test.each(CALLS)(
  "without the host member $name rejects unavailable",
  async ({ call }) => {
    const { api } = runtime({ member: false });
    await expect(call(api)).rejects.toEqual(
      expect.objectContaining({
        name: "Error",
        code: "unavailable",
        message: "Files: this runner has no file access",
      }),
    );
  },
);

test.each(CALLS)(
  "a synchronous host throw rejects $name with the host's own error",
  async ({ call }) => {
    for (const errorCode of [
      "busy",
      "not_ready",
      "invalid_argument",
      "too_large",
    ] as const) {
      const error = coded(errorCode);
      const { api } = runtime({
        answer: () => {
          throw error;
        },
      });
      // A throw from the call itself would fail here, before expect sees a Promise.
      const result = call(api);
      await expect(result).rejects.toBe(error);
    }
  },
);

test.each(CALLS)(
  "a host rejection reaches the caller of $name as it is",
  async ({ call }) => {
    for (const errorCode of [
      "not_found",
      "permission_denied",
      "not_a_file",
      "io_failed",
    ] as const) {
      const error = coded(errorCode);
      const { api } = runtime({ answer: () => Promise.reject(error) });
      await expect(call(api)).rejects.toBe(error);
    }
  },
);

test("the Files facade stays within its gzip budget and is dropped when unused", async () => {
  const fixed =
    "export { View } from './components.ts'; export { render } from './renderer.ts';";
  const baseline = await measure(fixed, { hostPlugins: false });
  const full = await measure(`${fixed}\nexport { Files } from './files.ts';`, {
    hostPlugins: false,
  });
  expect(baseline.code).not.toContain("no file access");
  expectWithinBudget(
    "filesFacade",
    full.gzip - baseline.gzip,
    `gzip with=${full.gzip} without=${baseline.gzip}`,
  );
  await expectUnused(full, ["files.ts"], "no file access");
});
