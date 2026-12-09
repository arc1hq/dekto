import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { DEV_HELP } from "./arguments.js";
import { parseConfig, TITLEBAR_HEIGHT } from "./config.js";
import { formatCommand, LINE_PROTOCOL, parseRunnerLine } from "./lines.js";
import { SCREEN_LIMITS } from "./screen-data.js";

// docs/dev.md is the one copy of the line protocol's contract and of the limits; what it says
// in tables is compared with the code here.

/** Reads a file by its path in the repository. */
const read = (path: string) =>
  readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");

const doc = read("docs/dev.md");

/** The cells of the table rows below a heading. */
function rowsUnder(heading: string): string[][] {
  const start = doc.indexOf(`\n## ${heading}\n`);
  if (start === -1) throw new Error(`docs/dev.md has no heading ${heading}`);
  const end = doc.indexOf("\n## ", start + 1);
  return doc
    .slice(start, end === -1 ? undefined : end)
    .split("\n")
    .filter((line) => line.startsWith("| ") && !line.startsWith("| --"))
    .map((line) =>
      line
        .slice(1, -1)
        .split("|")
        .map((cell) => cell.trim()),
    );
}

const codeIn = (text = "") =>
  [...text.matchAll(/`([^`]+)`/g)].map(([, code]) => code ?? "");

const RUNNER = "crates/dekto-runner/src";
const CLI = "packages/dekto-cli/src";

/** The number that the one place in a file holds, which may be a product of literals. */
function numberAt(path: string, pattern: RegExp): number {
  const places = [...read(path).matchAll(new RegExp(pattern, "g"))];
  const [, expression = ""] = places[0] ?? [];
  if (places.length !== 1 || !/^[\d_]+(?: \* [\d_]+)*$/.test(expression))
    throw new Error(`${path} holds ${pattern} ${places.length} times`);
  return expression
    .split(" * ")
    .reduce((product, part) => product * Number(part.replaceAll("_", "")), 1);
}

/** A row of the table, with the number in the code. */
const limit = (path: string, name: string, pattern: RegExp) =>
  [`${name} in ${path}`, numberAt(path, pattern)] as const;

/** A constant of the runner. */
const constant = (file: string, name: string) =>
  limit(
    `${RUNNER}/${file}`,
    name,
    new RegExp(`const ${name}: \\w+ = ([^;]+);`),
  );

/** A constant that is a number of seconds. */
const seconds = (path: string, name: string) =>
  limit(
    path,
    name,
    new RegExp(`const ${name}: Duration = Duration::from_secs\\(([^)]+)\\);`),
  );

const LIMITS = [
  limit(
    `${CLI}/dev.ts`,
    "GRACE_MILLISECONDS",
    /const GRACE_MILLISECONDS = ([^;]+);/,
  ),
  seconds("crates/dekto-gpui/src/session.rs", "HOLD"),
  constant("lib.rs", "MAX_BUNDLE_BYTES"),
  limit(
    "crates/dekto-js/src/lib.rs",
    "Limits::development",
    /pub fn development\(\) -> Self \{\s+Self \{\s+memory_bytes: ([^,]+),/,
  ),
  constant("dev/input.rs", "MAX_LINE_BYTES"),
  constant("dev/message.rs", "MAX_TEXT_BYTES"),
  constant("dev/report.rs", "KEPT_EXCEPTIONS"),
  constant("dev/output.rs", "MAX_OFFERED_LINES"),
  constant("dev/output.rs", "MAX_OFFERED_BYTES"),
  constant("dev/output.rs", "MAX_BACKLOG_BYTES"),
  seconds(`${RUNNER}/dev/output.rs`, "PATIENCE"),
  ...Object.entries(SCREEN_LIMITS).map(
    ([name, value]) =>
      [`SCREEN_LIMITS.${name} in ${CLI}/screen-data.ts`, value] as const,
  ),
];

test("the limits are the code's", () => {
  const stated = rowsUnder("Limits")
    .slice(1)
    .map(([, value, where]) => {
      const [name, path] = codeIn(where);
      const number = /^[\d,]+/.exec(value ?? "")?.[0] ?? "";
      return [`${name} in ${path}`, Number(number.replaceAll(",", ""))];
    });
  expect(stated).toEqual(LIMITS);
});

test("a byte count and the size beside it agree", () => {
  const sizes = [...doc.matchAll(/([\d,]+) bytes \((\d+) MiB\)/g)];
  expect(sizes.length).toBeGreaterThan(0);
  for (const [text, bytes = "", size] of sizes)
    expect([text, Number(bytes.replaceAll(",", ""))]).toEqual([
      text,
      Number(size) * 1024 * 1024,
    ]);
});

/** A value of each member, as the runner might send it. */
const MEMBERS: Readonly<Record<string, unknown>> = {
  session: 1,
  bundle: "/app/app.1.js",
  assets: "/app/assets",
  message: "no",
  stack: "",
  rejection: false,
  level: "log",
  text: "hi",
  reason: "engine",
  detail: "gone",
  line_protocol: 1,
  runner: "0.0.0",
  protocol: 1,
  host_interface: 1,
  // Not empty: a runner that states no modules has none, as `{}` says.
  modules: { greeting: 1 },
  code: 0,
};

const line = (type: string, members: readonly string[]) =>
  JSON.stringify({
    type,
    ...Object.fromEntries(members.map((name) => [name, MEMBERS[name]])),
  });

const protocolRows = rowsUnder(`Line protocol ${LINE_PROTOCOL}`).map(
  ([type, members]) => ({
    type: codeIn(type)[0] ?? "",
    members: codeIn(members),
  }),
);
const heading = protocolRows.findLastIndex(({ type }) => type === "");
const toRunner = protocolRows.slice(1, heading);
const toCommand = protocolRows.slice(heading + 1);

test("the lines to the runner are what the CLI writes", () => {
  expect(toRunner.map(({ type }) => type)).toEqual(["load", "quit"]);
  const [load, quit] = toRunner;
  const command = {
    type: "load",
    session: 1,
    bundle: "/app/app.1.js",
  } as const;
  expect(formatCommand({ ...command, assets: "/app/assets" })).toBe(
    `${line("load", load?.members ?? [])}\n`,
  );
  expect(formatCommand({ type: "quit" })).toBe(
    `${line("quit", quit?.members ?? [])}\n`,
  );
});

test("the lines to the command are the ones it reads, with the members it needs", () => {
  expect(toCommand.map(({ type }) => type)).toEqual([
    "hello",
    "window",
    "started",
    "loaded",
    "applied",
    "load_failed",
    "console",
    "exception",
    "stopped",
    "diagnostic",
    "bye",
  ]);
  for (const { type, members } of toCommand) {
    const whole = parseRunnerLine(line(type, members));
    expect([type, whole?.type]).toEqual([type, type]);
    for (const name of members) {
      // The CLI does not look at the code; the process's own says as much.
      if (type === "bye") continue;
      const others = members.filter((member) => member !== name);
      expect([type, name, parseRunnerLine(line(type, others))]).not.toEqual([
        type,
        name,
        whole,
      ]);
    }
  }
});

test("the levels and the reasons are the ones the CLI knows", () => {
  const statedBy = (type: string) =>
    doc.split("\n").find((text) => text.startsWith(`| \`${type}\``));
  const values = (type: string, member: string) => {
    const [, list = ""] = statedBy(type)?.split(`\`${member}\` is `) ?? [];
    return codeIn(list);
  };
  const levels = values("console", "level");
  const reasons = values("stopped", "reason");
  expect(levels).toEqual(["log", "info", "warn", "error", "debug"]);
  expect(reasons).toEqual([
    "decode",
    "version",
    "apply",
    "engine",
    "out_of_memory",
  ]);
  for (const level of levels)
    expect(
      parseRunnerLine(
        JSON.stringify({ type: "console", session: 1, level, text: "" }),
      ),
    ).not.toBeNull();
  for (const reason of reasons)
    expect(
      parseRunnerLine(
        JSON.stringify({ type: "stopped", session: 1, reason, detail: "" }),
      ),
    ).not.toBeNull();
});

