import {
  type NativeModule,
  type NativeModuleError,
  type NativeModuleInfo,
  NativeModules,
  type NativeValue,
} from "./index.js";

export async function useFiles(): Promise<NativeValue> {
  const files: NativeModule | null = NativeModules.get("files");
  const listed: readonly NativeModuleInfo[] = NativeModules.list();
  // @ts-expect-error: the registry is read-only.
  listed[0] = { name: "files", version: 1, functions: [] };
  if (files === null) return null;
  // @ts-expect-error: a module's version is the runner's, read-only.
  files.version = 2;
  const paths: readonly string[] = ["/tmp/a.txt"];
  const bytes = new Uint8Array([1]);
  const options = { recursive: true, depth: 2, names: paths } as const;
  const result = await files.call(
    "readText",
    "/tmp/a.txt",
    bytes,
    paths,
    options,
  );
  // @ts-expect-error: undefined is not a native value.
  await files.call("readText", undefined);
  // @ts-expect-error: functions are not native values.
  await files.call("readText", () => {});
  // @ts-expect-error: a Date is not a native value.
  await files.call("readText", new Date());
  // @ts-expect-error: a result is a native value, which may not be a string.
  const text: string = result;
  const remove: () => void = files.addListener("changed", (value) => {
    // @ts-expect-error: an event value is a native value, which may be null.
    const changed: string = value;
    return changed;
  });
  remove();
  try {
    return await files.call("readText");
  } catch (caught: unknown) {
    const error = caught as NativeModuleError;
    const reason: string | undefined = error.reason;
    // @ts-expect-error: codes are the closed host API set.
    const unknown: typeof error.code = "io";
    return [text, reason ?? null, unknown];
  }
}
