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
        takesRefreshes: false,
        takesNotices: false,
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
        takesRefreshes: false,
        takesNotices: false,
      },
    ],
    [
      '{"type":"hello","line_protocol":1,"runner":"0.0.0","protocol":53,"host_interface":3,"modules":{},"refresh":1,"notice":1}',
      {
        type: "hello",
        lineProtocol: 1,
        versions: { runner: "0.0.0", protocol: 53, hostInterface: 3 },
        modules: new Map(),
        takesRefreshes: true,
        takesNotices: true,
      },
    ],
    [
      '{"type":"hello","line_protocol":1,"modules":{"a-b":1}}',
      {
        type: "hello",
        lineProtocol: 1,
        versions: null,
        modules: null,
        takesRefreshes: false,
        takesNotices: false,
      },
    ],
    [
      '{"type":"hello","line_protocol":1,"modules":[]}',
      {
        type: "hello",
        lineProtocol: 1,
        versions: null,
        modules: null,
        takesRefreshes: false,
        takesNotices: false,
      },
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
      '{"type":"refreshed","session":1,"refresh":7,"result":"{\\"refreshed\\":[\\"a.tsx\\"]}"}',
      {
        type: "refreshed",
        session: 1,
        refresh: 7,
        result: '{"refreshed":["a.tsx"]}',
      },
    ],
    [
      '{"type":"refreshed","session":1,"refresh":7}',
      { type: "refreshed", session: 1, refresh: 7, result: null },
    ],
    [
      '{"type":"refreshed","session":1,"refresh":7,"result":""}',
      { type: "refreshed", session: 1, refresh: 7, result: "" },
    ],
    [
      '{"type":"refresh_failed","session":1,"refresh":7,"reason":"not_running","message":"m"}',
      {
        type: "refresh_failed",
        session: 1,
        refresh: 7,
        reason: "not_running",
        message: "m",
        truncated: false,
      },
    ],
    [
      '{"type":"refresh_failed","session":1,"refresh":7,"reason":"unreadable","message":"m","truncated":true}',
      {
        type: "refresh_failed",
        session: 1,
        refresh: 7,
        reason: "unreadable",
        message: "m",
        truncated: true,
      },
    ],
    [
      '{"type":"diagnostic","text":"t"}',
      { type: "diagnostic", text: "t", truncated: false },
    ],
    ['{"type":"reload"}', { type: "reload" }],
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
        takesRefreshes: false,
        takesNotices: false,
      });
    },
  );

  // Another number would be other refresh lines than this CLI writes.
  test.each(["0", "2", "true", '"1"', "null"])(
    "a hello whose refresh is %s takes no refreshes",
    (refresh) => {
      expect(
        parseRunnerLine(
          `{"type":"hello","line_protocol":1,"refresh":${refresh}}`,
        ),
      ).toMatchObject({ type: "hello", takesRefreshes: false });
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
    '{"type":"refreshed","session":1}',
    '{"type":"refreshed","refresh":1}',
    '{"type":"refreshed","session":1,"refresh":0}',
    '{"type":"refreshed","session":1,"refresh":9007199254740992}',
    '{"type":"refreshed","session":1,"refresh":1,"result":{}}',
    '{"type":"refreshed","session":1,"refresh":1,"result":null}',
    '{"type":"refresh_failed","session":1,"refresh":1,"reason":"failed"}',
    '{"type":"refresh_failed","session":1,"refresh":1,"message":"m"}',
    '{"type":"refresh_failed","session":1,"refresh":1,"reason":"tired","message":"m"}',
    '{"type":"refresh_failed","session":1,"reason":"failed","message":"m"}',
    '{"type":"refresh_failed","refresh":1,"reason":"failed","message":"m"}',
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

test("a refresh names its script after its numbers", () => {
  expect(
    formatCommand({
      type: "refresh",
      session: 3,
      refresh: 9,
      bundle: "/app/refresh.9.js",
    }),
  ).toBe(
    '{"type":"refresh","session":3,"refresh":9,"bundle":"/app/refresh.9.js"}\n',
  );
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

  test("the longest result of a refresh is one line, however much escaping adds", () => {
    // MAX_REFRESH_RESULT_BYTES of a character that JSON writes as six.
    const result = "\0".repeat(65_536);
    const line = JSON.stringify({
      type: "refreshed",
      session: 1,
      refresh: 1,
      result,
    });
    expect(line.length).toBeGreaterThan(6 * result.length);
    expect(split(`${line}\n`, 65_536).map(parseRunnerLine)).toEqual([
      { type: "refreshed", session: 1, refresh: 1, result },
    ]);
  });

  test("a terminated last line is not followed by an empty one", () => {
    expect(split("one\ntwo\n", 4)).toEqual(["one", "two"]);
    expect(split("", 4)).toEqual([]);
  });
});
