import { closeSync, constants, fstatSync, openSync, readSync } from "node:fs";

// Reads the entry names of a zip from its central directory, to tell whether `dekto
// package --zip` wrote it. Only a plain single-disk zip without zip64 is read; anything
// else is "not a zip this reader knows", never an error. The reader never reads more than
// the end record's tail and a capped central directory, whatever the zip's size.

/** Size of the end of central directory record without its comment. */
const END_RECORD_BYTES = 22;

/** Largest zip file comment: its length is a 16-bit field. */
const MAX_COMMENT_BYTES = 0xffff;

/** Size of a central directory file header before its name. */
const ENTRY_HEADER_BYTES = 46;

const END_SIGNATURE = 0x06054b50;

const ENTRY_SIGNATURE = 0x02014b50;

const ZIP64_LOCATOR_SIGNATURE = 0x07064b50;

/** Size of the zip64 end of central directory locator, which sits before the end record. */
const ZIP64_LOCATOR_BYTES = 20;

/**
 * The entry names of the zip at `path`, as raw bytes in central directory order, or
 * `null` if it is not a plain zip this reader reads: no end record whose comment ends the
 * file, more than one disk, a zip64 record or field, a central directory that does not end
 * where the end record starts, or one larger than `maxCentralDirectoryBytes`, or an entry
 * that does not fit. A symlink is not followed (the open fails with `ELOOP`), and a file
 * that is not regular is `null`; the open's other errors are thrown.
 */
export function zipEntryNames(
  path: string,
  maxCentralDirectoryBytes: number,
): Buffer[] | null {
  const descriptor = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW);
  try {
    const stats = fstatSync(descriptor);
    if (!stats.isFile()) return null;
    return entryNames(descriptor, stats.size, maxCentralDirectoryBytes);
  } finally {
    closeSync(descriptor);
  }
}

/**
 * Whether the zip at `path` has an entry named exactly `name` (its UTF-8 bytes, compared
 * byte for byte); `false` for a zip {@link zipEntryNames} does not read.
 */
export function zipHasEntry(
  path: string,
  name: string,
  maxCentralDirectoryBytes: number,
): boolean {
  const wanted = Buffer.from(name, "utf8");
  return (
    zipEntryNames(path, maxCentralDirectoryBytes)?.some((entry) =>
      entry.equals(wanted),
    ) ?? false
  );
}

function entryNames(
  descriptor: number,
  size: number,
  maxCentralDirectoryBytes: number,
): Buffer[] | null {
  const tailBytes = Math.min(size, END_RECORD_BYTES + MAX_COMMENT_BYTES);
  const tail = readAt(descriptor, size - tailBytes, tailBytes);
  if (tail === null) return null;
  const end = endRecord(tail);
  if (end === null) return null;
  const endOffset = size - tailBytes + end.offset;
  const zip64 =
    end.offset >= ZIP64_LOCATOR_BYTES &&
    tail.readUInt32LE(end.offset - ZIP64_LOCATOR_BYTES) ===
      ZIP64_LOCATOR_SIGNATURE;
  if (
    zip64 ||
    end.disk !== 0 ||
    end.directoryDisk !== 0 ||
    end.entriesOnDisk !== end.entries ||
    end.entries === 0xffff ||
    end.directoryBytes === 0xffffffff ||
    end.directoryOffset === 0xffffffff ||
    end.directoryBytes > maxCentralDirectoryBytes ||
    end.directoryOffset + end.directoryBytes !== endOffset
  )
    return null;
  const directory = readAt(descriptor, end.directoryOffset, end.directoryBytes);
  return directory === null ? null : centralDirectory(directory, end.entries);
}

/** The fields of the end of central directory record this reader uses. */
interface EndRecord {
  /** Where the record starts in the tail. */
  readonly offset: number;
  readonly disk: number;
  readonly directoryDisk: number;
  readonly entriesOnDisk: number;
  readonly entries: number;
  readonly directoryBytes: number;
  readonly directoryOffset: number;
}

/**
 * The end record in `tail`, the last bytes of the file: the last signature whose comment
 * length reaches exactly to the end, so a comment that holds the signature is not taken
 * for the record.
 */
function endRecord(tail: Buffer): EndRecord | null {
  for (let offset = tail.length - END_RECORD_BYTES; offset >= 0; offset -= 1) {
    if (tail.readUInt32LE(offset) !== END_SIGNATURE) continue;
    if (
      tail.readUInt16LE(offset + 20) !==
      tail.length - offset - END_RECORD_BYTES
    )
      continue;
    return {
      offset,
      disk: tail.readUInt16LE(offset + 4),
      directoryDisk: tail.readUInt16LE(offset + 6),
      entriesOnDisk: tail.readUInt16LE(offset + 8),
      entries: tail.readUInt16LE(offset + 10),
      directoryBytes: tail.readUInt32LE(offset + 12),
      directoryOffset: tail.readUInt32LE(offset + 16),
    };
  }
  return null;
}

/**
 * The names of the `entries` file headers that fill `directory` exactly, or `null` if one
 * has another signature, does not fit, or bytes are left over.
 */
function centralDirectory(directory: Buffer, entries: number): Buffer[] | null {
  const names: Buffer[] = [];
  let offset = 0;
  for (let index = 0; index < entries; index += 1) {
    if (offset + ENTRY_HEADER_BYTES > directory.length) return null;
    if (directory.readUInt32LE(offset) !== ENTRY_SIGNATURE) return null;
    const nameBytes = directory.readUInt16LE(offset + 28);
    const extraBytes = directory.readUInt16LE(offset + 30);
    const commentBytes = directory.readUInt16LE(offset + 32);
    const nameStart = offset + ENTRY_HEADER_BYTES;
    const next = nameStart + nameBytes + extraBytes + commentBytes;
    if (next > directory.length) return null;
    names.push(directory.subarray(nameStart, nameStart + nameBytes));
    offset = next;
  }
  return offset === directory.length ? names : null;
}

/** `length` bytes at `position`, or `null` if the file ends first. */
function readAt(
  descriptor: number,
  position: number,
  length: number,
): Buffer | null {
  const bytes = Buffer.alloc(length);
  let read = 0;
  while (read < length) {
    const count = readSync(
      descriptor,
      bytes,
      read,
      length - read,
      position + read,
    );
    if (count === 0) return null;
    read += count;
  }
  return bytes;
}
