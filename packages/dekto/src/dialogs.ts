import { useContext } from "react";
import { environmentError, WindowContext } from "./environment.js";
import type { FileHandle, PickedFile } from "./files.js";
import type { DialogMember, DialogText } from "./host.js";

/** What an open dialog lets the person pick. */
export interface OpenOptions extends DialogText {
  /** Whether files can be picked; default true. `files` and `folders` cannot both be false. */
  readonly files?: boolean;
  /** Whether folders can be picked; default false. */
  readonly folders?: boolean;
  /** Whether several can be picked at once; default false. */
  readonly multiple?: boolean;
  /** File extensions without the dot, such as "png". Absent or empty: any file. */
  readonly types?: readonly string[];
  /** Default false. True also lets `Files.write*` replace the picked files. */
  readonly writable?: boolean;
}

/** What a save dialog offers. */
export interface SaveOptions extends DialogText {
  /** Filled into the name field, such as "Untitled.txt". */
  readonly defaultName?: string;
  /** Extensions the saved file may have; the first is added when the name has none. */
  readonly types?: readonly string[];
}

/** Where a save dialog says to save. Nothing is written until a `Files.write*` call. */
export interface SaveTarget {
  readonly handle: FileHandle;
  readonly name: string;
  /** The absolute path, or null unless the packager grants `reveal_picked_paths`. */
  readonly path: string | null;
}

/** Open and save dialogs, shown as a sheet on one window. One at a time per session. */
export interface Dialogs {
  /**
   * Resolves the picked files and folders in the panel's order, or null when the person
   * cancels. Rejects `busy` while another dialog or sheet of this app is up.
   */
  open(options?: OpenOptions): Promise<readonly PickedFile[] | null>;
  /** Resolves where to save, or null when the person cancels. Writes nothing itself. */
  save(options?: SaveOptions): Promise<SaveTarget | null>;
}

const OPEN_KEYS = [
  "files",
  "folders",
  "multiple",
  "types",
  "message",
  "buttonLabel",
  "writable",
] as const;

const SAVE_KEYS = ["defaultName", "types", "message", "buttonLabel"] as const;

/**
 * Refuses options that are not an object or carry a key the dialog does not take.
 * Native checks every value's type, size and characters.
 */
function check(
  options: object | undefined,
  keys: readonly string[],
  method: string,
): void {
  if (options === undefined) return;
  if (typeof options !== "object" || options === null)
    throw environmentError(
      "invalid_argument",
      `Dialogs.${method}: options must be an object`,
    );
  for (const key of Reflect.ownKeys(options))
    if (!keys.some((known) => known === key))
      throw environmentError(
        "invalid_argument",
        `Dialogs.${method}: unsupported option ${String(key)}`,
      );
}

/** `types` for the request, refusing an extension written with its dot. */
function extensions(
  types: readonly string[] | undefined,
  method: string,
): readonly string[] {
  if (types === undefined) return [];
  if (Array.isArray(types))
    for (const type of types)
      if (typeof type === "string" && type.startsWith("."))
        throw environmentError(
          "invalid_argument",
          `Dialogs.${method}: write "${type.slice(1)}", not "${type}"`,
        );
  return types;
}

/** The host member, read at each call, and the root the dialog sheets on. */
function target(root: () => number | null): {
  member: DialogMember;
  root: number;
} {
  const member = globalThis.__dekto.dialog;
  if (member === undefined)
    throw environmentError(
      "unavailable",
      "Dialogs: this runner has no file dialogs",
    );
  const id = root();
  if (id === null)
    // Native's code for a root it cannot use; a <Window> has none before it opens.
    throw Object.assign(
      new Error("Dialogs: the window is not open yet; call from an event"),
      { code: "invalid_root" },
    );
  return { member, root: id };
}

/** The dialogs of the window whose root `root` reads at each call. */
function bind(root: () => number | null): Dialogs {
  return {
    // async turns every synchronous throw, the host's admission included, into a rejection.
    async open(options) {
      check(options, OPEN_KEYS, "open");
      const {
        files = true,
        folders = false,
        multiple = false,
        types,
        message,
        buttonLabel,
        writable = false,
      }: OpenOptions = options ?? {};
      const request = target(root);
      // Each option is read once; an absent text is left out, since native refuses a
      // key whose value is undefined.
      // Native validated the picks; their handles are the session's file handles.
      return request.member({
        root: request.root,
        op: "open",
        files,
        folders,
        multiple,
        types: extensions(types, "open"),
        ...(message === undefined ? {} : { message }),
        ...(buttonLabel === undefined ? {} : { buttonLabel }),
        writable,
      }) as Promise<PickedFile[] | null>;
    },
    async save(options) {
      check(options, SAVE_KEYS, "save");
      const { defaultName, types, message, buttonLabel }: SaveOptions =
        options ?? {};
      const request = target(root);
      return request.member({
        root: request.root,
        op: "save",
        ...(defaultName === undefined ? {} : { defaultName }),
        types: extensions(types, "save"),
        ...(message === undefined ? {} : { message }),
        ...(buttonLabel === undefined ? {} : { buttonLabel }),
      }) as Promise<SaveTarget | null>;
    },
  };
}

/**
 * The dialogs of the main window, for code outside components. Inside a `<Window>`,
 * `useDialogs` sheets on that window instead.
 */
export const Dialogs: Dialogs = bind(
  () => globalThis.__dekto.startup.roots[0] ?? null,
);

/** One object per window, so the hook's result is stable across components and renders. */
const windows = new WeakMap<object, Dialogs>();

/**
 * The dialogs of the window the calling component renders in: its `<Window>`'s, or the
 * main window's outside any. The object is the same for every component of a window,
 * so it is safe in effect dependency lists. A `<Window>` has no native window before
 * its first commit, so a call from its first render rejects `invalid_root`; call from
 * an event handler or an effect.
 */
export function useDialogs(): Dialogs {
  const container = useContext(WindowContext)?.container;
  if (container === undefined) return Dialogs;
  let dialogs = windows.get(container);
  if (dialogs === undefined) {
    dialogs = bind(() => container.id);
    windows.set(container, dialogs);
  }
  return dialogs;
}
