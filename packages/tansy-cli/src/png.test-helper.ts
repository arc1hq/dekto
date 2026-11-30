import { crc32, deflateSync } from "node:zlib";

// Small valid PNGs made in the test, so no binary fixture is needed: one flat colour,
// 8-bit RGBA, not interlaced. A 1024 px one deflates to a few KB.

/** The 8 bytes every PNG starts with. */
export const PNG_SIGNATURE = Buffer.from([
  0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
]);

/** One chunk: its length, type, data and the CRC of type and data. */
export function pngChunk(type: string, data: Uint8Array): Buffer {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([length, body, crc]);
}

/** An IHDR chunk's 13 bytes of data. */
export function ihdr(
  width: number,
  height: number,
  { depth = 8, colour = 6, interlace = 0 } = {},
): Buffer {
  const data = Buffer.alloc(13);
  data.writeUInt32BE(width, 0);
  data.writeUInt32BE(height, 4);
  data[8] = depth;
  data[9] = colour;
  data[12] = interlace;
  return data;
}

/** A PNG of `width` × `height` pixels of one opaque colour. */
export function png(width: number, height = width): Buffer {
  const row = Buffer.alloc(1 + width * 4);
  for (let pixel = 0; pixel < width; pixel += 1)
    row.set([0x2f, 0x6f, 0xc4, 0xff], 1 + pixel * 4);
  const rows = Buffer.concat(Array.from({ length: height }, () => row));
  return Buffer.concat([
    PNG_SIGNATURE,
    pngChunk("IHDR", ihdr(width, height)),
    pngChunk("IDAT", deflateSync(rows)),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}
