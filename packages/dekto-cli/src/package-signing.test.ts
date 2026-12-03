import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test, vi } from "vitest";
import { PackageError } from "./macos-bundle.js";
import { packagedLines } from "./main.js";
import { MAX_ZIP_DIRECTORY_BYTES, type Rename } from "./package.js";
import {
  app,
  type Call,
  CONFIG,
  fakeRun,
  JANE,
  type Options,
  packageAt,
  packagedOnce,
  RUNTIME_DESCRIPTION,
  refusedBeforeWork,
  SHA1,
  snapshot,
  TWIN,
} from "./package.test-helper.js";
import { writeFiles } from "./update.test-helper.js";
import { zipOf } from "./zip.test-helper.js";
import { zipEntryNames } from "./zip-entries.js";

// Developer ID signing and --zip with fake tools: security lists made-up identities and
// nothing reads a keychain. The real codesign -dv and ditto are in signing.test.ts and
// zip-entries.test.ts.

// As in update-build.test.ts: pnpm's shims put this repository's packages in NODE_PATH.
beforeAll(() => void vi.stubEnv("NODE_PATH", ""));

afterAll(() => void vi.unstubAllEnvs());

const FIND_IDENTITY: Call = [
  "security",
  ["find-identity", "-v", "-p", "codesigning"],
];

const MARKER = "Notes.app/Contents/Resources/dekto/launch.json";

/** The staged app the first codesign call signed. */
function stagedApp(calls: readonly Call[]): string {
  return calls.find(([program]) => program === "codesign")?.[1].at(-1) ?? "";
}

/** The codesign calls that sign `staged` with Jane's identity and check it. */
function developerIdCalls(staged: string): Call[] {
  return [
    [
      "codesign",
      [
        "--force",
        "--sign",
        SHA1.jane,
        "--options",
        "runtime",
        "--timestamp",
        staged,
      ],
    ],
    ["codesign", ["--verify", "--strict", staged]],
    ["codesign", ["-dv", staged]],
  ];
}

/** The codesign calls that sign `staged` ad hoc and verify it. */
function adHocCalls(staged: string): Call[] {
  return [
    ["codesign", ["--force", "--sign", "-", staged]],
    ["codesign", ["--verify", "--strict", staged]],
  ];
}

test("--sign with a Developer ID identity checks it, then signs by its SHA-1 with the hardened runtime and a timestamp, and checks the runtime flag", async () => {
  const paths = app();
  const fake = fakeRun();
  const result = await packageAt(paths, { ...fake, sign: JANE });
  expect(result).toMatchObject({
    type: "packaged",
    app: join(paths.root, "dist/Notes.app"),
    identity: { name: JANE, sha1: SHA1.jane },
  });
  expect(result).not.toHaveProperty("zip");
  const staged = stagedApp(fake.calls);
  expect(staged).toMatch(
    new RegExp(`^${paths.root}/dist/\\.package-[^/]+/Notes\\.app$`),
  );
  expect(fake.calls).toEqual([FIND_IDENTITY, ...developerIdCalls(staged)]);
  expect(readdirSync(join(paths.root, "dist"))).toEqual(["Notes.app"]);
});

test.each<[string, Options, string | undefined]>([
  [
    "the configured identity",
    { dekto: { ...CONFIG, signing: { identity: JANE } } },
    JANE,
  ],
  [
    "a configured SHA-1",
    { dekto: { ...CONFIG, signing: { identity: SHA1.jane.toLowerCase() } } },
    JANE,
  ],
  ["--sign", { sign: SHA1.jane }, JANE],
  // TWIN alone is refused as listed twice, so the flag must have won.
  [
    "--sign over the configured identity",
    { dekto: { ...CONFIG, signing: { identity: TWIN } }, sign: JANE },
    JANE,
  ],
  [
    "--sign - over the configured identity",
    { dekto: { ...CONFIG, signing: { identity: JANE } }, sign: "-" },
    undefined,
  ],
  ["--sign - alone", { sign: "-" }, undefined],
  ["neither", {}, undefined],
])("signs with %s", async (_, options, name) => {
  const paths = app();
  const fake = fakeRun();
  const result = await packageAt(paths, { ...fake, ...options });
  const staged = stagedApp(fake.calls);
  if (name === undefined) {
    // Ad hoc, as without the flag: the keychain is never asked.
    expect(result).not.toHaveProperty("identity");
    expect(fake.calls).toEqual(adHocCalls(staged));
  } else {
    expect(result).toMatchObject({ identity: { name, sha1: SHA1.jane } });
    expect(fake.calls).toEqual([FIND_IDENTITY, ...developerIdCalls(staged)]);
  }
});

