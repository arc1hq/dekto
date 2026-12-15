import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, test } from "vitest";
import { APP_ID_RULE } from "./app-id.js";
import type { DevFlags } from "./arguments.js";
import {
  type AppConfig,
  ConfigError,
  DEFAULT_MODULE_TYPES,
  DEFAULT_WINDOW_WIDTH,
  findApp,
  MODULE_TYPES_RULE,
  parseConfig,
  readConfig,
  resolveSettings,
  runnerArguments,
  TITLEBAR_HEIGHT,
} from "./config.js";
import { ICON_RULE } from "./icon.js";
import { APP_NAME_RULE } from "./macos-bundle.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { UPDATE_KEY_RULE, UPDATE_SOURCE_RULE } from "./update-settings.js";

const APP = resolve("/app");

/** The test-only update key, as dekto keygen prints it. */
const KEY = readFileSync(
  new URL("../../../fixtures/updates/test-key.pub", import.meta.url),
  "utf8",
);

const settings = (config: AppConfig, flags: DevFlags) =>
  resolveSettings(APP, join(APP, "below"), config, flags);

describe("parseConfig", () => {
  test("accepts every key, and an absent object as an empty one", () => {
    const config = {
      entry: "src/main.tsx",
      name: "Notes",
      icon: "assets/App Icon.png",
      title: "",
      width: 640,
      height: 480.5,
      minWidth: 300,
      minHeight: 240.5,
      titlebar: "transparent:40.5",
      menuBarApp: true,
      fastRefresh: false,
    };
    expect(parseConfig(config)).toEqual(config);
    expect(parseConfig({ app: "com.example.notes" })).toEqual({
      appId: "com.example.notes",
    });
    expect(parseConfig(undefined)).toEqual({});
    for (const titlebar of [
      "standard",
      "transparent",
      "transparent:28",
      "transparent:96",
    ])
      expect(parseConfig({ titlebar })).toEqual({ titlebar });
  });

  test.each([null, [], "dev", 7])("%j is not an object", (value) => {
    expect(() => parseConfig(value)).toThrow(
      new ConfigError('package.json "dekto" must be an object'),
    );
  });

  const points = "must be a finite positive number of points";
  const appId = `must be ${APP_ID_RULE}`;
  const text = "must be a string without NUL characters";
  const titlebar =
    "must be standard, transparent or transparent:<points> (28 to 96)";
  test.each([
    [
      "widht",
      640,
      "is not a known key (app, entry, name, icon, updates, signing, native, title, width, height, minWidth, minHeight, titlebar, menuBarApp, fastRefresh)",
    ],
    [
      "__proto__",
      {},
      "is not a known key (app, entry, name, icon, updates, signing, native, title, width, height, minWidth, minHeight, titlebar, menuBarApp, fastRefresh)",
    ],
    ["app", 7, appId],
    ["app", "", appId],
    ["app", "notes", appId],
    ["app", "com.Example.notes", appId],
    ["entry", 7, text],
    ["entry", "", "must not be empty"],
    ["name", 7, `must be a string: ${APP_NAME_RULE}`],
    ["name", "", `is empty; it must be ${APP_NAME_RULE}`],
    ["name", "a/b", `holds "/" or ":"; it must be ${APP_NAME_RULE}`],
    ["icon", 7, `must be ${ICON_RULE}`],
    ["icon", "", `must be ${ICON_RULE}`],
    ["icon", "icon.jpg", `must be ${ICON_RULE}`],
    ["icon", "icon.png/", `must be ${ICON_RULE}`],
    ["icon", "/Users/me/icon.png", `must be ${ICON_RULE}`],
    ["icon", "a\0.png", `must be ${ICON_RULE}`],
    ["title", null, text],
    ["title", "a\0b", text],
    ["width", "640", points],
    ["width", 0, points],
    ["width", -1, points],
    ["width", 1e39, points],
    ["height", 1e-60, points],
    ["minWidth", "300", points],
    ["minWidth", 0, points],
    ["minHeight", -1, points],
    ["minHeight", Number.NaN, points],
    ["height", true, points],
    ["titlebar", 40, text],
    ["titlebar", "hidden", titlebar],
    ["titlebar", "standard:40", titlebar],
    ["titlebar", "transparent:", titlebar],
    ["titlebar", "transparent:27.9", titlebar],
    ["titlebar", "transparent:96.1", titlebar],
    ["titlebar", "transparent:NaN", titlebar],
    ["titlebar", "transparent:40 ", titlebar],
    ["menuBarApp", "true", "must be true or false"],
    ["menuBarApp", 1, "must be true or false"],
    ["menuBarApp", null, "must be true or false"],
    ["fastRefresh", "false", "must be true or false"],
    ["fastRefresh", 0, "must be true or false"],
    ["fastRefresh", null, "must be true or false"],
  ])("%s %j is refused by name", (key, value, message) => {
    const parsed: unknown = JSON.parse(
      `{${JSON.stringify(key)}:${JSON.stringify(value)}}`,
    );
    expect(() => parseConfig(parsed)).toThrow(
      new ConfigError(`package.json "dekto".${key} ${message}`),
    );
  });

  test("an icon of either kind, in any case, is accepted, and the runner is not told of it", () => {
    for (const icon of ["icon.png", "icon.ICNS", "../shared/icon.icns"])
      expect(parseConfig({ icon })).toEqual({ icon });
    const config = parseConfig({ title: "Notes", icon: "icon.png" });
    const withIcon = settings(config, {});
    expect(withIcon.icon).toBe("icon.png");
    expect(runnerArguments(withIcon)).toEqual(
      runnerArguments(settings({ title: "Notes" }, {})),
    );
  });

  test("updates take the key dekto keygen prints and a source the runner takes, and the runner is not told of them", () => {
    for (const updates of [
      { key: KEY },
      { key: KEY, source: "/Volumes/Updates/notes" },
      { key: KEY, source: "https://updates.example.com/notes" },
      { key: KEY, source: "HTTPS://[::1]:8443/a%2Fb/~x" },
    ])
      expect(parseConfig({ updates })).toEqual({ updates });
    const config = parseConfig({ title: "Notes", updates: { key: KEY } });
    expect(runnerArguments(settings(config, {}))).toEqual(
      runnerArguments(settings({ title: "Notes" }, {})),
    );
  });

  test.each<[unknown, string]>([
    [
      null,
      `must be an object: { "key": <public key>, "source"?: <directory or URL> }`,
    ],
    [
      [KEY],
      `must be an object: { "key": <public key>, "source"?: <directory or URL> }`,
    ],
    [{}, `.key must be ${UPDATE_KEY_RULE}`],
    [{ key: KEY, store: "/tmp" }, ".store is not a known key (key, source)"],
    [{ key: 7 }, `.key must be ${UPDATE_KEY_RULE}`],
    [{ key: KEY.slice(0, -1) }, `.key must be ${UPDATE_KEY_RULE}`],
    [{ key: ` ${KEY}` }, `.key must be ${UPDATE_KEY_RULE}`],
    [{ key: `${KEY}\n` }, `.key must be ${UPDATE_KEY_RULE}`],
    // The base64url alphabet, and padding bits that are not zero: Node decodes both.
    [{ key: KEY.replace("+", "-") }, `.key must be ${UPDATE_KEY_RULE}`],
    [{ key: KEY.replace("A=", "B=") }, `.key must be ${UPDATE_KEY_RULE}`],
    [{ key: KEY, source: 7 }, `.source must be ${UPDATE_SOURCE_RULE}`],
    [
      { key: KEY, source: "" },
      `.source is empty; it must be ${UPDATE_SOURCE_RULE}`,
    ],
    [
      { key: KEY, source: "/a\0b" },
      `.source holds a NUL character; it must be ${UPDATE_SOURCE_RULE}`,
    ],
    [
      { key: KEY, source: "/Volumes/Notes\ud800" },
      `.source is not well-formed Unicode, so the runner cannot read it; it must be ${UPDATE_SOURCE_RULE}`,
    ],
    [
      { key: KEY, source: "updates" },
      `.source is a relative directory; a packaged app's working directory is wherever it was started from; it must be ${UPDATE_SOURCE_RULE}`,
    ],
    // As the runner reads it: not a URL, so a relative directory.
    [
      { key: KEY, source: "./https://x" },
      `.source is a relative directory; a packaged app's working directory is wherever it was started from; it must be ${UPDATE_SOURCE_RULE}`,
    ],
    [
      { key: KEY, source: "http://example.com" },
      `.source is a URL that is not https://; no other URL scheme is supported; it must be ${UPDATE_SOURCE_RULE}`,
    ],
    [
      { key: KEY, source: "file:///srv" },
      `.source is a URL that is not https://; no other URL scheme is supported; it must be ${UPDATE_SOURCE_RULE}`,
    ],
  ])("updates %j is refused by name", (updates, message) => {
    expect(() => parseConfig({ updates })).toThrow(
      new ConfigError(
        `package.json "dekto".updates${message.startsWith(".") ? "" : " "}${message}`,
      ),
    );
  });

  test("signing takes an identity's name or SHA-1, and the runner is not told of it", () => {
    for (const identity of [
      "Developer ID Application: Jane Doe (ABCDE12345)",
      "1A2B3C4D5E6F708192A3B4C5D6E7F8091A2B3C4D",
      "Jane",
    ])
      expect(parseConfig({ signing: { identity } })).toEqual({
        signing: { identity },
      });
    const config = parseConfig({ title: "Notes", signing: { identity: "x" } });
    expect(runnerArguments(settings(config, {}))).toEqual(
      runnerArguments(settings({ title: "Notes" }, {})),
    );
  });

  const signingShape = ` must be an object: { "identity": <a Developer ID Application identity's full name or SHA-1> }`;
  const identityRule =
    ".identity must be a non-empty string without NUL characters: a Developer ID Application identity's full name or SHA-1";
  test.each<[unknown, string]>([
    [null, signingShape],
    ["Developer ID Application: Jane Doe (ABCDE12345)", signingShape],
    [["Jane"], signingShape],
    [{}, signingShape],
    [
      { identity: "Jane", keychain: "login" },
      ".keychain is not a known key (identity)",
    ],
    [{ identity: "" }, identityRule],
    [{ identity: 7 }, identityRule],
    [{ identity: null }, identityRule],
    [{ identity: "Jane\0" }, identityRule],
    [
      { identity: "-" },
      '.identity is "-", which signs ad hoc, as an app without "dekto".signing is signed; leave "dekto".signing out',
    ],
  ])("signing %j is refused by name", (signing, message) => {
    expect(() => parseConfig({ signing })).toThrow(
      new ConfigError(`package.json "dekto".signing${message}`),
    );
  });

  // fixtures/updates/sources.json: each source with the runner's verdict on it, by the
  // LaunchError it refuses one with (crates/dekto-runner/src/packaged/source_tests.rs
  // holds the runner to it), so the CLI's copy of the rules cannot drift.
  const SOURCES: {
    readonly accepted: readonly string[];
    readonly refused: readonly { source: string; runner: string }[];
  } = JSON.parse(
    readFileSync(
      new URL("../../../fixtures/updates/sources.json", import.meta.url),
      "utf8",
    ),
  );

  /** The CLI's words for each of the runner's refusals. */
  const SOURCE_PROBLEMS: Readonly<Record<string, string>> = {
    EmptySource: "is empty",
    RelativeSource:
      "is a relative directory; a packaged app's working directory is wherever it was started from",
    SourceScheme:
      "is a URL that is not https://; no other URL scheme is supported",
    "SourceUrl(Userinfo)": "must not name a user",
    "SourceUrl(Query)": "must not have a query",
    "SourceUrl(Fragment)": "must not have a fragment",
    "SourceUrl(Host)": "must name a host",
    "SourceUrl(Port)": "must have a port from 1 to 65535",
    "SourceUrl(Path)": "has a path character that is not allowed",
  };

  test("the source fixture refuses a source for every reason the runner has", () => {
    expect(new Set(SOURCES.refused.map(({ runner }) => runner))).toEqual(
      new Set(Object.keys(SOURCE_PROBLEMS)),
    );
  });

  test.each(
    SOURCES.refused.map(({ source, runner }) => [source, runner] as const),
  )(
    "the source %j is refused as the runner refuses it: %s",
    (source, runner) => {
      expect(() => parseConfig({ updates: { key: KEY, source } })).toThrow(
        new ConfigError(
          `package.json "dekto".updates.source ${SOURCE_PROBLEMS[runner]}; it must be ${UPDATE_SOURCE_RULE}`,
        ),
      );
    },
  );

  test.each(SOURCES.accepted)(
    "the source %j is accepted as the runner accepts it",
    (source) => {
      expect(parseConfig({ updates: { key: KEY, source } })).toEqual({
        updates: { key: KEY, source },
      });
    },
  );

  test("the titlebar range is the runner's", () => {
    const source = readFileSync(
      new URL("../../../crates/dekto-gpui/src/transport.rs", import.meta.url),
      "utf8",
    );
    const range = /\((\d+\.\d+)\.\.=(\d+\.\d+)\)\.contains\(&height\)/.exec(
      source,
    );
    expect([Number(range?.[1]), Number(range?.[2])]).toEqual([
      TITLEBAR_HEIGHT.min,
      TITLEBAR_HEIGHT.max,
    ]);
  });
});