test("the options and the configuration are the CLI's", () => {
  const options = rowsUnder("Run it")
    .slice(1)
    .flatMap(([name]) => codeIn(name));
  expect(options).toEqual(
    [...DEV_HELP.matchAll(/^ {2}(--\S+(?: <\w+>)?)/gm)].map(
      ([, option]) => option,
    ),
  );
  const keys = rowsUnder("Configuration")
    .slice(1)
    .flatMap(([name]) => codeIn(name));
  const example = {
    app: "com.example.app",
    entry: "a.tsx",
    name: "App",
    icon: "icon.png",
    title: "",
    width: 1,
    height: 1,
    minWidth: 1,
    minHeight: 1,
    titlebar: "standard",
    updates: { key: "DXVQdU4IAKXSN+71gmA1dmubPloVhoqUCrKJlYeI47A=" },
    signing: { identity: "Developer ID Application: Jane Doe (ABCDE12345)" },
    native: {
      crate: "native",
      modules: { files: 1 },
      types: "src/native.d.ts",
    },
  };
  expect([...keys].sort()).toEqual(Object.keys(example).sort());
  const { app, native, ...rest } = example;
  // The key is `app`; in the code it is the app id, beside the app's directory.
  expect(parseConfig(example)).toEqual({
    ...rest,
    appId: app,
    native: {
      crate: native.crate,
      modules: new Map([["files", 1]]),
      types: native.types,
    },
  });
  expect(doc).toContain(
    `from ${TITLEBAR_HEIGHT.min} to ${TITLEBAR_HEIGHT.max} points`,
  );
});
