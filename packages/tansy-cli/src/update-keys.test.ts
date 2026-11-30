import { createPublicKey, type KeyObject, verify } from "node:crypto";
import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { ConfigError, parseConfig } from "./config.js";
import { publicKeyFromText, signatureVerifies } from "./update-keys.js";
import { UpdateError } from "./update-manifest.js";
import { UPDATE_KEY_RULE } from "./update-settings.js";

// fixtures/updates/ed25519.json states the runner's verdict on each key and signature
// (crates/tansy-updates/src/trust/vector_tests.rs checks the runner against it). Node's
// Ed25519 is cofactorless and checks neither the key nor R for small order, so without
// the CLI's own checks it would call good what the runner refuses.

interface KeyVector {
  readonly about: string;
  readonly key: string;
  readonly runner: "point" | "weak" | "not a point";
}

interface SignatureVector {
  readonly about: string;
  readonly key: string;
  readonly signature: string;
  readonly lax: boolean;
  readonly runner: boolean;
}

const VECTORS: {
  readonly message: string;
  readonly keys: readonly KeyVector[];
  readonly signatures: readonly SignatureVector[];
} = JSON.parse(
  readFileSync(
    new URL("../../../fixtures/updates/ed25519.json", import.meta.url),
    "utf8",
  ),
);

const MESSAGE = Buffer.from(VECTORS.message);

/** The runner's reason for each refused class, as `KeyError` words it. */
const KEY_PROBLEMS = {
  weak: "is a weak Ed25519 key",
  "not a point": "is not an Ed25519 public key",
} as const;

/** The key `text` names, imported as Node imports any 32 bytes, with no check of its own. */
function rawKey(text: string): KeyObject {
  return createPublicKey({
    key: {
      kty: "OKP",
      crv: "Ed25519",
      x: Buffer.from(text, "base64").toString("base64url"),
    },
    format: "jwk",
  });
}

describe("the CLI takes a key as the runner does", () => {
  test("the fixture has a key of every class", () => {
    expect(new Set(VECTORS.keys.map(({ runner }) => runner))).toEqual(
      new Set(["point", "weak", "not a point"]),
    );
  });

  for (const { about, key, runner } of VECTORS.keys)
    test(`${about}: ${runner}`, () => {
      if (runner === "point") {
        expect(publicKeyFromText(key).asymmetricKeyType).toBe("ed25519");
        expect(parseConfig({ updates: { key } })).toEqual({
          updates: { key },
        });
        return;
      }
      const problem = KEY_PROBLEMS[runner];
      expect(() => publicKeyFromText(key)).toThrow(
        new UpdateError(`the update key ${problem}`),
      );
      expect(() => parseConfig({ updates: { key } })).toThrow(
        new ConfigError(
          `package.json "tansy".updates.key ${problem}; it must be ${UPDATE_KEY_RULE}`,
        ),
      );
    });
});

describe("the CLI verifies a signature as the runner does", () => {
  test("the fixture has a signature each way, and one only a lax check accepts", () => {
    const verdicts = VECTORS.signatures.map(({ lax, runner }) => [lax, runner]);
    expect(verdicts).toContainEqual([true, true]);
    expect(verdicts).toContainEqual([false, false]);
    expect(verdicts).toContainEqual([true, false]);
  });

  for (const { about, key, signature, lax, runner } of VECTORS.signatures)
    test(`${about}: ${runner ? "verifies" : "does not verify"}`, () => {
      // Node alone, which the CLI's checks must make as strict as the runner. Node never
      // accepts what even a lax (cofactorless) check refuses; a stricter Node may refuse
      // more, so this does not pin today's OpenSSL leniency.
      const nodeVerifies = verify(
        null,
        MESSAGE,
        rawKey(key),
        Buffer.from(signature, "base64"),
      );
      expect(lax || !nodeVerifies).toBe(true);
      expect(
        signatureVerifies(MESSAGE, Buffer.from(`${signature}\n`), rawKey(key)),
      ).toBe(runner ? "verifies" : "does not verify");
    });
});
