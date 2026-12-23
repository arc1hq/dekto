import {
  type NativeModule,
  NativeModules,
  type NativeModuleTypes,
  type NativeValue,
  type TypedNativeModule,
} from "./index.js";

// A hand-written declaration shaped like a generated one (docs/host-apis.md "Typed native
// modules"): record and enum aliases at the top level, then `declare module "@dekto/core"`, which
// reaches index.ts here through the package's own "exports". An augmentation is global to
// the package's program, so these module names appear in no other file and
// `native-modules.typecheck.ts` keeps the untyped types.
export type TypedFilesEncoding = "utf8" | "latin1";

export type TypedFilesReadOptions = {
  readonly encoding: TypedFilesEncoding;
  readonly maxBytes?: number | null;
};

declare module "@dekto/core" {
  interface NativeModuleTypes {
    typedFiles: {
      functions: {
        readText: {
          args: [path: string, options?: TypedFilesReadOptions | null];
          result: string;
        };
        readBytes: { args: [path: string]; result: Uint8Array };
        list: { args: []; result: readonly string[] };
      };
      events: { changed: readonly string[] };
    };
    typedQuiet: {
      functions: { ping: { args: []; result: null } };
      events: Record<never, never>;
    };
    typedMisshapen: {
      functions: { ping: { args: "none"; result: null } };
      events: Record<never, never>;
    };
    untypedClock: {
      functions: {
        [name in "now" | "reset"]: { args: NativeValue[]; result: NativeValue };
      };
      events: { [event: string]: NativeValue };
    };
  }
}

export async function useTypedFiles(name: string): Promise<NativeValue> {
  const files = NativeModules.get("typedFiles");
  if (files === null) return null;
  // The typed object is still the registry's module: its info members are unchanged.
  const info: { readonly name: string; readonly functions: readonly string[] } =
    files;
  const text: string = await files.call("readText", "/notes/a.txt");
  await files.call("readText", "/notes/a.txt", null);
  await files.call("readText", "/notes/a.txt", {
    encoding: "latin1",
    maxBytes: 65536,
  });
  const bytes: Uint8Array = await files.call("readBytes", "/notes/a.bin");
  const listed: readonly string[] = await files.call("list");
  // @ts-expect-error: a function name the module does not declare.
  await files.call("readTxt", "/notes/a.txt");
  // @ts-expect-error: the path is a string, not a number.
  await files.call("readText", 7);
  // @ts-expect-error: readText needs its path.
  await files.call("readText");
  // @ts-expect-error: readBytes takes one argument, not two.
  await files.call("readBytes", "/notes/a.bin", "/notes/b.bin");
  // @ts-expect-error: "ascii" is not an encoding the record declares.
  await files.call("readText", "/notes/a.txt", { encoding: "ascii" });
  await files.call("readText", "/notes/a.txt", {
    encoding: "utf8",
    // @ts-expect-error: a member the record does not declare.
    lines: 3,
  });
  // @ts-expect-error: readText resolves to a string, not a number.
  const size: number = await files.call("readText", "/notes/a.txt");
  // @ts-expect-error: readBytes resolves to bytes, not a native value of any shape.
  const array: readonly NativeValue[] = await files.call("readBytes", "/a");
  const remove: () => void = files.addListener("changed", (paths) => {
    const changed: readonly string[] = paths;
    // @ts-expect-error: the payload is a list of paths, not a number.
    const count: number = paths;
    return [changed, count];
  });
  // @ts-expect-error: a listener that takes a number cannot hear a list of paths.
  files.addListener("changed", (count: number) => count);
  // @ts-expect-error: an event the module does not declare.
  files.addListener("removed", () => {});
  // @ts-expect-error: a function name that is not a literal is not a declared name.
  await files.call(name);
  remove();

  const quiet = NativeModules.get("typedQuiet");
  if (quiet !== null) {
    const nothing: null = await quiet.call("ping");
    // @ts-expect-error: a module that declares no events has none to listen to.
    quiet.addListener("tick", () => {});
    void nothing;
  }

  // An untyped module's function names are typed; its arguments and events are not.
  const clock = NativeModules.get("untypedClock");
  if (clock !== null) {
    const now: NativeValue = await clock.call("now", 1, "a", [true]);
    // @ts-expect-error: an untyped module's function names are still checked.
    await clock.call("later");
    // @ts-expect-error: an untyped module's arguments are still native values.
    await clock.call("now", undefined);
    clock.addListener("anything", (value: NativeValue) => value);
    void now;
  }

  // A name the augmentation does not declare, and a name that is not a literal, keep the
  // untyped module: any function name, any native values.
  const other: NativeModule | null = NativeModules.get("typedOther");
  const dynamic: NativeModule | null = NativeModules.get(name);
  await other?.call("anything", 1, "a");
  await dynamic?.call("readText", 7);
  // A declared member that does not fit NativeModuleType stays untyped.
  const misshapen: NativeModule | null = NativeModules.get("typedMisshapen");
  await misshapen?.call("anything", 1);
  // @ts-expect-error: a module typed by name is not the untyped one.
  const typedByName: NativeModule | null = NativeModules.get("typedFiles");
  const typed: TypedNativeModule<NativeModuleTypes["typedFiles"]> | null =
    NativeModules.get("typedFiles");

  return [
    text,
    bytes,
    listed,
    info.name,
    size,
    array,
    other?.name ?? null,
    dynamic?.name ?? null,
    typedByName?.name ?? null,
    typed?.name ?? null,
  ];
}
