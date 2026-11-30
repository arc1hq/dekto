import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, test } from "vitest";
import { APP_ID_RULE } from "./app-id.js";
import type { DevFlags } from "./arguments.js";
import {
  type AppConfig,
  ConfigError,
  findApp,
  parseConfig,
  readConfig,
  resolveSettings,
  runnerArguments,
  TITLEBAR_HEIGHT,
} from "./config.js";
import { ICON_RULE } from "./icon.js";
import { APP_NAME_RULE } from "./macos-bundle.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

const APP = resolve("/app");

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
      titlebar: "transparent:40.5",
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
      new ConfigError('package.json "tansy" must be an object'),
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
      "is not a known key (app, entry, name, icon, title, width, height, titlebar)",
    ],
    [
      "__proto__",
      {},
      "is not a known key (app, entry, name, icon, title, width, height, titlebar)",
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
    ["height", true, points],
    ["titlebar", 40, text],
    ["titlebar", "hidden", titlebar],
    ["titlebar", "standard:40", titlebar],
    ["titlebar", "transparent:", titlebar],
    ["titlebar", "transparent:27.9", titlebar],
    ["titlebar", "transparent:96.1", titlebar],
    ["titlebar", "transparent:NaN", titlebar],
    ["titlebar", "transparent:40 ", titlebar],
  ])("%s %j is refused by name", (key, value, message) => {
    const parsed: unknown = JSON.parse(
      `{${JSON.stringify(key)}:${JSON.stringify(value)}}`,
    );
    expect(() => parseConfig(parsed)).toThrow(
      new ConfigError(`package.json "tansy".${key} ${message}`),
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

  test("the titlebar range is the runner's", () => {
    const source = readFileSync(
      new URL("../../../crates/tansy-gpui/src/transport.rs", import.meta.url),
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

  test.each([
    [{ width: "wide" }, "--width must be a finite positive number of points"],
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
        { title: "A b", width: 640, height: 480.5, titlebar: "transparent" },
        {},
      ),
    ),
  ).toEqual([
    "--dev",
    "--title",
    "A b",
    "--width",
    "640",
    "--height",
    "480.5",
    "--titlebar",
    "transparent",
  ]);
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

  test("gives its tansy object", () => {
    const app = temporaryDirectory();
    writeFileSync(join(app, "package.json"), '{"tansy":{"title":"Hi"}}');
    expect(readConfig(app)).toEqual({ title: "Hi" });
    writeFileSync(join(app, "package.json"), '{"name":"app"}');
    expect(readConfig(app)).toEqual({});
  });

  test.each([
    ["{", "cannot read"],
    ["[]", "must hold a JSON object"],
    ['{"tansy":true}', 'package.json "tansy" must be an object'],
  ])("%j is refused", (contents, message) => {
    const app = temporaryDirectory();
    writeFileSync(join(app, "package.json"), contents);
    expect(() => readConfig(app)).toThrow(ConfigError);
    expect(() => readConfig(app)).toThrow(message);
  });
});
