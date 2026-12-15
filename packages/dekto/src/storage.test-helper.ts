import type { StorageMember, StorageRequest } from "./host.js";

/**
 * A fake of the host's storage member, for tests of an app that keeps something in it.
 * Dev-only: nothing in the package entry reaches this file.
 */

/** How the fake differs from storage that works. */
export interface StorageOptions {
  /** Whether storage reaches the disk; true by default. */
  readonly persistent?: boolean;
  /** The error every change is refused with now, if any. */
  readonly refuse?: () => Error | undefined;
}

/** A host storage member over `store`, which a second launch can be given. */
export function storageOver(
  store: Map<string, string>,
  { persistent = true, refuse }: StorageOptions = {},
): StorageMember {
  return ((request: StorageRequest) => {
    if (request.op === "persistent") return persistent;
    if (request.op === "keys") return [...store.keys()].sort();
    if (request.op === "get")
      return request.keys.map((key) => store.get(key) ?? null);
    const refusal = refuse?.();
    if (refusal) throw refusal;
    if (request.op === "clear") store.clear();
    else if (request.op === "remove")
      for (const key of request.keys) store.delete(key);
    else
      request.keys.forEach((key, index) => {
        store.set(key, request.values[index] ?? "");
      });
    return undefined;
  }) as StorageMember;
}
