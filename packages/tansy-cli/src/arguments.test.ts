import { expect, test } from "vitest";
import {
  BUILD_HELP,
  DEV_HELP,
  HELP,
  KEYGEN_HELP,
  NATIVE_HELP,
  NOTARIZE_HELP,
  PACKAGE_HELP,
  PUBLISH_HELP,
  parseCommand,
  UsageError,
} from "./arguments.js";

test.each([
  [["--help"], { type: "help", text: HELP }],
  [["dev", "--help"], { type: "help", text: DEV_HELP }],
  [["build", "--help"], { type: "help", text: BUILD_HELP }],
  [["keygen", "--help"], { type: "help", text: KEYGEN_HELP }],
  [["publish", "--help"], { type: "help", text: PUBLISH_HELP }],
  [["package", "--help"], { type: "help", text: PACKAGE_HELP }],
  [["package"], { type: "package", flags: {} }],
  [
    ["package", "--out", "dist/release", "--runner", "./r", "--build", "42"],
    {
      type: "package",
      flags: { out: "dist/release", runner: "./r", build: "42" },
    },
  ],
  [
    ["package", "--build=1.2.3"],
    { type: "package", flags: { build: "1.2.3" } },
  ],
  [
    ["package", "--embed", "../updates/12"],
    { type: "package", flags: { embed: "../updates/12" } },
  ],
  [
    ["package", "--sign", "Developer ID Application: Jane Doe (ABCDE12345)"],
    {
      type: "package",
      flags: { sign: "Developer ID Application: Jane Doe (ABCDE12345)" },
    },
  ],
  // codesign's name for ad hoc, which overrides "tansy".signing.
  [["package", "--sign", "-"], { type: "package", flags: { sign: "-" } }],
  [["package", "--sign=-"], { type: "package", flags: { sign: "-" } }],
  [["package", "--zip"], { type: "package", flags: { zip: true } }],
  [
    ["package", "--zip", "--sign", "1A2B3C4D5E6F708192A3B4C5D6E7F8091A2B3C4D"],
    {
      type: "package",
      flags: { zip: true, sign: "1A2B3C4D5E6F708192A3B4C5D6E7F8091A2B3C4D" },
    },
  ],
  [["notarize", "--help"], { type: "help", text: NOTARIZE_HELP }],
  [
    ["notarize", "dist/Notes.app", "--keychain-profile", "notes-notary"],
    {
      type: "notarize",
      flags: { app: "dist/Notes.app", profile: "notes-notary" },
    },
  ],
  [
    ["notarize", "--zip", "--keychain-profile=p", "Notes.app"],
    { type: "notarize", flags: { app: "Notes.app", profile: "p", zip: true } },
  ],
  [["dev"], { type: "dev", flags: {} }],
  [["dev", "src/app.tsx"], { type: "dev", flags: { entry: "src/app.tsx" } }],
  [
    [
      "dev",
      "--title",
      "My app",
      "--width=640",
      "--height",
      "480",
      "--min-width",
      "300",
      "--min-height=200",
      "--titlebar",
      "transparent:40",
      "--runner",
      "./runner",
      "main.tsx",
    ],
    {
      type: "dev",
      flags: {
        entry: "main.tsx",
        title: "My app",
        width: "640",
        height: "480",
        "min-width": "300",
        "min-height": "200",
        titlebar: "transparent:40",
        runner: "./runner",
      },
    },
  ],
  [["dev", "--title", ""], { type: "dev", flags: { title: "" } }],
])("%j parses", (argv, expected) => {
  expect(parseCommand(argv)).toEqual(expected);
});

