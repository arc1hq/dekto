import { environmentError } from "./environment.js";
import type { DroppedFileHandle } from "./events.js";
import type { FilesMember } from "./host.js";

/**
 * A file the person picked, saved to, dropped or found in a picked folder. It is valid
 * only in the session that issued it and dies with it; `Image source={{ dropped }}`
 * takes any of them.
 */
export type FileHandle = DroppedFileHandle;

/** A file or folder from an open dialog, or an entry of a listed folder. */
export interface PickedFile {
  readonly handle: FileHandle;
  /** The basename; invalid UTF-8 in it shows as U+FFFD. */
  readonly name: string;
  readonly kind: "file" | "directory";
  /** The absolute path, or null unless the packager grants `reveal_picked_paths`. */
  readonly path: string | null;
}

/** One level of a picked folder. */
export interface FileListing {
  /**
   * At most 1024 regular files and folders, those whose names come first in byte
   * order, in that order; symlinks and special files are left out.
   */
  readonly entries: readonly PickedFile[];
  /** Every regular file and folder the folder holds, so more than `entries` when cut. */
  readonly total: number;
}

/** The host member, read at each call. Native checks the handle and every limit. */
function host(): FilesMember {
  const member = globalThis.__dekto.files;
  if (member === undefined)
    throw environmentError(
      "unavailable",
      "Files: this runner has no file access",
    );
  return member;
}

/**
 * Reads and replaces the files that handles name: picks from `Dialogs.open`, save
 * targets, dropped files and listed entries. Each call runs off the JS thread and
 * rejects with a coded Error, such as `permission_denied` when the handle's rights do
 * not allow it, `not_found` for a handle that is gone, or `too_large` for a file or a
 * write past 16 MiB.
 */
export const Files = {
  // Each method is async so that a synchronous refusal, the host's admission included,
  // becomes a rejection.
  /** The whole file, decoded as strict UTF-8; other bytes reject `invalid_utf8`. */
  async readText(handle: FileHandle): Promise<string> {
    return host()({ op: "read", handle, text: true });
  },
  /** The whole file's bytes. */
  async readBytes(handle: FileHandle): Promise<Uint8Array<ArrayBuffer>> {
    return host()({ op: "read", handle, text: false });
  },
  /**
   * Replaces the whole file with `text` as UTF-8, atomically: a failed write leaves the
   * old file. A save target reads after its first successful write.
   */
  async writeText(handle: FileHandle, text: string): Promise<void> {
    return host()({ op: "write", handle, text });
  },
  /** Replaces the whole file with a copy of `bytes`, atomically. */
  async writeBytes(handle: FileHandle, bytes: Uint8Array): Promise<void> {
    return host()({ op: "write", handle, bytes });
  },
  /**
   * One level of a picked folder. Each entry gets its own handle: a file reads, a folder
   * lists, and both write when the folder was picked writable.
   */
  async list(handle: FileHandle): Promise<FileListing> {
    // Native validated the listing; its handles are the session's file handles.
    return host()({ op: "list", handle }) as Promise<FileListing>;
  },
};