test.each<[string, Options, string]>([
  [
    "an identity the keychain does not list",
    { sign: "Developer ID Application: Nobody (NOBODY0000)" },
    '--sign "Developer ID Application: Nobody (NOBODY0000)" names no valid code-signing identity in the keychain; security find-identity -v -p codesigning lists the valid ones: give a Developer ID Application identity\'s full name, in quotes, or its SHA-1',
  ],
  [
    "a name the keychain lists twice",
    { sign: TWIN },
    `--sign ${JSON.stringify(TWIN)} names 2 valid code-signing identities in the keychain (${SHA1.twinA}, ${SHA1.twinB}); give the SHA-1 of the one to sign with, as security find-identity -v -p codesigning lists it`,
  ],
  [
    "an identity that is not a Developer ID Application one",
    { dekto: { ...CONFIG, signing: { identity: SHA1.development } } },
    `package.json "dekto".signing.identity "${SHA1.development}" is "Apple Development: jane@example.com (VWXYZ67890)", not a Developer ID Application identity, which an app needs to be handed out and notarized; to sign for this Mac only, leave the identity out (ad hoc is the default) or pass --sign -`,
  ],
])(
  "%s is refused after asking the keychain, before anything is bundled or written",
  async (_, options, message) => {
    const paths = app();
    const fake = fakeRun();
    await refusedBeforeWork(
      paths,
      { ...fake, ...options },
      new PackageError(message),
    );
    expect(fake.calls).toEqual([FIND_IDENTITY]);
    expect(fake.asked).toEqual([]);
  },
);

test("a refused identity leaves an earlier app and zip as they were", async () => {
  const paths = app();
  const { before, files } = await packagedOnce(paths, { zip: true });
  const zip = readFileSync(join(paths.root, "dist/Notes.zip"));
  const fake = fakeRun();
  await expect(
    packageAt(paths, { ...fake, sign: TWIN, zip: true }),
  ).rejects.toThrow(PackageError);
  expect(fake.calls).toEqual([FIND_IDENTITY]);
  expect(files()).toEqual(before);
  expect(readFileSync(join(paths.root, "dist/Notes.zip"))).toEqual(zip);
  expect(readdirSync(join(paths.root, "dist")).sort()).toEqual([
    "Notes.app",
    "Notes.zip",
  ]);
});

test("security failing is refused with its first line of stderr, before any work", async () => {
  const paths = app();
  const fake = fakeRun((_, program) => program === "security");
  await refusedBeforeWork(
    paths,
    { ...fake, sign: JANE },
    new PackageError(
      "security find-identity -v -p codesigning failed for the keychain's code-signing identities: Notes.app: a sealed resource is missing or invalid",
    ),
  );
  expect(fake.calls).toEqual([FIND_IDENTITY]);
});