test.each([
  [[], "no command given"],
  [["start"], "unknown command start"],
  [["dev", "a.tsx", "b.tsx"], "unexpected argument b.tsx"],
  [["dev", "--port", "80"], "'--port'"],
  [["dev", "-t"], "'-t'"],
  [["dev", "--title"], "--title"],
  [["dev", "--help=yes"], "--help"],
  [["dev", "--width", "1", "--width", "2"], "--width is given twice"],
  [["package", "src/app.tsx"], "unexpected argument src/app.tsx"],
  [["package", "--build", "1.0-beta"], "--build must be one to three"],
  [["package", "--build", ""], "--build must be one to three"],
  [["package", "--build", "1.2.3.4"], "--build must be one to three"],
  [["package", "--sign", ""], "--sign must not be empty"],
  [["package", "--sign"], "--sign"],
  [["package", "--sign", "-x"], "'--sign' argument is ambiguous"],
  [["package", "--sign", "a", "--sign", "b"], "--sign is given twice"],
  [["package", "--zip=yes"], "'--zip' does not take an argument"],
  [["package", "--zip", "--zip"], "--zip is given twice"],
  [["package", "--embed", ""], "--embed must not be empty"],
  [["package", "--embed"], "--embed"],
  [["package", "--embed", "a", "--embed", "b"], "--embed is given twice"],
  [["package", "--title", "Notes"], "'--title'"],
  [["package", "--out", "a", "--out", "b"], "--out is given twice"],
  [["notarize"], "name the <Name>.app to notarize"],
  [["notarize", "--keychain-profile", "p"], "name the <Name>.app to notarize"],
  [["notarize", "Notes.app"], "--keychain-profile is required"],
  [
    ["notarize", "Notes.app", "--keychain-profile", ""],
    "--keychain-profile must not be empty",
  ],
  [["notarize", "Notes.app", "--keychain-profile"], "--keychain-profile"],
  [
    ["notarize", "A.app", "B.app", "--keychain-profile", "p"],
    "unexpected argument B.app",
  ],
  [
    ["notarize", "A.app", "--keychain-profile", "p", "--keychain-profile", "q"],
    "--keychain-profile is given twice",
  ],
  [
    ["notarize", "A.app", "--keychain-profile", "p", "--zip=yes"],
    "'--zip' does not take an argument",
  ],
  [["notarize", "A.app", "--keychain-profile", "p", "--sign", "x"], "'--sign'"],
  [["notarize", "A.app", "--apple-id", "jane@example.com"], "'--apple-id'"],
])("%j is refused by name", (argv, message) => {
  expect(() => parseCommand(argv)).toThrow(UsageError);
  expect(() => parseCommand(argv)).toThrow(message);
});

test("the usage lists every command", () => {
  for (const command of [
    "dev",
    "build",
    "keygen",
    "publish",
    "package",
    "native init",
    "notarize",
  ])
    expect(HELP).toMatch(new RegExp(`^  ${command} `, "m"));
});

const atPath = { type: "path", directory: "../tansy" } as const;

test.each([
  [["native", "--help"], { type: "help", text: NATIVE_HELP }],
  [["native", "init", "--help"], { type: "help", text: NATIVE_HELP }],
  [
    ["native", "init", "--tansy-path", "../tansy"],
    { type: "native_init", flags: { tansy: atPath } },
  ],
  [
    ["native", "init", "--crate", "rust/runner", "--tansy-path=../tansy"],
    { type: "native_init", flags: { crate: "rust/runner", tansy: atPath } },
  ],
  [
    [
      "native",
      "init",
      "--tansy-git",
      "https://example.com/tansy.git",
      "--tansy-rev",
      "6a0d4fbe",
    ],
    {
      type: "native_init",
      flags: {
        tansy: {
          type: "git",
          url: "https://example.com/tansy.git",
          rev: "6a0d4fbe",
        },
      },
    },
  ],
])("%j parses", (argv, expected) => {
  expect(parseCommand(argv)).toEqual(expected);
});