describe('"dekto".native.types', () => {
  const native = { crate: "native", modules: {} };
  const parsed = (value: object) =>
    parseConfig({ native: { ...native, ...value } }).native;

  test("is absent unless stated, and kept as stated", () => {
    expect(parsed({})).toEqual({ crate: "native", modules: new Map() });
    expect(parsed({})).not.toHaveProperty("types");
    for (const types of [
      "src/native-modules.d.ts",
      "types/native.d.ts",
      "../shared/native.d.ts",
    ])
      expect(parsed({ types })).toEqual({
        crate: "native",
        modules: new Map(),
        types,
      });
    expect(DEFAULT_MODULE_TYPES).toBe("src/native-modules.d.ts");
  });

  test.each([
    7,
    null,
    "",
    "src/native-modules.ts",
    "src/native-modules.d.ts/",
    "/Users/me/app/src/native-modules.d.ts",
    "src/native\0.d.ts",
  ])("%j is refused by name", (types) => {
    expect(() => parsed({ types })).toThrow(
      new ConfigError(
        `package.json "dekto".native.types must be ${MODULE_TYPES_RULE}`,
      ),
    );
  });

  test("is the one key native has beside crate and modules", () => {
    expect(() => parsed({ type: "src/native.d.ts" })).toThrow(
      new ConfigError(
        'package.json "dekto".native.type is not a known key (crate, modules, types)',
      ),
    );
  });
});