test.each<[string, () => Options, string]>([
  [
    "a signature without the runtime flag",
    () => ({
      ...fakeRun(
        undefined,
        undefined,
        undefined,
        RUNTIME_DESCRIPTION.replace(
          "flags=0x10000(runtime)",
          "flags=0x0(none)",
        ),
      ),
    }),
    "codesign signed Notes.app without the hardened runtime (codesign -dv shows no runtime flag), which a Developer ID app needs to be notarized",
  ],
  [
    "codesign -dv failing",
    () => ({ ...fakeRun((args) => args[0] === "-dv") }),
    "codesign -dv failed for Notes.app: Notes.app: a sealed resource is missing or invalid",
  ],
  [
    "the Developer ID signing failing",
    () => ({ ...fakeRun((args) => args.includes("--timestamp")) }),
    `codesign --force --sign ${SHA1.jane} --options runtime --timestamp failed for Notes.app: Notes.app: a sealed resource is missing or invalid`,
  ],
])(
  "%s leaves the old app and zip untouched, zips nothing and leaves no staging",
  async (_, tools, message) => {
    const paths = app();
    const { before, files } = await packagedOnce(paths, { zip: true });
    const zip = readFileSync(join(paths.root, "dist/Notes.zip"));
    const options = tools();
    await expect(
      packageAt(paths, { ...options, sign: JANE, zip: true }),
    ).rejects.toThrow(new PackageError(message));
    expect(files()).toEqual(before);
    expect(readFileSync(join(paths.root, "dist/Notes.zip"))).toEqual(zip);
    expect(readdirSync(join(paths.root, "dist")).sort()).toEqual([
      "Notes.app",
      "Notes.zip",
    ]);
  },
);

test("--zip zips the signed app in staging with ditto and moves the zip beside the app", async () => {
  const paths = app();
  const fake = fakeRun();
  const result = await packageAt(paths, { ...fake, sign: JANE, zip: true });
  const zip = join(paths.root, "dist/Notes.zip");
  expect(result).toMatchObject({
    type: "packaged",
    app: join(paths.root, "dist/Notes.app"),
    zip,
  });
  const staged = stagedApp(fake.calls);
  const stagedZip = staged.replace(/Notes\.app$/, "Notes.zip");
  // After signing and every check: the zip holds the app as it was signed.
  expect(fake.calls).toEqual([
    FIND_IDENTITY,
    ...developerIdCalls(staged),
    ["ditto", ["-c", "-k", "--norsrc", "--keepParent", staged, stagedZip]],
  ]);
  expect(readdirSync(join(paths.root, "dist")).sort()).toEqual([
    "Notes.app",
    "Notes.zip",
  ]);
  expect(zipEntryNames(zip, MAX_ZIP_DIRECTORY_BYTES)?.map(String)).toEqual([
    MARKER,
  ]);
});

test("--zip with ad hoc signing zips after the two codesign calls", async () => {
  const paths = app();
  const fake = fakeRun();
  expect(await packageAt(paths, { ...fake, zip: true })).toMatchObject({
    zip: join(paths.root, "dist/Notes.zip"),
  });
  const staged = stagedApp(fake.calls);
  expect(fake.calls).toEqual([
    ...adHocCalls(staged),
    [
      "ditto",
      [
        "-c",
        "-k",
        "--norsrc",
        "--keepParent",
        staged,
        staged.replace(/app$/, "zip"),
      ],
    ],
  ]);
});

test("a zip dekto package wrote is replaced, and without --zip any zip is left alone", async () => {
  const paths = app();
  const zip = join(paths.root, "dist/Notes.zip");
  mkdirSync(join(paths.root, "dist"));
  writeFileSync(zip, zipOf(["Notes.app/", MARKER, "Notes.app/old"], "old"));
  await packageAt(paths, { zip: true });
  expect(zipEntryNames(zip, MAX_ZIP_DIRECTORY_BYTES)?.map(String)).toEqual([
    MARKER,
  ]);
  // Not asked for: neither checked nor replaced, even when it is not ours.
  writeFileSync(zip, "mine");
  await packageAt(paths);
  expect(readFileSync(zip, "utf8")).toBe("mine");
});

