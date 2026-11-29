import {
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  type KeyObject,
  sign,
  verify,
} from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { errorCode, UpdateError } from "./update-manifest.js";

// Ed25519 keys and signatures with Node's own crypto. The private key lives only in its
// file and in this process; nothing here prints it.

/**
 * The text the runner takes as the update key (`tansy_updates::PublicKey::from_base64`):
 * standard base64 with padding of the 32-byte public key, 44 characters.
 */
export function publicKeyText(key: KeyObject): string {
  const { x } = createPublicKey(key).export({ format: "jwk" });
  if (typeof x !== "string")
    throw new UpdateError("the key is not an Ed25519 key");
  return Buffer.from(x, "base64url").toString("base64");
}

/**
 * Generates a key pair, writes the private key to `path` as PKCS#8 PEM readable by its
 * owner only, and returns the public key's text. Never replaces an existing file.
 */
export function generateKey(path: string): string {
  const { privateKey } = generateKeyPairSync("ed25519");
  const pem = privateKey.export({ type: "pkcs8", format: "pem" });
  try {
    // `wx` fails if anything is at `path`, a dangling symlink included.
    writeFileSync(path, pem, { flag: "wx", mode: 0o600 });
  } catch (error) {
    const code = errorCode(error);
    throw new UpdateError(
      code === "EEXIST"
        ? `${path} already exists; keygen never replaces a key`
        : `cannot write ${path} (${code})`,
    );
  }
  return publicKeyText(privateKey);
}

/** Reads the PEM private key at `path`, refused unless it is an Ed25519 key. */
export function readSigningKey(path: string): KeyObject {
  let text: string;
  try {
    text = readFileSync(path, "utf8");
  } catch (error) {
    throw new UpdateError(`cannot read the key ${path} (${errorCode(error)})`);
  }
  let key: KeyObject;
  try {
    key = createPrivateKey(text);
  } catch {
    throw new UpdateError(
      `${path} is not a PEM private key; make one with tansy keygen`,
    );
  }
  if (key.asymmetricKeyType !== "ed25519")
    throw new UpdateError(
      `${path} is not an Ed25519 key (${key.asymmetricKeyType ?? "unknown type"}); make one with tansy keygen`,
    );
  return key;
}

/**
 * The text of `manifest.sig` for `manifest`'s exact bytes: the 64-byte Ed25519 signature
 * in standard base64 with padding, on one line ending in a newline. The signature is
 * checked against the public key before it is returned.
 */
export function signatureText(manifest: Uint8Array, key: KeyObject): string {
  const signature = sign(null, manifest, key);
  if (!verify(null, manifest, createPublicKey(key), signature))
    throw new UpdateError(
      "the new signature does not verify; nothing was written",
    );
  return `${signature.toString("base64")}\n`;
}
