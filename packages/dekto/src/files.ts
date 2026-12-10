import { environmentError } from "./environment.js";
import type { FileHandle, FileListing, FilesMember } from "./host.js";

export type { FileHandle, FileListing } from "./host.js";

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
  async readBytes(handle: FileHandle): Promise<Uint8Array> {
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
    return host()({ op: "list", handle });
  },
};
