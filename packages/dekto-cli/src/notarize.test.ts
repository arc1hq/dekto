import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join } from "node:path";
import { expect, test } from "vitest";
import { PackageError } from "./macos-bundle.js";
import { notarizedLines } from "./main.js";
import {
  MAX_LISTED_ISSUES,
  type Notarized,
  type NotarizeRequest,
  notarizeApp,
} from "./notarize.js";
import {
  MAX_ZIP_DIRECTORY_BYTES,
  type Rename,
  type Run,
  type RunOutput,
} from "./package.js";
import { snapshot } from "./package.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";
import { zipOf } from "./zip.test-helper.js";
import { zipEntryNames } from "./zip-entries.js";

// `dekto notarize` with fakes of codesign, ditto, notarytool and stapler: nothing here
// contacts Apple or reads a keychain. notarytool's JSON is built from the shapes in
// Apple's documentation and from memory, not captured from a run; a real run confirms
// them. The Developer ID description is the real `codesign -dvv` of a notarized app on
// this Mac, with its names replaced.

const PROFILE = "notes-notary";

const ID = "2efe2717-52ef-43a5-96dc-0797e4ca1041";

const MARKER = "Notes.app/Contents/Resources/dekto/launch.json";

/** What `codesign -dvv` writes to stderr for a Developer ID app with the runtime. */
const DEVELOPER_ID = `Executable=/x/dist/Notes.app/Contents/MacOS/Notes
Identifier=com.example.notes
Format=app bundle with Mach-O thin (arm64)
CodeDirectory v=20500 size=43265 flags=0x10000(runtime) hashes=1341+7 location=embedded
Signature size=9057
Authority=Developer ID Application: Jane Doe (ABCDE12345)
Authority=Developer ID Certification Authority
Authority=Apple Root CA
Timestamp=27 Oct, 2026 at 10:10:28 PM
Info.plist entries=10
TeamIdentifier=ABCDE12345
Runtime Version=27.0.0
Sealed Resources version=2 rules=13 files=5
Internal requirements count=1 size=184
`;

/** What `codesign -dvv` writes for an app signed ad hoc without the runtime (real). */
const AD_HOC = `Executable=/x/dist/Notes.app/Contents/MacOS/Notes
Identifier=com.example.notes
Format=app bundle with Mach-O thin (arm64)
CodeDirectory v=20400 size=323 flags=0x2(adhoc) hashes=3+3 location=embedded
Signature=adhoc
Info.plist entries=10
TeamIdentifier=not set
Sealed Resources version=2 rules=13 files=5
Internal requirements count=0 size=12
`;

/** notarytool's answer to `submit --wait --output-format json`, with `fields` (an id). */
function submitted(status: string, fields: object = { id: ID }): string {
  return `${JSON.stringify({ ...fields, message: "Processing complete", status })}\n`;
}

/** One issue of a notarization log. */
function issue(path: string, message: string) {
  return {
    severity: "error",
    code: null,
    path,
    message,
    docUrl: "https://developer.apple.com/documentation/security",
    architecture: "arm64",
  };
}

/** What `notarytool log <id>` prints for a submission with `issues`. */
function log(issues: unknown): string {
  return `${JSON.stringify({
    logFormatVersion: 1,
    jobId: ID,
    status: "Invalid",
    statusSummary: "Archive contains critical validation errors",
    statusCode: 4000,
    archiveFilename: "Notes.zip",
    uploadDate: "2026-11-30T12:00:00.000Z",
    sha256: "0".repeat(64),
    ticketContents: null,
    issues,
  })}\n`;
}

const ISSUES = [
  issue(
    "Notes.zip/Notes.app/Contents/MacOS/Notes",
    "The signature does not include a secure timestamp.",
  ),
  issue(
    "Notes.zip/Notes.app/Contents/MacOS/Notes",
    "The executable does not have the hardened runtime enabled.",
  ),
];

/** One recorded run: the program and its arguments. */
type Call = readonly [string, readonly string[]];

/** A failed run: its stderr, and what it wrote to stdout before it failed. */
interface Failure {
  readonly stderr: string;
  readonly stdout?: string;
}

