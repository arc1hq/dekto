import { runInNewContext } from "node:vm";
import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  MINIMAL_APP,
  measure,
} from "./bundle.test-helper.js";
import { isDektoError } from "./errors.js";
import { readRepoFile } from "./rust-constants.test-helper.js";

const coded = (code: unknown): Error =>
  Object.assign(new TypeError("refused"), { code });

/** The string literals in the body of each `fn code` of a Rust file. */
function rustCodes(file: string): string[] {
  const bodies = [
    ...readRepoFile(file).matchAll(
      / fn code\(&?self\).*? \{\n(.*?)\n {4}\}\n/gs,
    ),
  ];
  expect(bodies, file).toHaveLength(1);
  return bodies.flatMap(([, body = ""]) =>
    [...body.matchAll(/=> "(\w+)"/g)].flatMap(([, code = ""]) => code),
  );
}

/** Where a code starts: the services' Rust enums, and the prelude for its own. */
const spelled = () => [
  ...new Set(
    [
      "crates/dekto-core/src/host_api.rs",
      "crates/dekto-core/src/alert.rs",
      "crates/dekto-core/src/http.rs",
      "crates/dekto-storage/src/error.rs",
      "crates/dekto-js/src/session/module_calls.rs",
    ]
      .flatMap(rustCodes)
      .concat(
        [
          ...readRepoFile("crates/dekto-js/src/web/body.js").matchAll(
            /coded\(\s*"[^"]*",\s*"(\w+)",?\s*\)/g,
          ),
        ].flatMap(([, code = ""]) => code),
      ),
  ),
];

test("the guard takes every code native and the prelude spell, and no other", () => {
  const codes = spelled();
  expect(codes).toEqual(
    expect.arrayContaining(["connect", "storage_full", "unsupported"]),
  );
  expect(codes.filter((code) => !isDektoError(coded(code)))).toEqual([]);
  const listed = [
    ...readRepoFile("packages/dekto/src/errors.ts").matchAll(
      /^ {2}(\w+): true/gm,
    ),
  ].map(([, code = ""]) => code);
  expect(listed.sort()).toEqual(codes.sort());
});

test("the guard takes an error of another realm", () => {
  const error: unknown = runInNewContext(
    "Object.assign(new TypeError('refused'), { code: 'connect' })",
  );
  expect(error).not.toBeInstanceOf(Error);
  expect(isDektoError(error)).toBe(true);
});

test("the guard refuses what is no error, has no code or has another one", () => {
  for (const value of [
    undefined,
    null,
    "connect",
    // As an Image's onError gives it.
    { code: "not_found" },
    new Error("connect"),
    new DOMException("stopped", "AbortError"),
    coded("ECONNREFUSED"),
    coded("invalid_api_key"),
    coded("constructor"),
    coded(undefined),
    coded(20),
  ])
    expect(isDektoError(value), String(value)).toBe(false);
});

test("the guard stays within its gzip budget and costs nothing when unused", async () => {
  const minimal = await measure(MINIMAL_APP);
  const full = await measure(
    "export { View, render, isDektoError } from './index.ts'",
  );
  expectWithinBudget(
    "errorGuard",
    full.gzip - minimal.gzip,
    `gzip with=${full.gzip} without=${minimal.gzip}`,
  );
  await expectUnused(full, ["errors.ts"], "permission_denied");
});
