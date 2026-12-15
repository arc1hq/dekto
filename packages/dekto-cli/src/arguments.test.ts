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
  // codesign's name for ad hoc, which overrides "dekto".signing.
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
  [
    ["dev", "--no-fast-refresh", "main.tsx"],
    { type: "dev", flags: { entry: "main.tsx", "no-fast-refresh": true } },
  ],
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
  [
    ["dev", "--no-fast-refresh=yes"],
    "'--no-fast-refresh' does not take an argument",
  ],
  [["dev", "--fast-refresh"], "'--fast-refresh'"],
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
    "native types",
    "notarize",
  ])
    expect(HELP).toMatch(new RegExp(`^  ${command} `, "m"));
});

const atPath = { type: "path", directory: "../dekto" } as const;

test.each([
  [["native", "--help"], { type: "help", text: NATIVE_HELP }],
  [["native", "init", "--help"], { type: "help", text: NATIVE_HELP }],
  [["native", "types", "--help"], { type: "help", text: NATIVE_HELP }],
  [["native", "types"], { type: "native_types", flags: {} }],
  [
    ["native", "types", "--check", "--runner", "./r"],
    { type: "native_types", flags: { check: true, runner: "./r" } },
  ],
  [
    ["native", "init", "--dekto-path", "../dekto"],
    { type: "native_init", flags: { dekto: atPath } },
  ],
  [
    ["native", "init", "--crate", "rust/runner", "--dekto-path=../dekto"],
    { type: "native_init", flags: { crate: "rust/runner", dekto: atPath } },
  ],
  [
    [
      "native",
      "init",
      "--dekto-git",
      "https://example.com/dekto.git",
      "--dekto-rev",
      "6a0d4fbe",
    ],
    {
      type: "native_init",
      flags: {
        dekto: {
          type: "git",
          url: "https://example.com/dekto.git",
          rev: "6a0d4fbe",
        },
      },
    },
  ],
])("%j parses", (argv, expected) => {
  expect(parseCommand(argv)).toEqual(expected);
});

test.each([
  [["native"], "name what dekto native is to do: init or types"],
  [
    ["native", "make"],
    "unknown command native make; dekto native has init and types",
  ],
  [["native", "types", "x"], "unexpected argument x"],
  [
    ["native", "types", "--crate", "n"],
    "--crate is not an option of dekto native types",
  ],
  [
    ["native", "types", "--dekto-path", "t"],
    "--dekto-path is not an option of dekto native types",
  ],
  [
    ["native", "init", "--dekto-path", "t", "--check"],
    "--check is not an option of dekto native init",
  ],
  [["native", "types", "--runner", ""], "--runner must not be empty"],
  [["native", "types", "--check", "--check"], "--check is given twice"],
  [["native", "types", "--check=yes"], "'--check'"],
  [["native", "init", "x", "--dekto-path", "t"], "unexpected argument x"],
  [
    ["native", "init"],
    "--dekto-path <dir> or --dekto-git <url> with --dekto-rev <rev> is required: where the crate gets Dekto's crates",
  ],
  [
    ["native", "init", "--crate", "n"],
    "--dekto-path <dir> or --dekto-git <url> with --dekto-rev <rev> is required",
  ],
  [
    ["native", "init", "--dekto-path", "t", "--dekto-git", "u"],
    "--dekto-path and --dekto-git are both given; pass one: where the crate gets Dekto's crates",
  ],
  [
    [
      "native",
      "init",
      "--dekto-path",
      "t",
      "--dekto-git",
      "u",
      "--dekto-rev",
      "r",
    ],
    "--dekto-path and --dekto-git are both given",
  ],
  [
    ["native", "init", "--dekto-path", "t", "--dekto-rev", "r"],
    "--dekto-rev goes with --dekto-git, not with --dekto-path",
  ],
  [
    ["native", "init", "--dekto-git", "u"],
    "--dekto-git needs --dekto-rev <rev>: the commit to build with",
  ],
  [
    ["native", "init", "--dekto-rev", "r"],
    "--dekto-rev needs --dekto-git <url>",
  ],
  [["native", "init", "--dekto-path", ""], "--dekto-path must not be empty"],
  [
    ["native", "init", "--dekto-git", "", "--dekto-rev", "r"],
    "--dekto-git must not be empty",
  ],
  [
    ["native", "init", "--dekto-git", "u", "--dekto-rev", ""],
    "--dekto-rev must not be empty",
  ],
  [
    ["native", "init", "--crate", "", "--dekto-path", "t"],
    "--crate must not be empty",
  ],
  [
    ["native", "init", "--dekto-path", "a", "--dekto-path", "b"],
    "--dekto-path is given twice",
  ],
  [
    ["native", "init", "--dekto-path", "t", "--runner", "r"],
    "--runner is not an option of dekto native init",
  ],
])("%j is refused by name", (argv, message) => {
  expect(() => parseCommand(argv)).toThrow(UsageError);
  expect(() => parseCommand(argv)).toThrow(message);
});

test("native's help names every flag that parses", () => {
  for (const flag of [
    "crate",
    "dekto-path",
    "dekto-git",
    "dekto-rev",
    "runner",
  ])
    expect(NATIVE_HELP).toContain(`--${flag} <`);
  expect(NATIVE_HELP).toMatch(/^ {2}--check {2}/m);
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