/** What one tool answers: its stdout (stderr for `codesign -dvv`), or a failure. */
type Answer = string | Failure;

/** The tools, by the name {@link toolOf} gives a run. */
type Tool =
  | "codesign --verify"
  | "codesign -dvv"
  | "ditto"
  | "notarytool submit"
  | "notarytool log"
  | "stapler staple"
  | "stapler validate";

function toolOf(program: string, args: readonly string[]): string {
  if (program === "xcrun") return args.slice(0, 2).join(" ");
  if (program === "codesign") return `codesign ${args[0]}`;
  return program;
}

const ANSWERS: Record<Tool, Answer> = {
  "codesign --verify": "",
  "codesign -dvv": DEVELOPER_ID,
  ditto: "",
  "notarytool submit": submitted("Accepted"),
  "notarytool log": log(ISSUES),
  "stapler staple": "",
  "stapler validate": "",
};

/** The fakes and what they were asked, in order. */
interface Fakes {
  readonly run: Run;
  readonly runOutput: RunOutput;
  readonly report: (text: string) => void;
  readonly calls: Call[];
  /** Each report, with how many runs came before it. */
  readonly reported: { readonly text: string; readonly after: number }[];
}

/**
 * Fakes of every tool, answering as {@link ANSWERS} unless `answers` says otherwise. Its
 * ditto writes a zip whose only entry is the zipped app's launch.json, or with `dittoMakes`
 * those entries.
 */
function fakes(
  answers: Partial<Record<Tool, Answer>> = {},
  dittoMakes?: (app: string) => string[],
): Fakes {
  const calls: Call[] = [];
  const reported: { text: string; after: number }[] = [];
  const answer = (program: string, args: readonly string[]) => {
    calls.push([program, [...args]]);
    const tool = toolOf(program, args);
    const table: Partial<Record<string, Answer>> = { ...ANSWERS, ...answers };
    const given = table[tool];
    if (given === undefined) throw new Error(`no fake for ${tool}`);
    if (typeof given !== "string")
      throw Object.assign(new Error("Command failed"), {
        stdout: given.stdout ?? "",
        stderr: given.stderr,
      });
    return given;
  };
  const run: Run = (program, args) => {
    const output = answer(program, args);
    if (program === "ditto") {
      const app = basename(args.at(-2) ?? "");
      writeFileSync(
        args.at(-1) ?? "",
        zipOf(
          dittoMakes?.(app) ?? [`${app}/Contents/Resources/dekto/launch.json`],
        ),
      );
    }
    return output;
  };
  const runOutput: RunOutput = (program, args) => ({
    stdout: "",
    stderr: answer(program, args),
  });
  const report = (text: string) =>
    void reported.push({ text, after: calls.length });
  return { run, runOutput, report, calls, reported };
}

/** A directory with `dist/Notes.app`, as dekto package writes it. */
function packaged(): { readonly dist: string; readonly app: string } {
  const root = realpathSync(temporaryDirectory());
  writeFiles(root, {
    "dist/Notes.app/Contents/Info.plist": "plist",
    "dist/Notes.app/Contents/MacOS/Notes": "runner",
    "dist/Notes.app/Contents/Resources/dekto/launch.json": "{}",
    "dist/Notes.app/Contents/Resources/dekto/package/bundle.js": "bundle",
  });
  const dist = join(root, "dist");
  return { dist, app: join(dist, "Notes.app") };
}

function notarize(
  fake: Fakes,
  app: string,
  options: Partial<NotarizeRequest> = {},
): Notarized {
  return notarizeApp({
    app,
    profile: PROFILE,
    platform: "darwin",
    run: fake.run,
    runOutput: fake.runOutput,
    report: fake.report,
    ...options,
  });
}

/** The PackageError `action` throws. */
function refusal(action: () => unknown): PackageError {
  try {
    action();
  } catch (error) {
    if (error instanceof PackageError) return error;
    throw error;
  }
  throw new Error("nothing was refused");
}

/** The upload zip ditto was asked to write, in the staging directory. */
function uploadOf(calls: readonly Call[]): string {
  return calls.find(([program]) => program === "ditto")?.[1].at(-1) ?? "";
}

