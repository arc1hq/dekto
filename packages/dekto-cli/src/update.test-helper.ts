import { createPrivateKey, type KeyObject } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

// Test only. The seed below is public, so anyone can sign with it: no runner may ever
// trust its public key. It equals TEST_SEED in crates/dekto-updates/src/test_support.rs,
// so both suites sign with one key. No real key exists in the repository.

/** The fixed Ed25519 seed every update test signs with. */
export const TEST_SEED = Buffer.alloc(32, 0x5a);

/** PKCS#8 DER of an Ed25519 private key, up to its 32-byte seed (RFC 8410). */
const PKCS8_ED25519_PREFIX = Buffer.from(
  "302e020100300506032b657004220420",
  "hex",
);

/** The test-only private key made from {@link TEST_SEED}. */
export function testSigningKey(): KeyObject {
  return createPrivateKey({
    key: Buffer.concat([PKCS8_ED25519_PREFIX, TEST_SEED]),
    format: "der",
    type: "pkcs8",
  });
}

/** Writes the test-only private key as PEM into `directory` and returns its path. */
export function writeTestKey(directory: string): string {
  const path = join(directory, "test-key.pem");
  writeFileSync(
    path,
    testSigningKey().export({ type: "pkcs8", format: "pem" }),
  );
  return path;
}

/** A 1 by 1 PNG, the one asset of the fixture package. */
export const PIXEL_PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);

/** Writes files below `root`, creating their directories. */
export function writeFiles(
  root: string,
  files: Readonly<Record<string, string | Uint8Array>>,
): void {
  for (const [path, contents] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), contents);
  }
}
