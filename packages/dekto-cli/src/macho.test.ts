import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { minimumMacos } from "./macho.js";
import { PackageError } from "./macos-bundle.js";

/** A release runner's header and load commands; fixtures/macho/README.md says how. */
const RUNNER_HEAD = readFileSync(
  new URL("../fixtures/macho/dekto-runner-head.bin", import.meta.url),
);

const MH_MAGIC_64 = 0xfeedfacf;
const CPU_TYPE_ARM64 = 0x0100000c;
const MH_EXECUTE = 2;
const LC_BUILD_VERSION = 0x32;
const LC_UUID = 0x1b;

/** One load command: its `cmd`, then its words after `cmdsize`. */
interface Command {
  readonly cmd: number;
  readonly words: readonly number[];
  /** A `cmdsize` other than the true one. */
  readonly size?: number;
}

/** A thin Mach-O executable header with `commands`, every field overridable. */
function macho({
  magic = MH_MAGIC_64,
  cpu = CPU_TYPE_ARM64,
  type = MH_EXECUTE,
  commands = [build(1, 0x000b0000)],
  count,
  sizeOfCommands,
}: {
  magic?: number;
  cpu?: number;
  type?: number;
  commands?: readonly Command[];
  count?: number;
  sizeOfCommands?: number;
} = {}): Buffer {
  const bodies = commands.map(({ cmd, words, size }) => {
    const body = Buffer.alloc(8 + 4 * words.length);
    body.writeUInt32LE(cmd, 0);
    body.writeUInt32LE(size ?? body.byteLength, 4);
    words.forEach(
      (word, index) => void body.writeUInt32LE(word, 8 + 4 * index),
    );
    return body;
  });
  const all = Buffer.concat(bodies);
  const header = Buffer.alloc(32);
  header.writeUInt32LE(magic, 0);
  header.writeUInt32LE(cpu, 4);
  header.writeUInt32LE(type, 12);
  header.writeUInt32LE(count ?? commands.length, 16);
  header.writeUInt32LE(sizeOfCommands ?? all.byteLength, 20);
  return Buffer.concat([header, all]);
}

/** An LC_BUILD_VERSION for `platform` with `minos`, no tools. */
function build(platform: number, minos: number): Command {
  return { cmd: LC_BUILD_VERSION, words: [platform, minos, 0x001a0400, 0] };
}

const uuid: Command = { cmd: LC_UUID, words: [1, 2, 3, 4] };

test("a release runner states macOS 11.0, read from its header alone", () => {
  expect(minimumMacos(RUNNER_HEAD, "runner")).toBe("11.0");
});

test.each([
  [0x000b0000, "11.0"],
  [0x000c0300, "12.3"],
  [0x000e0201, "14.2.1"],
  [0x001a0000, "26.0"],
])("minos 0x%s is %s, the patch only when it is not 0", (minos, shown) => {
  expect(
    minimumMacos(macho({ commands: [uuid, build(1, minos)] }), "runner"),
  ).toBe(shown);
});

test("the bytes may end right after the load commands, or go on, at any offset", () => {
  const bytes = macho();
  expect(minimumMacos(bytes, "runner")).toBe("11.0");
  expect(minimumMacos(Buffer.concat([bytes, Buffer.alloc(64)]), "r")).toBe(
    "11.0",
  );
  const view = Buffer.concat([Buffer.alloc(8, 0xff), bytes]).subarray(8);
  expect(minimumMacos(new Uint8Array(view), "runner")).toBe("11.0");
  expect(minimumMacos(view, "runner")).toBe("11.0");
});

const fat = Buffer.from("cafebabe00000002", "hex");
const fat64 = Buffer.from("cafebabf00000002", "hex");

test.each<[string, Buffer, string]>([
  [
    "an empty file",
    Buffer.alloc(0),
    "is not a Mach-O executable; pass an arm64 dekto-runner",
  ],
  [
    "a script",
    Buffer.from("#!/bin/sh\n"),
    "is not a Mach-O executable; pass an arm64 dekto-runner",
  ],
  [
    "a universal binary",
    fat,
    "is a universal binary; dekto package takes an arm64-only dekto-runner",
  ],
  [
    "a 64-bit universal binary",
    fat64,
    "is a universal binary; dekto package takes an arm64-only dekto-runner",
  ],
  [
    "a 32-bit Mach-O",
    macho({ magic: 0xfeedface }),
    "is not a 64-bit little-endian Mach-O, so it is not arm64",
  ],
  [
    "a big-endian Mach-O",
    macho({ magic: 0xcffaedfe }),
    "is not a 64-bit little-endian Mach-O, so it is not arm64",
  ],
  ["a cut header", macho().subarray(0, 31), "ends inside its Mach-O header"],
  [
    "an x86_64 binary",
    macho({ cpu: 0x01000007 }),
    "is built for CPU type 0x1000007, not arm64 (0x100000c)",
  ],
  ["a dylib", macho({ type: 6 }), "is a Mach-O file but not an executable"],
  [
    "cut load commands",
    macho().subarray(0, 40),
    "ends inside its load commands",
  ],
  [
    "more commands than sizeofcmds holds",
    macho({ count: 2 }),
    "has load command 1 past its sizeofcmds",
  ],
  [
    "a load command of size 0",
    macho({ commands: [{ ...uuid, size: 0 }] }),
    "has load command 0 with a size of 0 bytes",
  ],
  [
    "a load command past sizeofcmds",
    macho({ commands: [{ ...uuid, size: 64 }] }),
    "has load command 0 with a size of 64 bytes",
  ],
  [
    "a short LC_BUILD_VERSION",
    macho({ commands: [{ cmd: LC_BUILD_VERSION, words: [1, 2] }] }),
    "has an LC_BUILD_VERSION of only 16 bytes",
  ],
  [
    "two LC_BUILD_VERSIONs",
    macho({ commands: [build(1, 0x000b0000), build(1, 0x000c0000)] }),
    "has more than one LC_BUILD_VERSION",
  ],
  [
    "an iOS binary",
    macho({ commands: [build(2, 0x000e0000)] }),
    "is built for platform 2, not macOS",
  ],
  [
    "no LC_BUILD_VERSION",
    macho({ commands: [uuid] }),
    "states no minimum macOS (it has no LC_BUILD_VERSION)",
  ],
])("%s is refused by name", (_, bytes, reason) => {
  expect(() => minimumMacos(bytes, "/x/runner")).toThrow(
    new PackageError(`the runner /x/runner ${reason}`),
  );
});