/** The runs before the upload, which check the signature. */
function checks(app: string): Call[] {
  return [
    ["codesign", ["--verify", "--strict", app]],
    ["codesign", ["-dvv", app]],
  ];
}

/** The runs that zip and upload `app` as `upload`. */
function uploads(app: string, upload: string): Call[] {
  return [
    ["ditto", ["-c", "-k", "--norsrc", "--keepParent", app, upload]],
    [
      "xcrun",
      [
        "notarytool",
        "submit",
        upload,
        "--keychain-profile",
        PROFILE,
        "--wait",
        "--output-format",
        "json",
      ],
    ],
  ];
}

function staples(app: string): Call[] {
  return [
    ["xcrun", ["stapler", "staple", app]],
    ["xcrun", ["stapler", "validate", app]],
  ];
}

const LOG: Call = [
  "xcrun",
  ["notarytool", "log", ID, "--keychain-profile", PROFILE],
];

const SIGN_IT =
  'sign it with dekto package --sign "Developer ID Application: …", a Developer ID Application identity security find-identity -v -p codesigning lists';

const REFUSED = `Apple did not notarize Notes.app: notarytool gave the status "Invalid" for submission ${ID}, so nothing was stapled`;

const FETCH = `xcrun notarytool log ${ID} --keychain-profile ${PROFILE}`;

test("checks the signature, zips the app beside it, uploads and waits, then staples and validates the ticket, and removes the zip", () => {
  const { dist, app } = packaged();
  const fake = fakes();
  expect(notarize(fake, app)).toEqual({ app, name: "Notes", id: ID });
  const upload = uploadOf(fake.calls);
  expect(upload).toMatch(new RegExp(`^${dist}/\\.notarize-[^/]+/Notes\\.zip$`));
  expect(fake.calls).toEqual([
    ...checks(app),
    ...uploads(app, upload),
    ...staples(app),
  ]);
  // Told after the zip is made, before the upload waits.
  expect(fake.reported).toEqual([
    {
      text: "Uploading Notes.app to Apple's notary service and waiting for its answer; this can take minutes.",
      after: 3,
    },
  ]);
  expect(existsSync(dirname(upload))).toBe(false);
  expect(readdirSync(dist)).toEqual(["Notes.app"]);
});

test("a path given through a symlink notarizes the app it resolves to", () => {
  const { dist, app } = packaged();
  const link = join(dirname(dist), "Link.app");
  symlinkSync(app, link);
  const fake = fakes();
  expect(notarize(fake, link)).toMatchObject({ app, name: "Notes" });
  expect(fake.calls[0]).toEqual(["codesign", ["--verify", "--strict", app]]);
});

test("--zip zips the stapled app again and moves it beside the app", () => {
  const { dist, app } = packaged();
  const fake = fakes();
  expect(notarize(fake, app, { zip: true })).toEqual({
    app,
    name: "Notes",
    id: ID,
    zip: join(dist, "Notes.zip"),
  });
  const upload = uploadOf(fake.calls);
  const stapled = join(dirname(upload), "stapled", "Notes.zip");
  expect(fake.calls).toEqual([
    ...checks(app),
    ...uploads(app, upload),
    ...staples(app),
    ["ditto", ["-c", "-k", "--norsrc", "--keepParent", app, stapled]],
  ]);
  expect(existsSync(dirname(upload))).toBe(false);
  expect(readdirSync(dist).sort()).toEqual(["Notes.app", "Notes.zip"]);
  expect(
    zipEntryNames(join(dist, "Notes.zip"), MAX_ZIP_DIRECTORY_BYTES)?.map(
      String,
    ),
  ).toEqual([MARKER]);
});

test("--zip replaces a zip dekto wrote, and without --zip any zip is left alone", () => {
  const { dist, app } = packaged();
  const zip = join(dist, "Notes.zip");
  writeFileSync(zip, zipOf(["Notes.app/", MARKER, "Notes.app/old"], "old"));
  notarize(fakes(), app, { zip: true });
  expect(zipEntryNames(zip, MAX_ZIP_DIRECTORY_BYTES)?.map(String)).toEqual([
    MARKER,
  ]);
  writeFileSync(zip, "mine");
  notarize(fakes(), app);
  expect(readFileSync(zip, "utf8")).toBe("mine");
});