test("the zip marker holds the name as written, as the app's directory does: one with the name decomposed is not dekto package's", async () => {
  const name = "H\u00e9llo";
  const dekto = { ...CONFIG, name };
  const paths = app();
  const zip = join(paths.root, `dist/${name}.zip`);
  const marker = `${name}.app/Contents/Resources/dekto/launch.json`;
  mkdirSync(join(paths.root, "dist"));
  writeFileSync(
    zip,
    zipOf(["He\u0301llo.app/Contents/Resources/dekto/launch.json"]),
  );
  await expect(packageAt(paths, { dekto, zip: true })).rejects.toThrow(
    new PackageError(
      `${zip} exists, but dekto package did not write it (it is not a zip with ${marker}); remove it yourself or pass another --out`,
    ),
  );
  writeFileSync(zip, zipOf([marker], "old"));
  const { run, calls } = fakeRun();
  await packageAt(paths, { dekto, zip: true, run });
  // ditto is given the staged app as written, and the zip it made is read back for it.
  expect(calls.find(([program]) => program === "ditto")?.[1].at(-2)).toMatch(
    new RegExp(`/${name}\\.app$`),
  );
  expect(zipEntryNames(zip, MAX_ZIP_DIRECTORY_BYTES)?.map(String)).toEqual([
    marker,
  ]);
});

test("an app and zip packaged before the executable's name was decomposed are replaced", async () => {
  // U+2126 OHM SIGN decomposes to U+03A9, but codesign verified an executable named with
  // it, so such an app could be packaged before: its executable named as written.
  const name = "\u2126 Notes";
  const paths = app();
  const dist = join(paths.root, "dist");
  const marker = `${name}.app/Contents/Resources/dekto/launch.json`;
  writeFiles(join(dist, `${name}.app`), {
    [`Contents/MacOS/${name}`]: "old runner",
    "Contents/Resources/dekto/launch.json": "{}",
  });
  writeFileSync(
    join(dist, `${name}.zip`),
    zipOf(
      [`${name}.app/`, marker, `${name}.app/Contents/MacOS/${name}`],
      "old",
    ),
  );
  expect(
    await packageAt(paths, { dekto: { ...CONFIG, name }, zip: true }),
  ).toMatchObject({ type: "packaged", app: join(dist, `${name}.app`) });
  expect(readdirSync(dist).sort()).toEqual([`${name}.app`, `${name}.zip`]);
  expect(readdirSync(join(dist, `${name}.app/Contents/MacOS`))).toEqual([
    "\u03a9 Notes",
  ]);
  expect(
    zipEntryNames(join(dist, `${name}.zip`), MAX_ZIP_DIRECTORY_BYTES)?.map(
      String,
    ),
  ).toEqual([marker]);
});

test.each<[string, (zip: string, root: string) => void]>([
  ["a file that is not a zip", (zip) => writeFileSync(zip, "mine")],
  [
    "a zip without the marker",
    (zip) =>
      writeFileSync(
        zip,
        zipOf(["Notes.app/", "Notes.app/Contents/Info.plist"]),
      ),
  ],
  [
    "a zip of another app",
    (zip) =>
      writeFileSync(
        zip,
        zipOf(["Other.app/Contents/Resources/dekto/launch.json"]),
      ),
  ],
  [
    "a zip with the marker's name inside another path",
    (zip) => writeFileSync(zip, zipOf([`x/${MARKER}`])),
  ],
  [
    "a zip64 zip",
    (zip) => {
      const bytes = zipOf([MARKER]);
      bytes.writeUInt32LE(0xffffffff, bytes.length - 22 + 16);
      writeFileSync(zip, bytes);
    },
  ],
  ["a directory", (zip) => mkdirSync(zip)],
  [
    "a symlink to a zip dekto package wrote",
    (zip, root) => {
      writeFileSync(join(root, "ours.zip"), zipOf([MARKER]));
      symlinkSync(join(root, "ours.zip"), zip);
    },
  ],
])(
  "with --zip, an existing %s is refused before any work and left alone",
  async (_, make) => {
    const paths = app();
    const zip = join(paths.root, "dist/Notes.zip");
    mkdirSync(join(paths.root, "dist"));
    make(zip, paths.root);
    const before = snapshot(join(paths.root, "dist"));
    let asked = false;
    const fake = fakeRun();
    await expect(
      packageAt(paths, {
        ...fake,
        sign: JANE,
        zip: true,
        runner: async () => {
          asked = true;
          return paths.runner;
        },
      }),
    ).rejects.toThrow(
      new PackageError(
        `${zip} exists, but dekto package did not write it (it is not a zip with ${MARKER}); remove it yourself or pass another --out`,
      ),
    );
    expect(asked).toBe(false);
    // Checked before the keychain is asked.
    expect(fake.calls).toEqual([]);
    expect(snapshot(join(paths.root, "dist"))).toEqual(before);
  },
);