describe("resolveSettings", () => {
  test("defaults the entry and leaves the window to the runner", () => {
    expect(settings({}, {})).toEqual({
      app: APP,
      entry: join(APP, "src/index.tsx"),
    });
  });

  test("resolves the configured entry in the app and the typed one where it was typed", () => {
    expect(settings({ entry: "main.tsx" }, {}).entry).toBe(
      join(APP, "main.tsx"),
    );
    expect(settings({ entry: "main.tsx" }, { entry: "other.tsx" }).entry).toBe(
      join(APP, "below/other.tsx"),
    );
  });

  test("flags win over the configuration, key by key", () => {
    expect(
      settings(
        { title: "config", width: 1, height: 2, titlebar: "standard" },
        { title: "flag", height: "30.5", titlebar: "transparent" },
      ),
    ).toMatchObject({
      title: "flag",
      width: 1,
      height: 30.5,
      titlebar: "transparent",
    });
    expect(settings({ title: "config" }, { title: "" }).title).toBe("");
    expect(settings({ width: 1 }, { width: "2" }).width).toBe(2);
  });

  test("--no-fast-refresh turns Fast Refresh off, whatever the configuration says", () => {
    const off = { "no-fast-refresh": true } as const;
    expect(settings({}, {})).not.toHaveProperty("fastRefresh");
    for (const fastRefresh of [true, false])
      expect(settings({ fastRefresh }, {}).fastRefresh).toBe(fastRefresh);
    for (const config of [{}, { fastRefresh: true }, { fastRefresh: false }])
      expect(settings(config, off).fastRefresh).toBe(false);
    // It is the command's own matter.
    expect(runnerArguments(settings({}, off))).toEqual(["--dev"]);
  });

  test("a minimum is taken from the configuration or a flag, on either axis alone", () => {
    expect(settings({ minWidth: 300 }, {})).toMatchObject({ minWidth: 300 });
    expect(settings({}, { "min-height": "240.5" })).toMatchObject({
      minHeight: 240.5,
    });
    expect(
      settings({ minWidth: 300, minHeight: 200 }, { "min-width": "400" }),
    ).toMatchObject({ minWidth: 400, minHeight: 200 });
    // Equal to the size, stated or the runner's default, is accepted.
    expect(
      settings({ minWidth: DEFAULT_WINDOW_WIDTH, minHeight: 480 }, {}),
    ).toMatchObject({ minWidth: 640, minHeight: 480 });
    expect(
      settings({ width: 1000, minWidth: 1000 }, { width: "1000" }).minWidth,
    ).toBe(1000);
  });

  test.each<[AppConfig, DevFlags, string]>([
    [
      { minWidth: 641 },
      {},
      "package.json \"dekto\".minWidth (641 points) is larger than the window's width (640 points, the runner's default); the window would open smaller than its own minimum",
    ],
    [
      { width: 300, minWidth: 301 },
      {},
      'package.json "dekto".minWidth (301 points) is larger than the window\'s width (300 points, package.json "dekto".width); the window would open smaller than its own minimum',
    ],
    [
      { width: 800, minWidth: 700 },
      { width: "600" },
      'package.json "dekto".minWidth (700 points) is larger than the window\'s width (600 points, --width); the window would open smaller than its own minimum',
    ],
    [
      {},
      { "min-height": "480.5" },
      "--min-height (480.5 points) is larger than the window's height (480 points, the runner's default); the window would open smaller than its own minimum",
    ],
    [
      { height: 200 },
      { "min-height": "201" },
      '--min-height (201 points) is larger than the window\'s height (200 points, package.json "dekto".height); the window would open smaller than its own minimum',
    ],
  ])(
    "a minimum larger than the window's size is refused naming both: %j %j",
    (config, flags, message) => {
      expect(() => settings(config, flags)).toThrow(new ConfigError(message));
    },
  );

  test("a minimum is compared as the runner stores it, in single precision", () => {
    // 640.00001 rounds to 640 in an f32, so the runner accepts it.
    expect(settings({ minWidth: 640.00001 }, {}).minWidth).toBe(640.00001);
  });

  test.each([
    [{ width: "wide" }, "--width must be a finite positive number of points"],
    [
      { "min-width": "0" },
      "--min-width must be a finite positive number of points",
    ],
    [
      { "min-height": "" },
      "--min-height must be a finite positive number of points",
    ],
    [{ width: "" }, "--width must be a finite positive number of points"],
    [{ height: "-3" }, "--height must be a finite positive number of points"],
    [
      { titlebar: "transparent:5" },
      "--titlebar must be standard, transparent or transparent:<points> (28 to 96)",
    ],
    [{ entry: "" }, "the entry argument must not be empty"],
  ])("%j is refused by name", (flags, message) => {
    expect(() => settings({}, flags)).toThrow(new ConfigError(message));
  });
});

