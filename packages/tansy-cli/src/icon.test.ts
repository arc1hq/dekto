import { expect, test } from "vitest";
import {
  checkIcon,
  ICONSET_ENTRIES,
  icnsSteps,
  iconKind,
  MAX_ICNS_BYTES,
  MAX_PNG_ICON_BYTES,
} from "./icon.js";
import { PackageError } from "./macos-bundle.js";
import { ihdr, PNG_SIGNATURE, png, pngChunk } from "./png.test-helper.js";

const NAME = 'package.json "tansy".icon icon.png';

/** An `.icns` of one entry of `data`, its header stating `stated` bytes if given. */
function icns(data: Uint8Array = Buffer.from("PNG"), stated?: number): Buffer {
  const entry = Buffer.alloc(8);
  entry.write("ic10", "latin1");
  entry.writeUInt32BE(8 + data.length, 4);
  const header = Buffer.alloc(8);
  header.write("icns", "latin1");
  header.writeUInt32BE(stated ?? 16 + data.length, 4);
  return Buffer.concat([header, entry, data]);
}

/** A PNG of the given chunks after the signature. */
function chunks(...parts: Buffer[]): Buffer {
  return Buffer.concat([PNG_SIGNATURE, ...parts]);
}

const IEND = pngChunk("IEND", Buffer.alloc(0));
const IDAT = pngChunk("IDAT", Buffer.from([0x78, 0x9c, 0x03, 0x00]));

/** A 512 px PNG whose IHDR is `options`, with an IDAT and IEND after it. */
function header(options: Parameters<typeof ihdr>[2], side = 512): Buffer {
  return chunks(pngChunk("IHDR", ihdr(side, side, options)), IDAT, IEND);
}

test.each([
  ["a 1024 px PNG", png(1024), 1024],
  ["a 512 px PNG", png(512), 512],
  [
    "an interlaced 16-bit grey PNG",
    header({ depth: 16, colour: 0, interlace: 1 }),
    512,
  ],
  ["a 1-bit palette PNG", header({ depth: 1, colour: 3 }), 512],
])("%s passes, and its side is known", (_, bytes, pixels) => {
  expect(checkIcon("png", bytes, NAME)).toEqual({ kind: "png", pixels });
});

const valid = png(512);
const damaged = Buffer.from(valid);
damaged[damaged.length - 20] = (damaged[damaged.length - 20] ?? 0) ^ 0xff;

test.each<[string, Buffer, string]>([
  [
    "an empty file",
    Buffer.alloc(0),
    "is not a PNG: it does not start with the PNG signature",
  ],
  [
    "a JPEG",
    Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0, 0x10]),
    "is not a PNG: it does not start with the PNG signature",
  ],
  [
    "an .icns",
    icns(),
    "is not a PNG: it does not start with the PNG signature",
  ],
  ["only the signature", PNG_SIGNATURE, "is cut short"],
  ["a cut IHDR", valid.subarray(0, 30), "is cut short"],
  [
    "a chunk before IHDR",
    chunks(
      pngChunk("tEXt", Buffer.from("Comment\0hello, world.")),
      pngChunk("IHDR", ihdr(512, 512)),
      IDAT,
      IEND,
    ),
    "is not a PNG: its first chunk is not a 13-byte IHDR",
  ],
  ["a zero width", header({}, 0), "is not a PNG: it states 0×0 px"],
  [
    "a width PNG does not allow",
    chunks(pngChunk("IHDR", ihdr(2 ** 31, 2 ** 31)), IDAT, IEND),
    "is not a PNG: it states 2147483648×2147483648 px",
  ],
  [
    "a PNG that is not square",
    png(1024, 512),
    "is 1024×512 px; an icon must be square",
  ],
  [
    "a 511 px PNG",
    header({}, 511),
    "is 511 px square; an icon must be at least 512 px (1024 px recommended)",
  ],
  [
    "a 16 px PNG",
    png(16),
    "is 16 px square; an icon must be at least 512 px (1024 px recommended)",
  ],
  [
    "8-bit colour type 1",
    header({ colour: 1 }),
    "is not a PNG: bit depth 8 with colour type 1 is not one PNG defines",
  ],
  [
    "16-bit palette",
    header({ depth: 16, colour: 3 }),
    "is not a PNG: bit depth 16 with colour type 3 is not one PNG defines",
  ],
  [
    "4-bit RGBA",
    header({ depth: 4, colour: 6 }),
    "is not a PNG: bit depth 4 with colour type 6 is not one PNG defines",
  ],
  [
    "interlace method 2",
    header({ interlace: 2 }),
    "is not a PNG: it states a compression, filter or interlace method PNG does not define",
  ],
  ["a damaged IDAT", damaged, "is damaged: its IDAT chunk fails its CRC"],
  ["no IEND", valid.subarray(0, valid.length - IEND.length), "is cut short"],
  [
    "a cut IDAT",
    valid.subarray(0, valid.length - IEND.length - 3),
    "is cut short",
  ],
  [
    "no IDAT",
    chunks(pngChunk("IHDR", ihdr(512, 512)), IEND),
    "is not a PNG: it has no IDAT chunk",
  ],
  [
    "bytes after IEND",
    Buffer.concat([valid, Buffer.from("x")]),
    "has bytes after its IEND chunk",
  ],
  [
    "a file over the cap",
    Buffer.concat([valid, Buffer.alloc(MAX_PNG_ICON_BYTES + 1 - valid.length)]),
    `is ${MAX_PNG_ICON_BYTES + 1} bytes, more than 8388608 an icon may be`,
  ],
])("%s is refused as a PNG icon by name", (_, bytes, problem) => {
  expect(() => checkIcon("png", bytes, NAME)).toThrow(
    new PackageError(`${NAME} ${problem}`),
  );
});

