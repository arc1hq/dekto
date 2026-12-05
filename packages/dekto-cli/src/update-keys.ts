import {
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  type KeyObject,
  sign,
  verify,
} from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { pointClass } from "./ed25519-point.js";
import { errorCode } from "./fs-errors.js";
import { UpdateError } from "./update-manifest.js";
import { isUpdateKey, updateKeyPointProblem } from "./update-settings.js";

// Ed25519 keys and signatures with Node's own crypto. The private key lives only in its
// file and in this process; nothing here prints it. Node's verification is cofactorless and
// lax about small-order points, so the checks the runner's `verify_strict` adds are made
// here (ed25519-point.ts).

/**
 * The text the runner takes as the update key (`dekto_updates::PublicKey::from_base64`):
 * standard base64 with padding of the 32-byte public key, 44 characters.
 */
export function publicKeyText(key: KeyObject): string {
  return publicKeyBytes(key).toString("base64");
}

/** The 32 bytes of an Ed25519 key's public point, from a private or a public key. */
function publicKeyBytes(key: KeyObject): Buffer {
  const { x } = (key.type === "public" ? key : createPublicKey(key)).export({
    format: "jwk",
  });
  if (typeof x !== "string")
    throw new UpdateError("the key is not an Ed25519 key");
  return Buffer.from(x, "base64url");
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
      `${path} is not a PEM private key; make one with dekto keygen`,
    );
  }
  if (key.asymmetricKeyType !== "ed25519")
    throw new UpdateError(
      `${path} is not an Ed25519 key (${key.asymmetricKeyType ?? "unknown type"}); make one with dekto keygen`,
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

/** The most bytes `manifest.sig` holds: 88 base64 characters and one `\n`. */
export const MAX_SIGNATURE_BYTES = 89;

/**
 * The public key `text` names, in the form {@link publicKeyText} writes and the runner
 * takes; refused unless it is exactly that form and a point the runner takes: on the curve
 * and not of small order.
 */
export function publicKeyFromText(text: string): KeyObject {
  if (!isUpdateKey(text))
    throw new UpdateError(
      "the update key is not the base64 of 32 bytes that dekto keygen prints",
    );
  const problem = updateKeyPointProblem(text);
  if (problem !== null) throw new UpdateError(`the update key ${problem}`);
  const x = Buffer.from(text, "base64").toString("base64url");
  try {
    return createPublicKey({
      key: { kty: "OKP", crv: "Ed25519", x },
      format: "jwk",
    });
  } catch {
    throw new UpdateError("the update key is not an Ed25519 public key");
  }
}

/**
 * Whether `signature`, the bytes of a `manifest.sig`, is in the one form the runner reads
 * (the 64-byte signature as padded standard base64, 88 characters, and at most one `\n`)
 * and verifies `manifest`'s exact bytes under `key` as the runner's `verify_strict` does:
 * neither the key nor R may have small order, which Node does not check (it refuses a
 * non-canonical S and R itself). Node decodes base64 leniently, so the text must also be
 * what the decoded bytes encode to.
 */
export function signatureVerifies(
  manifest: Uint8Array,
  signature: Uint8Array,
  key: KeyObject,
): "verifies" | "malformed" | "does not verify" {
  const text = Buffer.from(signature).toString("latin1");
  const line = text.endsWith("\n") ? text.slice(0, -1) : text;
  const bytes = Buffer.from(line, "base64");
  if (
    !/^[A-Za-z0-9+/]{86}==$/.test(line) ||
    bytes.byteLength !== 64 ||
    bytes.toString("base64") !== line
  )
    return "malformed";
  if (
    pointClass(publicKeyBytes(key)) !== "point" ||
    pointClass(bytes.subarray(0, 32)) !== "point"
  )
    return "does not verify";
  return verify(null, manifest, key, bytes) ? "verifies" : "does not verify";
}
