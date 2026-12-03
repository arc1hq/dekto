// The rules of a packaged app's update settings, `"dekto".updates`, as the runner reads
// them from launch.json (crates/dekto-runner/src/packaged.rs): the key by
// `PublicKey::from_base64`, which also refuses a key off the curve or of small order, the
// source by `--update-source`'s parser with a directory that must be absolute. The URL
// rules mirror `HttpsSource::new` in crates/dekto-updates/src/https.rs, so `dekto package`
// never writes settings the runner refuses at launch.

import { pointClass } from "./ed25519-point.js";

/** What `"dekto".updates.key` must be, for messages. */
export const UPDATE_KEY_RULE =
  "the public key dekto keygen printed: 44 characters of standard base64 with padding";

/** What `"dekto".updates.source` must be, for messages. */
export const UPDATE_SOURCE_RULE =
  "an absolute directory or an https:// URL, as the runner's --update-source takes it";

/**
 * Whether `text` is the canonical padded standard base64 of 32 bytes, the form the runner
 * takes an update key in. Node decodes base64 leniently, so the text must also be what the
 * decoded bytes encode to.
 */
export function isUpdateKey(text: string): boolean {
  if (!/^[A-Za-z0-9+/]{43}=$/.test(text)) return false;
  const bytes = Buffer.from(text, "base64");
  return bytes.byteLength === 32 && bytes.toString("base64") === text;
}

/**
 * Why the runner refuses `text`, which {@link isUpdateKey} accepts, as an Ed25519 public
 * key (`KeyError::NotAPoint` or `KeyError::Weak`), worded as the runner words it, or `null`
 * if it takes the key. dekto keygen never prints a key either refuses.
 */
export function updateKeyPointProblem(text: string): string | null {
  switch (pointClass(Buffer.from(text, "base64"))) {
    case "not a point":
      return "is not an Ed25519 public key";
    case "weak":
      return "is a weak Ed25519 key";
    case "point":
      return null;
  }
}

/** Why `source` cannot be a packaged app's update source, or `null` if it can. */
export function updateSourceProblem(source: string): string | null {
  if (source === "") return "is empty";
  if (source.includes("\0")) return "holds a NUL character";
  // JSON.stringify escapes a lone surrogate, and the runner's decoder refuses the escape.
  if (!source.isWellFormed())
    return "is not well-formed Unicode, so the runner cannot read it";
  // As the runner tells a URL from a directory: `<scheme>://`, RFC 3986's scheme.
  const scheme = /^([A-Za-z][A-Za-z0-9+.-]*):\/\//.exec(source)?.[1];
  if (scheme === undefined)
    return source.startsWith("/")
      ? null
      : "is a relative directory; a packaged app's working directory is wherever it was started from";
  if (scheme.toLowerCase() !== "https")
    return "is a URL that is not https://; no other URL scheme is supported";
  return urlProblem(source.slice(scheme.length + "://".length));
}

/** `HttpsSource::new`'s rules for what follows `https://`. */
function urlProblem(rest: string): string | null {
  if (rest.includes("#")) return "must not have a fragment";
  if (rest.includes("?")) return "must not have a query";
  const slash = rest.indexOf("/");
  const authority = slash === -1 ? rest : rest.slice(0, slash);
  const path = slash === -1 ? "" : rest.slice(slash);
  if (authority.includes("@")) return "must not name a user";
  const host = hostAndPort(authority);
  if (host === null) return "must name a host";
  if (host.port !== null && !isPort(host.port))
    return "must have a port from 1 to 65535";
  if (!isPath(path)) return "has a path character that is not allowed";
  return null;
}

/** `host[:port]` split, or `null` when the host breaks the host rule. */
function hostAndPort(
  authority: string,
): { readonly port: string | null } | null {
  if (authority.startsWith("[")) {
    const close = authority.indexOf("]");
    if (close === -1) return null;
    const address = authority.slice(1, close);
    const after = authority.slice(close + 1);
    if (!/^[0-9A-Fa-f:.]+$/.test(address)) return null;
    if (after === "") return { port: null };
    return after.startsWith(":") ? { port: after.slice(1) } : null;
  }
  const colon = authority.indexOf(":");
  const host = colon === -1 ? authority : authority.slice(0, colon);
  if (!/^[A-Za-z0-9.-]+$/.test(host)) return null;
  return { port: colon === -1 ? null : authority.slice(colon + 1) };
}

/** A decimal port the runner parses as a `u16` other than 0. */
function isPort(port: string): boolean {
  return /^\d+$/.test(port) && Number(port) >= 1 && Number(port) <= 65_535;
}

/** RFC 3986 path characters, with `%` only before two hex digits. */
function isPath(path: string): boolean {
  return /^(?:[A-Za-z0-9\-._~!$&'()*+,;=:@/]|%[0-9A-Fa-f]{2})*$/.test(path);
}