/** Expects `message` before anything is uploaded or written: only `runs` ran. */
function refusedBeforeUpload(
  make: (paths: { readonly dist: string; readonly app: string }) => {
    readonly path?: string;
    readonly options?: Partial<NotarizeRequest>;
    readonly answers?: Partial<Record<Tool, Answer>>;
  },
  message: (app: string) => string,
  runs: (app: string) => Call[],
) {
  const paths = packaged();
  const { path = paths.app, options = {}, answers = {} } = make(paths);
  const before = snapshot(dirname(paths.dist));
  const fake = fakes(answers);
  expect(refusal(() => notarize(fake, path, options)).message).toBe(
    message(paths.app),
  );
  expect(fake.calls).toEqual(runs(paths.app));
  expect(fake.reported).toEqual([]);
  expect(snapshot(dirname(paths.dist))).toEqual(before);
}

const NOT_OURS = (path: string) =>
  `${path} is not an app dekto package wrote (a <Name>.app directory with Contents/Resources/dekto/launch.json); pass the <Name>.app dekto package --sign wrote`;

test.each<
  [
    string,
    (paths: { readonly dist: string; readonly app: string }) => string,
    (path: string) => string,
  ]
>([
  [
    "an app without the marker",
    ({ app }) => {
      rmSync(join(app, "Contents/Resources/dekto/launch.json"));
      return app;
    },
    NOT_OURS,
  ],
  [
    "an app whose marker is a directory",
    ({ app }) => {
      const marker = join(app, "Contents/Resources/dekto/launch.json");
      rmSync(marker);
      mkdirSync(marker);
      return app;
    },
    NOT_OURS,
  ],
  [
    "a path that does not exist",
    ({ dist }) => join(dist, "Other.app"),
    NOT_OURS,
  ],
  [
    "a directory with the marker not named .app",
    ({ dist }) => {
      writeFiles(dist, { "Notes/Contents/Resources/dekto/launch.json": "{}" });
      return join(dist, "Notes");
    },
    NOT_OURS,
  ],
  [
    "a file named .app",
    ({ dist }) => {
      writeFileSync(join(dist, "File.app"), "");
      return join(dist, "File.app");
    },
    NOT_OURS,
  ],
  [
    "a directory with the marker named only .app",
    ({ dist }) => {
      writeFiles(dist, { ".app/Contents/Resources/dekto/launch.json": "{}" });
      return join(dist, ".app");
    },
    NOT_OURS,
  ],
])("%s is refused before anything runs", (_, make, message) => {
  let given = "";
  refusedBeforeUpload(
    (paths) => {
      given = make(paths);
      return { path: given };
    },
    () => message(given),
    () => [],
  );
});

test("another platform than macOS is refused before anything runs", () => {
  refusedBeforeUpload(
    () => ({ options: { platform: "linux" } }),
    () =>
      "dekto notarize runs macOS's notarytool and stapler, so it runs on macOS only, not linux",
    () => [],
  );
});

