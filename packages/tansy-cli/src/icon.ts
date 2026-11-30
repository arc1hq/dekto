import { join } from "node:path";
import { crc32 } from "node:zlib";
import { PackageError } from "./macos-bundle.js";

// A packaged app's icon, from `"tansy".icon`: an `.icns` file is checked and copied as it
// is, and a PNG is checked here, then scaled by `sips` into the ten images of an
// `.iconset` that `iconutil` turns into an `.icns`. Only the bytes are checked here;
// `package.ts` finds the file and runs the tools.

/** The icon's base name in `Contents/Resources`, and Info.plist's `CFBundleIconFile`. */
export const ICON_FILE = "AppIcon";

/** The file the icon is written to, in `Contents/Resources`. */
export const ICNS_FILE = `${ICON_FILE}.icns`;

/** The directory `sips` writes the scaled images into; `iconutil` wants this suffix. */
export const ICONSET_DIRECTORY = `${ICON_FILE}.iconset`;

/** The smallest side a PNG icon may have, in pixels. */
export const MIN_ICON_PIXELS = 512;

/** The side of the largest iconset image, 512 points at 2x; a smaller PNG is scaled up. */
export const RECOMMENDED_ICON_PIXELS = 1024;

/** The largest PNG icon, in bytes. */
export const MAX_PNG_ICON_BYTES = 8 * 1024 * 1024;

/** The largest `.icns` icon, given or made by `iconutil`, in bytes. */
export const MAX_ICNS_BYTES = 16 * 1024 * 1024;

/** The kinds of file `"tansy".icon` may name. */
export type IconKind = "png" | "icns";

/** The cap of each kind, in bytes. */
export const MAX_ICON_BYTES: Readonly<Record<IconKind, number>> = {
  png: MAX_PNG_ICON_BYTES,
  icns: MAX_ICNS_BYTES,
};

/** What `"tansy".icon` may be, for messages. */
export const ICON_RULE =
  "a path relative to the app to a .png or .icns file, without NUL characters";

/** The kind `path` names by its extension, in any case, or `null` for another one. */
export function iconKind(path: string): IconKind | null {
  const extension = /\.(png|icns)$/i.exec(path)?.[1]?.toLowerCase();
  return extension === "png" || extension === "icns" ? extension : null;
}

/** What an icon's bytes passed. */
export type CheckedIcon =
  | { readonly kind: "png"; readonly pixels: number }
  | { readonly kind: "icns" };

/**
 * Checks `bytes` as an icon of `kind`, or throws a message that starts with `name`.
 * A PNG must be at most {@link MAX_PNG_ICON_BYTES}, start with the PNG signature and an
 * IHDR chunk, be square and at least {@link MIN_ICON_PIXELS} px, state a bit depth and
 * colour type PNG defines, and have every chunk whole, its CRC right, up to a final IEND.
 * An `.icns` must be at most {@link MAX_ICNS_BYTES}, start with `icns` and the file's own
 * length, and consist of whole entries.
 */
export function checkIcon(
  kind: IconKind,
  bytes: Uint8Array,
  name: string,
): CheckedIcon {
  const refuse = (problem: string) => new PackageError(`${name} ${problem}`);
  const tooLarge = iconTooLarge(kind, bytes.length);
  if (tooLarge !== null) throw refuse(tooLarge);
  const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.length);
  if (kind === "icns") {
    const problem = icnsProblem(buffer);
    if (problem !== null) throw refuse(problem);
    return { kind };
  }
  const pixels = pngSide(buffer);
  if (typeof pixels === "string") throw refuse(pixels);
  return { kind, pixels };
}

/** Why an icon of `kind` and `bytes` bytes is too large, or `null`. */
export function iconTooLarge(kind: IconKind, bytes: number): string | null {
  return bytes > MAX_ICON_BYTES[kind]
    ? `is ${bytes} bytes, more than ${MAX_ICON_BYTES[kind]} an icon may be`
    : null;
}

/** One image of the iconset: its file name and its side in pixels. */
export interface IconsetEntry {
  readonly file: string;
  readonly pixels: number;
}

/** The ten images of an iconset, as `iconutil` names them: 16 to 512 points at 1x and 2x. */
export const ICONSET_ENTRIES: readonly IconsetEntry[] = [
  16, 32, 128, 256, 512,
].flatMap((points) => [
  { file: `icon_${points}x${points}.png`, pixels: points },
  { file: `icon_${points}x${points}@2x.png`, pixels: points * 2 },
]);

/** One run of an external tool, and what a failure names. */
export interface ToolStep {
  readonly program: string;
  readonly args: readonly string[];
  /** The flags, for messages. */
  readonly flags: string;
  /** What the step makes or acts on, for messages. */
  readonly subject: string;
}

/**
 * The runs that turn the PNG at `source` into the `.icns` at `output`: `sips` writes each
 * of {@link ICONSET_ENTRIES} into `iconset`, then `iconutil` converts the iconset.
 */