test("a zip ditto made without the app is refused, and the old app and zip stay", async () => {
  const paths = app();
  const { before, files } = await packagedOnce(paths, { zip: true });
  const zip = readFileSync(join(paths.root, "dist/Notes.zip"));
  const fake = fakeRun();
  const run: typeof fake.run = (program, args) => {
    const output = fake.run(program, args);
    if (program === "ditto")
      writeFileSync(args.at(-1) ?? "", zipOf(["Notes.app/"]));
    return output;
  };
  await expect(packageAt(paths, { ...fake, run, zip: true })).rejects.toThrow(
    new PackageError(
      `the Notes.zip ditto made has no ${MARKER}, so it is not a zip of the app`,
    ),
  );
  const failing = fakeRun((_, program) => program === "ditto");
  await expect(packageAt(paths, { ...failing, zip: true })).rejects.toThrow(
    new PackageError(
      "ditto -c -k --norsrc --keepParent failed for Notes.zip: Notes.app: a sealed resource is missing or invalid",
    ),
  );
  expect(files()).toEqual(before);
  expect(readFileSync(join(paths.root, "dist/Notes.zip"))).toEqual(zip);
  expect(readdirSync(join(paths.root, "dist")).sort()).toEqual([
    "Notes.app",
    "Notes.zip",
  ]);
});

test("a zip ditto made with an entry outside the app, such as __MACOSX/, is refused, and the old app and zip stay", async () => {
  const paths = app();
  const { before, files } = await packagedOnce(paths, { zip: true });
  const zip = readFileSync(join(paths.root, "dist/Notes.zip"));
  const fake = fakeRun();
  const outside = "__MACOSX/Notes.app/Contents/._Info.plist";
  const run: typeof fake.run = (program, args) => {
    const output = fake.run(program, args);
    if (program === "ditto")
      writeFileSync(
        args.at(-1) ?? "",
        zipOf(["Notes.app/", MARKER, "__MACOSX/", outside]),
      );
    return output;
  };
  await expect(packageAt(paths, { ...fake, run, zip: true })).rejects.toThrow(
    new PackageError(
      `the Notes.zip ditto made holds __MACOSX/, which is outside Notes.app/, so it is not a zip of the app alone`,
    ),
  );
  // A name that only starts like the app's directory is outside it too.
  const sibling = (program: string, args: readonly string[]) => {
    const output = fake.run(program, args);
    if (program === "ditto")
      writeFileSync(args.at(-1) ?? "", zipOf([MARKER, "Notes.apps/x"]));
    return output;
  };
  await expect(
    packageAt(paths, { ...fake, run: sibling, zip: true }),
  ).rejects.toThrow(
    new PackageError(
      `the Notes.zip ditto made holds Notes.apps/x, which is outside Notes.app/, so it is not a zip of the app alone`,
    ),
  );
  expect(files()).toEqual(before);
  expect(readFileSync(join(paths.root, "dist/Notes.zip"))).toEqual(zip);
});

/** A rename that fails with EBUSY on the calls `failing` picks, counting from 1. */
function failingRename(failing: (count: number) => boolean): {
  rename: Rename;
  count: () => number;
} {
  let renames = 0;
  return {
    rename: (from, to) => {
      renames += 1;
      if (failing(renames))
        throw Object.assign(new Error("busy"), { code: "EBUSY" });
      renameSync(from, to);
    },
    count: () => renames,
  };
}