test("a damaged chunk whose type is not letters is named by its bytes", () => {
  const odd = pngChunk("a\0b\x01", Buffer.from("x"));
  odd[odd.length - 1] = (odd[odd.length - 1] ?? 0) ^ 1;
  const bytes = chunks(pngChunk("IHDR", ihdr(512, 512)), odd, IDAT, IEND);
  expect(() => checkIcon("png", bytes, NAME)).toThrow(
    new PackageError(`${NAME} is damaged: its 61006201 chunk fails its CRC`),
  );
});

test("a PNG of exactly the cap passes the size check", () => {
  const padded = Buffer.concat([
    PNG_SIGNATURE,
    pngChunk("IHDR", ihdr(512, 512)),
    IDAT,
    pngChunk(
      "zzZz",
      Buffer.alloc(MAX_PNG_ICON_BYTES - 8 - 25 - IDAT.length - 12 - 12),
    ),
    IEND,
  ]);
  expect(padded.length).toBe(MAX_PNG_ICON_BYTES);
  expect(checkIcon("png", padded, NAME)).toEqual({ kind: "png", pixels: 512 });
});

const ICNS_NAME = 'package.json "tansy".icon icon.icns';

test("an .icns whose header states its length passes, up to the cap", () => {
  expect(checkIcon("icns", icns(), ICNS_NAME)).toEqual({ kind: "icns" });
  const largest = icns(Buffer.alloc(MAX_ICNS_BYTES - 16));
  expect(largest.length).toBe(MAX_ICNS_BYTES);
  expect(checkIcon("icns", largest, ICNS_NAME)).toEqual({ kind: "icns" });
});

test.each<[string, Buffer, string]>([
  [
    "an empty file",
    Buffer.alloc(0),
    'is not an .icns file: it does not start with "icns"',
  ],
  ["a PNG", png(512), 'is not an .icns file: it does not start with "icns"'],
  [
    "lowercase magic only",
    Buffer.from("icn"),
    'is not an .icns file: it does not start with "icns"',
  ],
  [
    "a length one byte short",
    icns(undefined, 18),
    "is not an .icns file: it states 18 bytes but has 19",
  ],
  [
    "a length one byte long",
    icns(undefined, 20),
    "is not an .icns file: it states 20 bytes but has 19",
  ],
  [
    "no images",
    icns(undefined, 8).subarray(0, 8),
    "is an .icns file without images",
  ],
  [
    "an entry longer than the file",
    (() => {
      const bytes = icns();
      bytes.writeUInt32BE(12, 12);
      return bytes;
    })(),
    "is not an .icns file: its entry at byte 8 is not whole",
  ],
  [
    "an entry of length 0",
    (() => {
      const bytes = icns();
      bytes.writeUInt32BE(0, 12);
      return bytes;
    })(),
    "is not an .icns file: its entry at byte 8 is not whole",
  ],
  [
    "a cut entry header",
    (() => {
      const bytes = Buffer.concat([icns(), Buffer.from("ic1")]);
      bytes.writeUInt32BE(bytes.length, 4);
      return bytes;
    })(),
    "is not an .icns file: its entry at byte 19 is not whole",
  ],
  [
    "a file over the cap",
    icns(Buffer.alloc(MAX_ICNS_BYTES - 15)),
    `is ${MAX_ICNS_BYTES + 1} bytes, more than 16777216 an icon may be`,
  ],
])("%s is refused as an .icns icon by name", (_, bytes, problem) => {
  expect(() => checkIcon("icns", bytes, ICNS_NAME)).toThrow(
    new PackageError(`${ICNS_NAME} ${problem}`),
  );
});

test.each([
  ["icon.png", "png"],
  ["art/App Icon.PNG", "png"],
  ["icon.icns", "icns"],
  ["icon.ICNS", "icns"],
  ["icon.jpg", null],
  ["icon.png.txt", null],
  ["icon", null],
  ["png", null],
  [".png", "png"],
])("%s is of kind %s", (path, kind) => {
  expect(iconKind(path)).toBe(kind);
});

test("sips writes the ten images iconutil names, then iconutil converts them", () => {
  expect(
    ICONSET_ENTRIES.map(({ file, pixels }) => `${file} ${pixels}`),
  ).toEqual([
    "icon_16x16.png 16",
    "icon_16x16@2x.png 32",
    "icon_32x32.png 32",
    "icon_32x32@2x.png 64",
    "icon_128x128.png 128",
    "icon_128x128@2x.png 256",
    "icon_256x256.png 256",
    "icon_256x256@2x.png 512",
    "icon_512x512.png 512",
    "icon_512x512@2x.png 1024",
  ]);
  const steps = icnsSteps(
    "/s/AppIcon.png",
    "/s/AppIcon.iconset",
    "/s/A.app/AppIcon.icns",
  );
  expect(steps.map(({ program, args }) => [program, ...args])).toEqual([
    ...ICONSET_ENTRIES.map(({ file, pixels }) => [
      "sips",
      "-z",
      `${pixels}`,
      `${pixels}`,
      "/s/AppIcon.png",
      "--out",
      `/s/AppIcon.iconset/${file}`,
    ]),
    [
      "iconutil",
      "-c",
      "icns",
      "/s/AppIcon.iconset",
      "-o",
      "/s/A.app/AppIcon.icns",
    ],
  ]);
  expect(steps.at(-1)).toMatchObject({
    flags: "-c icns",
    subject: "AppIcon.iconset",
  });
  expect(steps[0]).toMatchObject({
    flags: "-z 16 16",
    subject: "icon_16x16.png",
  });
});
