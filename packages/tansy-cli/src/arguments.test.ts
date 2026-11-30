import { expect, test } from "vitest";
import {
  BUILD_HELP,
  DEV_HELP,
  HELP,
  KEYGEN_HELP,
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
  [["package", "--sign", "Developer ID"], "'--sign'"],
  [["package", "--zip"], "'--zip'"],
  [["package", "--embed", ""], "--embed must not be empty"],
  [["package", "--embed"], "--embed"],
  [["package", "--embed", "a", "--embed", "b"], "--embed is given twice"],
  [["package", "--title", "Notes"], "'--title'"],
  [["package", "--out", "a", "--out", "b"], "--out is given twice"],
])("%j is refused by name", (argv, message) => {
  expect(() => parseCommand(argv)).toThrow(UsageError);
  expect(() => parseCommand(argv)).toThrow(message);
});

test("the usage lists every command", () => {
  for (const command of ["dev", "build", "keygen", "publish", "package"])
    expect(HELP).toMatch(new RegExp(`^  ${command} `, "m"));
});

test("package's help names every flag that parses", () => {
  for (const [flag, value] of [
    ["out", "d"],
    ["runner", "r"],
    ["build", "1"],
  ] as const) {
    expect(PACKAGE_HELP).toContain(`--${flag} <`);
    expect(parseCommand(["package", `--${flag}`, value])).toEqual({
      type: "package",
      flags: { [flag]: value },
    });
  }
});

test("the help names every flag that parses", () => {
  for (const flag of ["title", "width", "height", "titlebar", "runner"]) {
    expect(DEV_HELP).toContain(`--${flag} <`);
    expect(parseCommand(["dev", `--${flag}`, "1"])).toEqual({
      type: "dev",
      flags: { [flag]: "1" },
    });
  }
});