test.each<[string, number, number, (dist: string) => string]>([
  [
    "moving the old app aside",
    1,
    1,
    (dist) => `moving ${dist}/Notes.app aside failed (EBUSY)`,
  ],
  [
    "moving the new app into place",
    2,
    3,
    (dist) => `moving the new app to ${dist}/Notes.app failed (EBUSY)`,
  ],
  // The new app is moved back out and the old one back in.
  [
    "moving the new zip into place",
    3,
    5,
    (dist) => `moving the new zip to ${dist}/Notes.zip failed (EBUSY)`,
  ],
])(
  "a failure %s leaves the old app and zip as they were",
  async (_, failing, renames, message) => {
    const paths = app();
    const dist = join(paths.root, "dist");
    const { before, files } = await packagedOnce(paths, { zip: true });
    const zip = readFileSync(join(dist, "Notes.zip"));
    const rename = failingRename((count) => count === failing);
    await expect(
      packageAt(paths, { zip: true, rename: rename.rename }),
    ).rejects.toThrow(new PackageError(message(dist)));
    expect(rename.count()).toBe(renames);
    expect(files()).toEqual(before);
    expect(readFileSync(join(dist, "Notes.zip"))).toEqual(zip);
    expect(readdirSync(dist).sort()).toEqual(["Notes.app", "Notes.zip"]);
  },
);

test("if the new zip cannot be moved into place and the apps cannot be moved back, the staging directory is kept and the message says where", async () => {
  const paths = app();
  const dist = join(paths.root, "dist");
  const { before } = await packagedOnce(paths, { zip: true });
  const zip = readFileSync(join(dist, "Notes.zip"));
  const rename = failingRename((count) => count >= 3);
  const failure = packageAt(paths, { zip: true, rename: rename.rename });
  await expect(failure).rejects.toThrow(PackageError);
  const message = await failure.catch((error: Error) => error.message);
  const kept = /it is at (\S+\.previous\.app)$/.exec(`${message}`)?.[1] ?? "";
  expect(message).toBe(
    `the new zip could not be moved to ${dist}/Notes.zip, and the new app could not be moved back out of ${dist}/Notes.app, and the app that was there could not be moved back; it is at ${kept}`,
  );
  expect(snapshot(kept)).toEqual(before);
  // The old zip was never moved.
  expect(readFileSync(join(dist, "Notes.zip"))).toEqual(zip);
  expect(existsSync(join(dist, "Notes.app/Contents/Info.plist"))).toBe(true);
});

test("the success lines: the app and how it is signed, then the zip", () => {
  const base = {
    type: "packaged",
    app: "/a/dist/Notes.app",
    name: "Notes",
    version: "1.2.0",
    build: "7",
    warnings: [],
  } as const;
  expect(packagedLines("/a", base)).toEqual([
    "Packaged Notes 1.2.0 (build 7) as dist/Notes.app, signed ad hoc: it runs on this Mac, and a copy downloaded onto another Mac is blocked by Gatekeeper.",
  ]);
  expect(
    packagedLines("/a", {
      ...base,
      embedded: 12,
      identity: { name: JANE, sha1: SHA1.jane },
      zip: "/a/dist/Notes.zip",
    }),
  ).toEqual([
    `Packaged Notes 1.2.0 (build 7) as dist/Notes.app with update 12 embedded, signed by ${JANE} with the hardened runtime: notarize it with dekto notarize before you hand it out, or Gatekeeper blocks a downloaded copy.`,
    "Zipped it as dist/Notes.zip.",
  ]);
  // An identity's name is printed safely.
  expect(
    packagedLines("/a", {
      ...base,
      identity: {
        name: "Developer ID Application: \u001b[31mX",
        sha1: SHA1.jane,
      },
    })[0],
  ).not.toContain("\u001b");
});