test("only what is configured becomes a runner argument", () => {
  expect(runnerArguments(settings({}, {}))).toEqual(["--dev"]);
  expect(
    runnerArguments(
      settings(
        {
          appId: "com.example.notes",
          title: "A b",
          width: 640,
          height: 480.5,
          minWidth: 300,
          minHeight: 240.5,
          titlebar: "transparent",
        },
        {},
      ),
    ),
  ).toEqual([
    "--dev",
    "--app",
    "com.example.notes",
    "--title",
    "A b",
    "--width",
    "640",
    "--height",
    "480.5",
    "--min-width",
    "300",
    "--min-height",
    "240.5",
    "--titlebar",
    "transparent",
  ]);
  expect(runnerArguments(settings({ minHeight: 100 }, {}))).toEqual([
    "--dev",
    "--min-height",
    "100",
  ]);
});

test("only a menu-bar-only app's runner is started with --menu-bar-app", () => {
  const started = (dekto: unknown) =>
    runnerArguments(settings(parseConfig(dekto), {}));
  expect(started({ titlebar: "standard", menuBarApp: true })).toEqual([
    "--dev",
    "--titlebar",
    "standard",
    "--menu-bar-app",
  ]);
  // A runner from before the flag still runs every other app.
  for (const dekto of [{}, { menuBarApp: false }])
    expect(started(dekto)).toEqual(["--dev"]);
});