export function icnsSteps(
  source: string,
  iconset: string,
  output: string,
): ToolStep[] {
  return [
    ...ICONSET_ENTRIES.map(({ file, pixels }) => ({
      program: "sips",
      args: [
        "-z",
        `${pixels}`,
        `${pixels}`,
        source,
        "--out",
        join(iconset, file),
      ],
      flags: `-z ${pixels} ${pixels}`,
      subject: file,
    })),
    {
      program: "iconutil",
      args: ["-c", "icns", iconset, "-o", output],
      flags: "-c icns",
      subject: ICONSET_DIRECTORY,
    },
  ];
}

const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/** The largest chunk length and image side PNG allows. */
const PNG_MAX_UINT = 2 ** 31 - 1;

/** The bit depths PNG defines for each colour type. */
const PNG_DEPTHS: Readonly<Record<number, readonly number[]>> = {
  0: [1, 2, 4, 8, 16],
  2: [8, 16],
  3: [1, 2, 4, 8],
  4: [8, 16],
  6: [8, 16],
};

/** The signature, the IHDR chunk header and its 13 bytes of data and CRC. */
const PNG_HEADER_BYTES = 8 + 8 + 13 + 4;

/** The icon's side in pixels, or why it is not a PNG an icon can be made from. */
function pngSide(bytes: Buffer): number | string {
  if (!PNG_SIGNATURE.every((byte, index) => bytes[index] === byte))
    return "is not a PNG: it does not start with the PNG signature";
  if (bytes.length < PNG_HEADER_BYTES) return "is cut short";
  if (
    bytes.readUInt32BE(8) !== 13 ||
    bytes.toString("latin1", 12, 16) !== "IHDR"
  )
    return "is not a PNG: its first chunk is not a 13-byte IHDR";
  const width = bytes.readUInt32BE(16);
  const height = bytes.readUInt32BE(20);
  const depth = bytes.readUInt8(24);
  const colour = bytes.readUInt8(25);
  if (
    width === 0 ||
    height === 0 ||
    width > PNG_MAX_UINT ||
    height > PNG_MAX_UINT
  )
    return `is not a PNG: it states ${width}×${height} px`;
  if (width !== height)
    return `is ${width}×${height} px; an icon must be square`;
  if (width < MIN_ICON_PIXELS)
    return `is ${width} px square; an icon must be at least ${MIN_ICON_PIXELS} px (${RECOMMENDED_ICON_PIXELS} px recommended)`;
  if (PNG_DEPTHS[colour]?.includes(depth) !== true)
    return `is not a PNG: bit depth ${depth} with colour type ${colour} is not one PNG defines`;
  if (
    bytes.readUInt8(26) !== 0 ||
    bytes.readUInt8(27) !== 0 ||
    bytes.readUInt8(28) > 1
  )
    return "is not a PNG: it states a compression, filter or interlace method PNG does not define";
  const chunks = pngChunksProblem(bytes);
  return chunks ?? width;
}

/** Why the chunks after the signature are not whole, right and ended by IEND, or `null`. */
function pngChunksProblem(bytes: Buffer): string | null {
  let offset = PNG_SIGNATURE.length;
  let images = 0;
  while (offset + 8 <= bytes.length) {
    const length = bytes.readUInt32BE(offset);
    const type = bytes.toString("latin1", offset + 4, offset + 8);
    const end = offset + 8 + length + 4;
    if (length > PNG_MAX_UINT || end > bytes.length) return "is cut short";
    const crc = bytes.readUInt32BE(end - 4);
    if (crc32(bytes.subarray(offset + 4, end - 4)) !== crc)
      return `is damaged: its ${printableType(type)} chunk fails its CRC`;
    if (type === "IDAT") images += 1;
    if (type === "IEND") {
      if (images === 0) return "is not a PNG: it has no IDAT chunk";
      return end === bytes.length ? null : "has bytes after its IEND chunk";
    }
    offset = end;
  }
  return "is cut short";
}

/** A chunk type safe to print: four ASCII letters, else its bytes in hex. */
function printableType(type: string): string {
  return /^[A-Za-z]{4}$/.test(type)
    ? type
    : Buffer.from(type, "latin1").toString("hex");
}

/** The magic, the length and one entry header: the shortest `.icns`. */
const ICNS_MIN_BYTES = 8 + 8;

/** Why `bytes` is not an `.icns`, or `null` if it is one. */
function icnsProblem(bytes: Buffer): string | null {
  if (bytes.length < 8 || bytes.toString("latin1", 0, 4) !== "icns")
    return 'is not an .icns file: it does not start with "icns"';
  const stated = bytes.readUInt32BE(4);
  if (stated !== bytes.length)
    return `is not an .icns file: it states ${stated} bytes but has ${bytes.length}`;
  if (bytes.length < ICNS_MIN_BYTES) return "is an .icns file without images";
  for (let offset = 8; offset < bytes.length; ) {
    const length =
      offset + 8 <= bytes.length ? bytes.readUInt32BE(offset + 4) : 0;
    if (length < 8 || offset + length > bytes.length)
      return `is not an .icns file: its entry at byte ${offset} is not whole`;
    offset += length;
  }
  return null;
}
