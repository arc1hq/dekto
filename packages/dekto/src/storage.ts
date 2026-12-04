import { environmentError } from "./environment.js";
import type { HostApiErrorCode, StorageMember } from "./host.js";

/** What a `Storage` call throws and an `AsyncStorage` call rejects with. */
export interface StorageError extends Error {
  readonly code: HostApiErrorCode;
}

/**
 * The host member, read at each call. Native checks every key, value and limit; the
 * facade checks only that the runner has the member.
 */
function host(): StorageMember {
  const member = globalThis.__dekto.storage;
  if (member === undefined)
    throw environmentError(
      "unavailable",
      "Storage: this runner has no key-value storage",
    );
  return member;
}

/**
 * The app's key-value storage, synchronously. Keys and values are strings. Each call
 * has taken effect for every later call when it returns, so a stored value can be read
 * during the first render. Throws a {@link StorageError} for a refused call, which then
 * changed nothing.
 */
export const Storage = {
  /** The value stored under `key`, or null. */
  getItem: (key: string): string | null =>
    host()({ op: "get", keys: [key] })[0] ?? null,
  /** Stores `value` under `key`, replacing what was there. */
  setItem(key: string, value: string): void {
    host()({ op: "set", keys: [key], values: [value] });
  },
  /** Removes `key`; a missing key is no error. */
  removeItem(key: string): void {
    host()({ op: "remove", keys: [key] });
  },
  /** Every key, in code point order. */
  getAllKeys: (): string[] => host()({ op: "keys" }),
  /** Removes every key of the app. */
  clear(): void {
    host()({ op: "clear" });
  },
  /**
   * Whether changes reach the disk. False when this run has no app id, cannot name a
   * place for the store, another instance of the app holds it, or a newer Dekto wrote
   * it: changes then last only as long as the process. Asked anew at each read.
   */
  get persistent(): boolean {
    return host()({ op: "persistent" });
  },
};

/**
 * React Native's `AsyncStorage` names and results over the same data as
 * {@link Storage}. Never throws: every refusal rejects with a {@link StorageError}.
 */
export const AsyncStorage = {
  getItem: async (key: string): Promise<string | null> => Storage.getItem(key),
  setItem: async (key: string, value: string): Promise<void> =>
    Storage.setItem(key, value),
  removeItem: async (key: string): Promise<void> => Storage.removeItem(key),
  getAllKeys: async (): Promise<readonly string[]> => Storage.getAllKeys(),
  clear: async (): Promise<void> => Storage.clear(),
  /** Each key with its value or null, in the order asked. */
  async multiGet(
    keys: readonly string[],
  ): Promise<readonly [string, string | null][]> {
    const values = host()({ op: "get", keys });
    return keys.map((key, index) => [key, values[index] ?? null]);
  },
  /** Stores every pair or, when native refuses the call, none. */
  async multiSet(pairs: readonly (readonly [string, string])[]): Promise<void> {
    const keys: string[] = [];
    const values: string[] = [];
    // The pairs become two parallel arrays here, so their shape is checked here.
    if (!Array.isArray(pairs)) throw pairError();
    for (const pair of pairs) {
      if (!Array.isArray(pair)) throw pairError();
      keys.push(pair[0]);
      values.push(pair[1]);
    }
    host()({ op: "set", keys, values });
  },
  async multiRemove(keys: readonly string[]): Promise<void> {
    host()({ op: "remove", keys });
  },
};

function pairError(): Error {
  return environmentError(
    "invalid_argument",
    "AsyncStorage.multiSet requires an array of [key, value] arrays",
  );
}

/** `AsyncStorage`'s single-key functions bound to `key`; holds no React state. */
export function useAsyncStorage(key: string): {
  getItem(): Promise<string | null>;
  setItem(value: string): Promise<void>;
  removeItem(): Promise<void>;
} {
  return {
    getItem: () => AsyncStorage.getItem(key),
    setItem: (value) => AsyncStorage.setItem(key, value),
    removeItem: () => AsyncStorage.removeItem(key),
  };
}
