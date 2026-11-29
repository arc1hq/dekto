import { expect, test } from "vitest";
import {
  BUILD_HELP,
  DEV_HELP,
  HELP,
  KEYGEN_HELP,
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
])("%j is refused by name", (argv, message) => {
  expect(() => parseCommand(argv)).toThrow(UsageError);
  expect(() => parseCommand(argv)).toThrow(message);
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
