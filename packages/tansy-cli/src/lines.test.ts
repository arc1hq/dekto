import { describe, expect, test } from "vitest";
import { formatCommand, LineSplitter, parseRunnerLine } from "./lines.js";

describe("parseRunnerLine", () => {
  test.each([
    [
      '{"type":"hello","line_protocol":1,"runner":"0.0.0","protocol":53,"host_interface":3}',
      {
        type: "hello",
        lineProtocol: 1,
        versions: { runner: "0.0.0", protocol: 53, hostInterface: 3 },
        modules: new Map(),
      },
    ],
    [
      '{"type":"hello","line_protocol":1,"runner":"0.0.0","protocol":53,"host_interface":5,"modules":{"greeting":2,"files":0}}',
      {
        type: "hello",
        lineProtocol: 1,
        versions: { runner: "0.0.0", protocol: 53, hostInterface: 5 },
        modules: new Map([
          ["greeting", 2],
          ["files", 0],
        ]),
      },
    ],
    [
      '{"type":"hello","line_protocol":1,"modules":{"a-b":1}}',
      { type: "hello", lineProtocol: 1, versions: null, modules: null },
    ],
    [
      '{"type":"hello","line_protocol":1,"modules":[]}',
      { type: "hello", lineProtocol: 1, versions: null, modules: null },
    ],
    ['{"type":"window"}', { type: "window" }],
    ['{"type":"started","session":1}', { type: "started", session: 1 }],
    ['{"type":"loaded","session":1}', { type: "loaded", session: 1 }],
    ['{"type":"applied","session":1}', { type: "applied", session: 1 }],
    [
      '{"type":"load_failed","session":2,"message":"m"}',
      { type: "load_failed", session: 2, message: "m", truncated: false },
    ],
    [
      '{"type":"console","session":1,"level":"debug","text":"t","truncated":true}',
      {
        type: "console",
        session: 1,
        level: "debug",
        text: "t",
        truncated: true,
      },
    ],
    [
      '{"type":"exception","session":1,"message":"m","stack":"s","rejection":true}',
      {
        type: "exception",
        session: 1,
        message: "m",
        stack: "s",
        rejection: true,
        truncated: false,
      },
    ],
    [
      '{"type":"stopped","session":1,"reason":"apply","detail":"d"}',
      {
        type: "stopped",
        session: 1,
        reason: "apply",
        detail: "d",
        truncated: false,
      },
    ],
    [
      '{"type":"diagnostic","text":"t"}',
      { type: "diagnostic", text: "t", truncated: false },
    ],
    ['{"type":"bye","code":0}', { type: "bye" }],
    [
      '{"type":"started","session":7,"unknown":{"member":[1]}}',
      { type: "started", session: 7 },
    ],
  ])("reads %s", (line, expected) => {
    expect(parseRunnerLine(line)).toEqual(expected);
  });

  test.each([
    "{}",
    '{"runner":"0.0.0","protocol":53}',
    '{"runner":"0.0.0","host_interface":3}',
    '{"protocol":53,"host_interface":3}',
    '{"runner":"0.0.0","protocol":"53","host_interface":3}',
    '{"runner":"0.0.0","protocol":53,"host_interface":3.5}',
    '{"runner":0,"protocol":53,"host_interface":3}',
  ])(
    "a hello without all versions still names its line protocol: %s",
    (versions) => {
      const members = JSON.parse(versions);
      const line = { type: "hello", line_protocol: 2, ...members };
      expect(parseRunnerLine(JSON.stringify(line))).toEqual({
        type: "hello",
        lineProtocol: 2,
        versions: null,
        modules: new Map(),
      });
    },
  );

  test.each([
    "",
    "text",
    "{",
    "null",
    "7",
    '"window"',
    "[]",
    "{}",
    '{"type":7}',
    '{"type":"toString"}',
    '{"type":"hello"}',
    '{"type":"hello","line_protocol":"1"}',
    '{"type":"started"}',
    '{"type":"started","session":0}',
    '{"type":"started","session":1.5}',
    '{"type":"started","session":"1"}',
    '{"type":"load_failed","session":1}',
    '{"type":"console","session":1,"level":"loud","text":"t"}',
    '{"type":"console","session":1,"level":"log"}',
    '{"type":"console","level":"log","text":"t"}',
    '{"type":"exception","session":1,"message":"m","stack":"s"}',
    '{"type":"exception","session":1,"message":"m","stack":null,"rejection":true}',
    '{"type":"stopped","session":1,"reason":"tired","detail":"d"}',
    '{"type":"stopped","session":1,"reason":"apply"}',
    '{"type":"diagnostic"}',
  ])("does not know %s", (line) => {
    expect(parseRunnerLine(line)).toBeNull();
  });
});

test("a command is one line, whatever its strings hold", () => {
  const command = {
    type: "load",
    session: 3,
    bundle: "/a b/\n é.js",
  } as const;
  const text = formatCommand(command);
  expect(text.indexOf("\n")).toBe(text.length - 1);
  expect(JSON.parse(text)).toEqual(command);
});

describe("LineSplitter", () => {
  const split = (text: string, size: number): string[] => {
    const splitter = new LineSplitter();
    const bytes = Buffer.from(text);
    const lines: string[] = [];
    for (let start = 0; start < bytes.length; start += size)
      lines.push(...splitter.push(bytes.subarray(start, start + size)));
    return [...lines, ...splitter.end()];
  };

  test.each([1, 2, 3, 5, 1000])(
    "splits at line feeds only, in chunks of %i bytes",
    (size) => {
      expect(split("a b c\rd\r\n\n\u{1f33c} é\nlast", size)).toEqual([
        "a b c\rd\r",
        "",
        "\u{1f33c} é",
        "last",
      ]);
    },
  );

  test("a terminated last line is not followed by an empty one", () => {
    expect(split("one\ntwo\n", 4)).toEqual(["one", "two"]);
    expect(split("", 4)).toEqual([]);
  });
});
