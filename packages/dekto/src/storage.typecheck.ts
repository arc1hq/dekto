import {
  AsyncStorage,
  type HostApiErrorCode,
  Storage,
  type StorageError,
  useAsyncStorage,
} from "./index.js";

export async function useStorage(): Promise<readonly unknown[]> {
  const theme: string | null = Storage.getItem("theme");
  // @ts-expect-error: a missing key reads as null.
  const known: string = Storage.getItem("theme");
  // @ts-expect-error: values are strings; the app calls JSON.stringify.
  Storage.setItem("count", 1);
  const persistent: boolean = Storage.persistent;
  // @ts-expect-error: persistence is native's to report.
  Storage.persistent = true;
  // @ts-expect-error: no Web Storage length, so no quadratic key(i) loop.
  Storage.length;
  const keys: readonly string[] = await AsyncStorage.getAllKeys();
  const pairs = await AsyncStorage.multiGet(["a", "b"]);
  const first: string | null | undefined = pairs[0]?.[1];
  // @ts-expect-error: the result array is read-only.
  pairs.push(["c", null]);
  await AsyncStorage.multiSet([["a", "1"]]);
  // @ts-expect-error: a pair is [key, value], both strings.
  await AsyncStorage.multiSet([["a", 1]]);
  // @ts-expect-error: mergeItem is not in v1.
  await AsyncStorage.mergeItem("a", "{}");
  // @ts-expect-error: callbacks are left out; await the Promise instead.
  await AsyncStorage.getItem("a", () => {});
  const draft = useAsyncStorage("draft");
  await draft.setItem("hello");
  // @ts-expect-error: the bound functions have no mergeItem either.
  await draft.mergeItem("{}");
  try {
    Storage.clear();
  } catch (caught: unknown) {
    const code: HostApiErrorCode = (caught as StorageError).code;
    // @ts-expect-error: codes are the closed host API set.
    const unknown: StorageError["code"] = "disk_full";
    return [code, unknown];
  }
  return [theme, known, persistent, keys, first];
}