test.each([
  [["native"], "name what tansy native is to do: init"],
  [
    ["native", "make"],
    "unknown command native make; tansy native has init only",
  ],
  [["native", "init", "x", "--tansy-path", "t"], "unexpected argument x"],
  [
    ["native", "init"],
    "--tansy-path <dir> or --tansy-git <url> with --tansy-rev <rev> is required: where the crate gets Tansy's crates",
  ],
  [
    ["native", "init", "--crate", "n"],
    "--tansy-path <dir> or --tansy-git <url> with --tansy-rev <rev> is required",
  ],
  [
    ["native", "init", "--tansy-path", "t", "--tansy-git", "u"],
    "--tansy-path and --tansy-git are both given; pass one: where the crate gets Tansy's crates",
  ],
  [
    [
      "native",
      "init",
      "--tansy-path",
      "t",
      "--tansy-git",
      "u",
      "--tansy-rev",
      "r",
    ],
    "--tansy-path and --tansy-git are both given",
  ],
  [
    ["native", "init", "--tansy-path", "t", "--tansy-rev", "r"],
    "--tansy-rev goes with --tansy-git, not with --tansy-path",
  ],
  [
    ["native", "init", "--tansy-git", "u"],
    "--tansy-git needs --tansy-rev <rev>: the commit to build with",
  ],
  [
    ["native", "init", "--tansy-rev", "r"],
    "--tansy-rev needs --tansy-git <url>",
  ],
  [["native", "init", "--tansy-path", ""], "--tansy-path must not be empty"],
  [
    ["native", "init", "--tansy-git", "", "--tansy-rev", "r"],
    "--tansy-git must not be empty",
  ],
  [
    ["native", "init", "--tansy-git", "u", "--tansy-rev", ""],
    "--tansy-rev must not be empty",
  ],
  [
    ["native", "init", "--crate", "", "--tansy-path", "t"],
    "--crate must not be empty",
  ],
  [
    ["native", "init", "--tansy-path", "a", "--tansy-path", "b"],
    "--tansy-path is given twice",
  ],
  [["native", "init", "--runner", "r"], "'--runner'"],
])("%j is refused by name", (argv, message) => {
  expect(() => parseCommand(argv)).toThrow(UsageError);
  expect(() => parseCommand(argv)).toThrow(message);
});

test("native's help names every flag that parses", () => {
  for (const flag of ["crate", "tansy-path", "tansy-git", "tansy-rev"])
    expect(NATIVE_HELP).toContain(`--${flag} <`);
});

test("package's help names every flag that parses", () => {
  for (const [flag, value] of [
    ["out", "d"],
    ["runner", "r"],
    ["build", "1"],
    ["embed", "e"],
    ["sign", "s"],
  ] as const) {
    expect(PACKAGE_HELP).toContain(`--${flag} <`);
    expect(parseCommand(["package", `--${flag}`, value])).toEqual({
      type: "package",
      flags: { [flag]: value },
    });
  }
});

test("package's help names --zip, which takes no value", () => {
  expect(PACKAGE_HELP).toMatch(/^ {2}--zip {2}/m);
  expect(parseCommand(["package", "--zip"])).toEqual({
    type: "package",
    flags: { zip: true },
  });
});

test("notarize's help names --keychain-profile and --zip, which parse", () => {
  expect(NOTARIZE_HELP).toMatch(/^ {2}--keychain-profile <profile>$/m);
  expect(NOTARIZE_HELP).toMatch(/^ {2}--zip {2}/m);
  expect(
    parseCommand(["notarize", "A.app", "--keychain-profile", "p", "--zip"]),
  ).toEqual({
    type: "notarize",
    flags: { app: "A.app", profile: "p", zip: true },
  });
});

test("the help names every flag that parses", () => {
  for (const flag of [
    "title",
    "width",
    "height",
    "min-width",
    "min-height",
    "titlebar",
    "runner",
  ]) {
    expect(DEV_HELP).toContain(`--${flag} <`);
    expect(parseCommand(["dev", `--${flag}`, "1"])).toEqual({
      type: "dev",
      flags: { [flag]: "1" },
    });
  }
});
