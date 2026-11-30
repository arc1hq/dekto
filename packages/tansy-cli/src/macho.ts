import { PackageError } from "./macos-bundle.js";

// The one thing `tansy package` reads from the runner binary: the minimum macOS its
// LC_BUILD_VERSION states, which becomes Info.plist's LSMinimumSystemVersion so the two
// never disagree. The binary is untrusted input (`--runner` names any file), so every
// offset is checked against the bytes there are. Constants are from the macOS SDK's
// <mach-o/loader.h>, <mach-o/fat.h> and <mach/machine.h>.

/** `MH_MAGIC_64`, read little-endian: a 64-bit Mach-O of this machine's byte order. */
const MH_MAGIC_64 = 0xfeedfacf;

/** `MH_CIGAM_64`: a 64-bit Mach-O of the other byte order. */
const MH_CIGAM_64 = 0xcffaedfe;

/** `MH_MAGIC`: a 32-bit Mach-O. */
const MH_MAGIC = 0xfeedface;

/** `FAT_MAGIC` and `FAT_MAGIC_64`, read big-endian, as fat headers are: a universal binary. */
const FAT_MAGICS: readonly number[] = [0xcafebabe, 0xcafebabf];

/** `CPU_TYPE_ARM64`: `CPU_TYPE_ARM` (12) with `CPU_ARCH_ABI64`. */
const CPU_TYPE_ARM64 = 0x0100000c;

/** `MH_EXECUTE`: a demand-paged executable. */
const MH_EXECUTE = 0x2;

/** `LC_BUILD_VERSION`: the platform and minimum OS the binary was built for. */
const LC_BUILD_VERSION = 0x32;

/** `PLATFORM_MACOS`. */
const PLATFORM_MACOS = 1;

/** `sizeof(struct mach_header_64)`. */
const HEADER_BYTES = 32;

/** `sizeof(struct load_command)`: `cmd` and `cmdsize`. */
const LOAD_COMMAND_BYTES = 8;

/** `sizeof(struct build_version_command)` without its tool entries. */
const BUILD_VERSION_BYTES = 24;

/**
 * The minimum macOS that the arm64 executable `binary` states in its LC_BUILD_VERSION, as
 * `<major>.<minor>` or `<major>.<minor>.<patch>` when the patch is not 0. `binary` may end
 * right after its load commands. Refuses, naming `path`, anything else: not a Mach-O, a
 * universal binary, another CPU, not an executable, load commands that run past the bytes
 * or past `sizeofcmds`, or no single macOS LC_BUILD_VERSION.
 */
export function minimumMacos(binary: Uint8Array, path: string): string {
  const bytes = Buffer.from(
    binary.buffer,
    binary.byteOffset,
    binary.byteLength,
  );
  const refuse = (reason: string) =>
    new PackageError(`the runner ${path} ${reason}`);
  if (bytes.byteLength < 4)
    throw refuse("is not a Mach-O executable; pass an arm64 tansy-runner");
  if (FAT_MAGICS.includes(bytes.readUInt32BE(0)))
    throw refuse(
      "is a universal binary; tansy package takes an arm64-only tansy-runner",
    );
  const magic = bytes.readUInt32LE(0);
  if (magic === MH_MAGIC || magic === MH_CIGAM_64)
    throw refuse("is not a 64-bit little-endian Mach-O, so it is not arm64");
  if (magic !== MH_MAGIC_64)
    throw refuse("is not a Mach-O executable; pass an arm64 tansy-runner");
  if (bytes.byteLength < HEADER_BYTES)
    throw refuse("ends inside its Mach-O header");
  const cpuType = bytes.readUInt32LE(4);
  if (cpuType !== CPU_TYPE_ARM64)
    throw refuse(
      `is built for CPU type 0x${cpuType.toString(16)}, not arm64 (0x${CPU_TYPE_ARM64.toString(16)})`,
    );
  if (bytes.readUInt32LE(12) !== MH_EXECUTE)
    throw refuse("is a Mach-O file but not an executable");
  const commands = bytes.readUInt32LE(16);
  const end = HEADER_BYTES + bytes.readUInt32LE(20);
  if (end > bytes.byteLength) throw refuse("ends inside its load commands");
  let minimum: string | null = null;
  let offset = HEADER_BYTES;
  for (let index = 0; index < commands; index++) {
    if (offset + LOAD_COMMAND_BYTES > end)
      throw refuse(`has load command ${index} past its sizeofcmds`);
    const command = bytes.readUInt32LE(offset);
    const size = bytes.readUInt32LE(offset + 4);
    // A size below a load command's own would never advance, or overlap the next.
    if (size < LOAD_COMMAND_BYTES || offset + size > end)
      throw refuse(`has load command ${index} with a size of ${size} bytes`);
    if (command === LC_BUILD_VERSION) {
      if (size < BUILD_VERSION_BYTES)
        throw refuse(`has an LC_BUILD_VERSION of only ${size} bytes`);
      if (minimum !== null) throw refuse("has more than one LC_BUILD_VERSION");
      const platform = bytes.readUInt32LE(offset + 8);
      if (platform !== PLATFORM_MACOS)
        throw refuse(`is built for platform ${platform}, not macOS`);
      minimum = version(bytes.readUInt32LE(offset + 12));
    }
    offset += size;
  }
  if (minimum === null)
    throw refuse("states no minimum macOS (it has no LC_BUILD_VERSION)");
  return minimum;
}

/** A version encoded in nibbles `xxxx.yy.zz`, as LC_BUILD_VERSION's `minos` is. */
function version(encoded: number): string {
  const major = encoded >>> 16;
  const minor = (encoded >>> 8) & 0xff;
  const patch = encoded & 0xff;
  return patch === 0 ? `${major}.${minor}` : `${major}.${minor}.${patch}`;
}