test.each<[string, Partial<Record<Tool, Answer>>, string, boolean]>([
  [
    "an app whose signature does not verify",
    {
      "codesign --verify": {
        stderr:
          "dist/Notes.app: code object is not signed at all\nIn architecture: arm64\n",
      },
    },
    `Notes.app is not signed, or its signature does not verify (codesign --verify --strict: dist/Notes.app: code object is not signed at all); ${SIGN_IT}`,
    false,
  ],
  [
    "an app signed ad hoc",
    { "codesign -dvv": AD_HOC },
    `Notes.app is signed ad hoc, which Apple does not notarize; ${SIGN_IT}`,
    true,
  ],
  [
    // Only the ad-hoc bit refuses it: the runtime is on, and the line names a Developer ID.
    "an app signed ad hoc with the runtime under a Developer ID authority line",
    {
      "codesign -dvv": DEVELOPER_ID.replace(
        "flags=0x10000(runtime)",
        "flags=0x10002(adhoc,runtime)",
      ),
    },
    `Notes.app is signed ad hoc, which Apple does not notarize; ${SIGN_IT}`,
    true,
  ],
  [
    // Only the authority refuses it: not ad hoc, and the runtime is on.
    "an app signed by an Apple Development certificate",
    {
      "codesign -dvv": DEVELOPER_ID.replace(
        "Authority=Developer ID Application: Jane Doe (ABCDE12345)\nAuthority=Developer ID Certification Authority",
        "Authority=Apple Development: jane@example.com (VWXYZ67890)\nAuthority=Apple Worldwide Developer Relations Certification Authority",
      ),
    },
    `Notes.app is signed by "Apple Development: jane@example.com (VWXYZ67890)", not by a Developer ID Application identity, which Apple needs to notarize it; ${SIGN_IT}`,
    true,
  ],
  [
    "an app whose description names no certificate",
    {
      "codesign -dvv": DEVELOPER_ID.replace(/^Authority=.*\n/gm, ""),
    },
    `Notes.app is signed without a certificate, not by a Developer ID Application identity, which Apple needs to notarize it; ${SIGN_IT}`,
    true,
  ],
  [
    "a Developer ID app without the hardened runtime",
    {
      "codesign -dvv": DEVELOPER_ID.replace(
        "flags=0x10000(runtime)",
        "flags=0x0(none)",
      ),
    },
    `Notes.app is signed without the hardened runtime (codesign -dvv shows no runtime flag), which Apple needs to notarize it; ${SIGN_IT}`,
    true,
  ],
  [
    "codesign -dvv failing",
    { "codesign -dvv": { stderr: "codesign: something went wrong\n" } },
    "codesign -dvv failed for Notes.app: codesign: something went wrong",
    true,
  ],
])(
  "%s is refused before anything is uploaded",
  (_, answers, message, described) => {
    refusedBeforeUpload(
      () => ({ answers }),
      () => message,
      (app) => checks(app).slice(0, described ? 2 : 1),
    );
  },
);

test.each<[string, (zip: string) => void]>([
  ["a file that is not a zip", (zip) => writeFileSync(zip, "mine")],
  [
    "a zip without the marker",
    (zip) => writeFileSync(zip, zipOf(["Notes.app/Contents/Info.plist"])),
  ],
  [
    "a zip of another app",
    (zip) =>
      writeFileSync(
        zip,
        zipOf(["Other.app/Contents/Resources/dekto/launch.json"]),
      ),
  ],
  ["a directory", (zip) => mkdirSync(zip)],
])(
  "with --zip, an existing %s is refused before anything runs and left alone",
  (_, make) => {
    refusedBeforeUpload(
      ({ dist }) => {
        make(join(dist, "Notes.zip"));
        return { options: { zip: true } };
      },
      (app) =>
        `${join(dirname(app), "Notes.zip")} exists, but dekto did not write it (it is not a zip with ${MARKER}); remove it yourself, or notarize without --zip`,
      () => [],
    );
  },
);

/**
 * Notarizes with `answers` and expects `message`, nothing stapled, the staging directory
 * removed and the directory as it was, with `--zip` and an earlier zip dekto wrote.
 */
function failsAfterUpload(
  answers: Partial<Record<Tool, Answer>>,
  message: string,
  after: (app: string, upload: string) => Call[],
  dittoMakes?: (app: string) => string[],
) {
  const { dist, app } = packaged();
  writeFileSync(join(dist, "Notes.zip"), zipOf([MARKER, "Notes.app/old"]));
  const before = snapshot(dist);
  const fake = fakes(answers, dittoMakes);
  expect(refusal(() => notarize(fake, app, { zip: true })).message).toBe(
    message,
  );
  const upload = uploadOf(fake.calls);
  expect(fake.calls).toEqual([...checks(app), ...after(app, upload)]);
  expect(existsSync(dirname(upload))).toBe(false);
  expect(snapshot(dist)).toEqual(before);
}

test("an Invalid submission fetches its log, lists its issues and staples nothing", () => {
  failsAfterUpload(
    { "notarytool submit": submitted("Invalid") },
    [
      `${REFUSED}. Its log lists 2 issues:`,
      "  Notes.zip/Notes.app/Contents/MacOS/Notes: The signature does not include a secure timestamp.",
      "  Notes.zip/Notes.app/Contents/MacOS/Notes: The executable does not have the hardened runtime enabled.",
      `${FETCH} shows the whole log.`,
    ].join("\n"),
    (app, upload) => [...uploads(app, upload), LOG],
  );
});