test("the app id becomes --app, so the runner knows which app's data a dev run keeps", () => {
  const config = parseConfig({ app: "com.example.notes" });
  expect(runnerArguments(settings(config, {}))).toEqual([
    "--dev",
    "--app",
    "com.example.notes",
  ]);
  // No flag of dekto dev names another app.
  expect(
    runnerArguments(settings(config, { title: "Notes", width: "320" })),
  ).toEqual([
    "--dev",
    "--app",
    "com.example.notes",
    "--title",
    "Notes",
    "--width",
    "320",
  ]);
  expect(runnerArguments(settings(parseConfig({}), {}))).toEqual(["--dev"]);
});

describe("the app's package.json", () => {
  test("is the nearest one at or above the working directory", () => {
    const root = temporaryDirectory();
    const below = join(root, "app/src/deep");
    mkdirSync(below, { recursive: true });
    writeFileSync(join(root, "package.json"), "{}");
    expect(findApp(below)).toBe(root);
    writeFileSync(join(root, "app/package.json"), "{}");
    expect(findApp(below)).toBe(join(root, "app"));
    expect(findApp(join(root, "app"))).toBe(join(root, "app"));
  });

  test("gives its dekto object", () => {
    const app = temporaryDirectory();
    writeFileSync(join(app, "package.json"), '{"dekto":{"title":"Hi"}}');
    expect(readConfig(app)).toEqual({ title: "Hi" });
    writeFileSync(join(app, "package.json"), '{"name":"app"}');
    expect(readConfig(app)).toEqual({});
  });

  test.each([
    ["{", "cannot read"],
    ["[]", "must hold a JSON object"],
    ['{"dekto":true}', 'package.json "dekto" must be an object'],
  ])("%j is refused", (contents, message) => {
    const app = temporaryDirectory();
    writeFileSync(join(app, "package.json"), contents);
    expect(() => readConfig(app)).toThrow(ConfigError);
    expect(() => readConfig(app)).toThrow(message);
  });
});