test(`a log with more than ${MAX_LISTED_ISSUES} issues lists the first ${MAX_LISTED_ISSUES} and counts the rest`, () => {
  const issues = Array.from({ length: MAX_LISTED_ISSUES + 3 }, (_, index) =>
    issue(`Notes.zip/Notes.app/${index}`, `problem ${index}`),
  );
  failsAfterUpload(
    {
      "notarytool submit": submitted("Rejected"),
      "notarytool log": log(issues),
    },
    [
      `${REFUSED.replace('"Invalid"', '"Rejected"')}. Its log lists ${MAX_LISTED_ISSUES + 3} issues:`,
      ...issues
        .slice(0, MAX_LISTED_ISSUES)
        .map((_, index) => `  Notes.zip/Notes.app/${index}: problem ${index}`),
      "  and 3 more",
      `${FETCH} shows the whole log.`,
    ].join("\n"),
    (app, upload) => [...uploads(app, upload), LOG],
  );
});

test.each<[string, unknown, string]>([
  ["null issues", null, "Its log lists 0 issues"],
  [
    "one issue without a path",
    [{ message: "Bad." }],
    "Its log lists 1 issue:\n  Bad.",
  ],
  [
    "an issue that is not an object, and one with lines in its text",
    [7, issue("a\nb", "line\none\u001b[2J")],
    "Its log lists 2 issues:\n  (no message)\n  a b: line one[2J",
  ],
])("a log with %s says so", (_, issues, listed) => {
  failsAfterUpload(
    {
      "notarytool submit": submitted("Invalid"),
      "notarytool log": log(issues),
    },
    `${REFUSED}. ${listed}\n${FETCH} shows the whole log.`,
    (app, upload) => [...uploads(app, upload), LOG],
  );
});

test("a submission refused with a non-zero exit and its JSON on stdout still fetches the log", () => {
  failsAfterUpload(
    {
      "notarytool submit": {
        stderr: "Error: submission was not accepted\n",
        stdout: submitted("Invalid"),
      },
      "notarytool log": log([]),
    },
    `${REFUSED}. Its log lists 0 issues\n${FETCH} shows the whole log.`,
    (app, upload) => [...uploads(app, upload), LOG],
  );
});

test("a log that cannot be fetched still reports the status", () => {
  failsAfterUpload(
    {
      "notarytool submit": submitted("Invalid"),
      "notarytool log": { stderr: "Error: HTTP status code: 500\n" },
    },
    `${REFUSED}; its log could not be fetched (Error: HTTP status code: 500): ${FETCH} shows it`,
    (app, upload) => [...uploads(app, upload), LOG],
  );
});

test("a log that is not JSON still reports the status", () => {
  failsAfterUpload(
    {
      "notarytool submit": submitted("Invalid"),
      "notarytool log": "not json",
    },
    `${REFUSED}; its log is not JSON: ${FETCH} shows it`,
    (app, upload) => [...uploads(app, upload), LOG],
  );
});

test("a refused submission without an id of the expected shape fetches no log", () => {
  for (const fields of [{}, { id: "-h" }, { id: "" }, { id: 7 }, { id: "a b" }])
    failsAfterUpload(
      { "notarytool submit": submitted("Invalid", fields) },
      `Apple did not notarize Notes.app: notarytool gave the status "Invalid" and no submission id, so nothing was stapled; xcrun notarytool history --keychain-profile ${PROFILE} lists your submissions`,
      uploads,
    );
});

test("notarytool failing reports the first line of its stderr and staples nothing", () => {
  failsAfterUpload(
    {
      "notarytool submit": {
        stderr:
          "\nError: HTTP status code: 401. Unable to authenticate.\nmore detail\n",
      },
    },
    "xcrun notarytool submit failed for Notes.app, so nothing was stapled: Error: HTTP status code: 401. Unable to authenticate.",
    uploads,
  );
});

test("notarytool failing with an Accepted status on stdout is still a failure", () => {
  failsAfterUpload(
    {
      "notarytool submit": {
        stderr: "Error: odd\n",
        stdout: submitted("Accepted"),
      },
    },
    "xcrun notarytool submit failed for Notes.app, so nothing was stapled: Error: odd",
    uploads,
  );
});

test.each([
  ["text", "Successfully uploaded file\n"],
  ["JSON without a status", '{"id":"x"}'],
  ["a JSON array", '["Accepted"]'],
  ["a status that is not a string", '{"id":"x","status":1}'],
])("notarytool answering %s staples nothing", (_, output) => {
  failsAfterUpload(
    { "notarytool submit": output },
    `xcrun notarytool submit gave no submission status as JSON for Notes.app, so nothing was stapled; xcrun notarytool history --keychain-profile ${PROFILE} lists your submissions`,
    uploads,
  );
});

test("an Accepted submission without an id is stapled", () => {
  const { app } = packaged();
  const fake = fakes({
    "notarytool submit": submitted("Accepted", { id: null }),
  });
  expect(notarize(fake, app)).toEqual({ app, name: "Notes", id: null });
  expect(fake.calls.slice(-2)).toEqual(staples(app));
});

test("stapling failing is reported, and nothing is validated or zipped", () => {
  failsAfterUpload(
    { "stapler staple": { stderr: "Could not staple the ticket.\n" } },
    "xcrun stapler staple failed for Notes.app: Could not staple the ticket.",
    (app, upload) => [...uploads(app, upload), ...staples(app).slice(0, 1)],
  );
});

test("validating failing is reported, and nothing is zipped", () => {
  failsAfterUpload(
    { "stapler validate": { stderr: "The validate action failed.\n" } },
    "xcrun stapler validate failed for Notes.app: The validate action failed.",
    (app, upload) => [...uploads(app, upload), ...staples(app)],
  );
});

test("ditto failing uploads nothing", () => {
  failsAfterUpload(
    { ditto: { stderr: "ditto: No space left on device\n" } },
    "ditto -c -k --norsrc --keepParent failed for Notes.zip: ditto: No space left on device",
    (app, upload) => uploads(app, upload).slice(0, 1),
  );
});

test("a zip ditto made without the marker uploads nothing", () => {
  failsAfterUpload(
    {},
    `the Notes.zip ditto made has no ${MARKER}, so it is not a zip of the app`,
    (app, upload) => uploads(app, upload).slice(0, 1),
    () => ["Notes.app/"],
  );
});

test("--zip failing to move the zip leaves the old one, and removes the staging directory", () => {
  const { dist, app } = packaged();
  const zip = join(dist, "Notes.zip");
  writeFileSync(zip, zipOf([MARKER, "Notes.app/old"]));
  const rename: Rename = () => {
    throw Object.assign(new Error("EXDEV"), { code: "EXDEV" });
  };
  const fake = fakes();
  expect(
    refusal(() => notarize(fake, app, { zip: true, rename })).message,
  ).toBe(`moving the new zip to ${zip} failed (EXDEV)`);
  expect(existsSync(dirname(uploadOf(fake.calls)))).toBe(false);
  expect(zipEntryNames(zip, MAX_ZIP_DIRECTORY_BYTES)?.map(String)).toEqual([
    MARKER,
    "Notes.app/old",
  ]);
});

test("a notarized app prints where it is and its submission, then with --zip the zip", () => {
  const app = "/work/notes/dist/Notes.app";
  expect(notarizedLines("/work/notes", { app, name: "Notes", id: ID })).toEqual(
    [
      `Apple notarized dist/Notes.app (submission ${ID}), and its ticket is stapled to it, so Gatekeeper lets a downloaded copy run.`,
    ],
  );
  expect(
    notarizedLines("/work/notes", {
      app,
      name: "Notes",
      id: null,
      zip: "/work/notes/dist/Notes.zip",
    }),
  ).toEqual([
    "Apple notarized dist/Notes.app, and its ticket is stapled to it, so Gatekeeper lets a downloaded copy run.",
    "Zipped it as dist/Notes.zip.",
  ]);
});
