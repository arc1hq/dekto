import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { describe, expect, onTestFinished, test } from "vitest";
import { DEV_APP_DIRECTORY, type DevAppRequest, devApp } from "./dev-app.js";
import { infoPlist } from "./info-plist.js";
import { MAX_APP_NAME_BYTES } from "./macos-bundle.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

/** An app directory and a runner file beside it. */
function notes(
  overrides: Partial<DevAppRequest> = {},
): DevAppRequest & { readonly root: string } {
  const directory = temporaryDirectory();
  const app = join(directory, "notes");
  mkdirSync(app);
  const runner = join(directory, "dekto-runner");
  writeFileSync(runner, "");
  return {
    app,
    appId: "com.example.notes",
    name: "Notes",
    title: "Notes window",
    menuBarApp: false,
    runner,
    platform: "darwin",
    ...overrides,
    root: join(app, DEV_APP_DIRECTORY),
  };
}

/** The dev app `request` makes, by its `<Name> Dev`. */
const bundleOf = (request: { readonly root: string }, name = "Notes Dev") =>
  join(request.root, `${name}.app`);

const executableOf = (bundle: string) =>
  join(bundle, "Contents/MacOS/dekto-runner");

const plistOf = (bundle: string) => join(bundle, "Contents/Info.plist");

const WARNING = "Notifications are unavailable in this run: ";

describe("devApp", () => {
  test("makes <Name> Dev.app: Info.plist with <app id>.dev, and the runner as a symbolic link", () => {
    const request = notes();
    const bundle = bundleOf(request);
    expect(devApp(request)).toEqual({ executable: executableOf(bundle) });
    expect(readFileSync(plistOf(bundle), "utf8")).toBe(
      infoPlist({
        identifier: "com.example.notes.dev",
        name: "Notes Dev",
        executable: "dekto-runner",
        version: "1",
        build: "1",
      }),
    );
    expect(lstatSync(executableOf(bundle)).isSymbolicLink()).toBe(true);
    expect(readlinkSync(executableOf(bundle))).toBe(request.runner);
    // Spotlight skips the folder; staging leaves nothing beside the app.
    expect(request.root).toBe(
      join(request.app, "node_modules/.cache/dekto/dev-app.noindex"),
    );
    expect(readdirSync(request.root)).toEqual(["Notes Dev.app"]);
  });

  test("a menu-bar-only app's states LSUIElement, and is made again when the app changes to one or back", () => {
    const request = notes();
    const plist = plistOf(bundleOf(request));
    devApp(request);
    const regular = readFileSync(plist, "utf8");
    expect(regular).not.toContain("LSUIElement");
    devApp({ ...request, menuBarApp: true });
    expect(readFileSync(plist, "utf8")).toContain(
      "\t<key>LSUIElement</key>\n\t<true/>\n",
    );
    devApp(request);
    expect(readFileSync(plist, "utf8")).toBe(regular);
  });

  test("nothing off macOS or without an app id", () => {
    for (const request of [
      notes({ platform: "linux" }),
      notes({ appId: undefined }),
    ]) {
      expect(devApp(request)).toEqual({ executable: request.runner });
      expect(existsSync(join(request.app, "node_modules"))).toBe(false);
    }
  });

  test("named by the name, else the window title, else the app id, whichever makes a name", () => {
    const named = (overrides: Partial<DevAppRequest>) => {
      const request = notes(overrides);
      devApp(request);
      return readdirSync(request.root);
    };
    expect(named({})).toEqual(["Notes Dev.app"]);
    expect(named({ name: undefined })).toEqual(["Notes window Dev.app"]);
    expect(named({ name: undefined, title: "a/b" })).toEqual([
      "com.example.notes Dev.app",
    ]);
    expect(named({ name: undefined, title: undefined })).toEqual([
      "com.example.notes Dev.app",
    ]);
    // "<Name> Dev" must make a name itself: four more bytes than the name.
    const longest = "n".repeat(MAX_APP_NAME_BYTES - " Dev".length);
    expect(named({ name: longest })).toEqual([`${longest} Dev.app`]);
    expect(named({ name: `${longest}n` })).toEqual(["Notes window Dev.app"]);
  });

  test("an id or a name the dev app cannot have starts the bare runner with a warning", () => {
    const tooLong = "n".repeat(MAX_APP_NAME_BYTES);
    const nameless = notes({
      appId: `com.${"a".repeat(60)}.${"b".repeat(60)}`,
      name: tooLong,
      title: tooLong,
    });
    expect(devApp(nameless)).toEqual({
      executable: nameless.runner,
      warning: `${WARNING}neither package.json "dekto".name, the window title nor the app id makes a name for the dev app "<Name> Dev"; set a shorter "dekto".name.`,
    });
    // 249 characters is an app id, and with ".dev" 253 still is.
    const label = "a".repeat(60);
    const longestId = `${[label, label, label, label].join(".")}.${"b".repeat(5)}`;
    expect(longestId).toHaveLength(249);
    const longest = notes({ appId: longestId });
    expect(devApp(longest).warning).toBeUndefined();
    const over = notes({ appId: `${longestId}b` });
    expect(devApp(over)).toEqual({
      executable: over.runner,
      warning: `${WARNING}the dev app's id ${longestId}b.dev is longer than an app id may be; use a shorter package.json "dekto".app.`,
    });
    expect(existsSync(join(over.app, "node_modules"))).toBe(false);
  });

  test("a current dev app is used as it is", () => {
    const request = notes();
    const bundle = bundleOf(request);
    devApp(request);
    const before = [bundle, plistOf(bundle), executableOf(bundle)].map(
      (path) => lstatSync(path).ino,
    );
    expect(devApp(request)).toEqual({ executable: executableOf(bundle) });
    expect(
      [bundle, plistOf(bundle), executableOf(bundle)].map(
        (path) => lstatSync(path).ino,
      ),
    ).toEqual(before);
  });

  test("a stale one is made again: another runner, or an Info.plist that differs", () => {
    const request = notes();
    const bundle = bundleOf(request);
    devApp(request);
    const plist = readFileSync(plistOf(bundle), "utf8");
    const other = join(request.root, "..", "other-runner");
    expect(devApp({ ...request, runner: other })).toEqual({
      executable: executableOf(bundle),
    });
    expect(readlinkSync(executableOf(bundle))).toBe(other);
    for (const stale of [
      plist.replace("Notes Dev", "Notes Dew"),
      `${plist}x`,
    ]) {
      writeFileSync(plistOf(bundle), stale);
      devApp(request);
      expect(readFileSync(plistOf(bundle), "utf8")).toBe(plist);
      expect(readlinkSync(executableOf(bundle))).toBe(request.runner);
      expect(readdirSync(request.root)).toEqual(["Notes Dev.app"]);
    }
  });

  test("anything dekto did not make is refused, left as it is, and the bare runner starts", () => {
    const refusals: readonly [string, (bundle: string) => void][] = [
      ["a file", (bundle) => writeFileSync(bundle, "")],
      [
        "a symbolic link to a directory",
        (bundle) => {
          const elsewhere = `${bundle}-elsewhere`;
          mkdirSync(join(elsewhere, "Contents/MacOS"), { recursive: true });
          symlinkSync(elsewhere, bundle);
        },
      ],
      [
        "another file in it",
        (bundle) => writeFileSync(join(bundle, "Contents/MacOS/other"), ""),
      ],
      [
        "Info.plist a symbolic link",
        (bundle) => {
          rmSync(plistOf(bundle));
          symlinkSync(join(bundle, "..", "elsewhere.plist"), plistOf(bundle));
        },
      ],
      [
        "the executable a regular file",
        (bundle) => {
          rmSync(executableOf(bundle));
          writeFileSync(executableOf(bundle), "#!/bin/sh\n");
        },
      ],
      ["no executable", (bundle) => rmSync(executableOf(bundle))],
    ];
    for (const [what, change] of refusals) {
      const request = notes();
      const bundle = bundleOf(request);
      if (what === "a file" || what.startsWith("a symbolic link"))
        mkdirSync(request.root, { recursive: true });
      else devApp(request);
      change(bundle);
      const before = snapshot(request.root);
      expect(devApp(request), what).toEqual({
        executable: request.runner,
        warning: `${WARNING}${bundle} is not a dev app dekto made; remove it to let dekto make it again.`,
      });
      expect(snapshot(request.root), what).toEqual(before);
    }
  });

  test("a folder that is not a directory is refused", () => {
    const request = notes();
    mkdirSync(join(request.root, ".."), { recursive: true });
    mkdirSync(join(request.app, "elsewhere"));
    symlinkSync(join(request.app, "elsewhere"), request.root);
    expect(devApp(request)).toEqual({
      executable: request.runner,
      warning: `${WARNING}${request.root} is not a directory; remove it to let dekto make the dev app.`,
    });
    expect(readdirSync(join(request.app, "elsewhere"))).toEqual([]);
  });

  test("a dev app that cannot be written starts the bare runner with a warning", ({
    skip,
  }) => {
    skip(process.getuid?.() === 0, "root writes anywhere");
    const request = notes();
    mkdirSync(request.root, { recursive: true });
    chmodSync(request.root, 0o500);
    onTestFinished(() => chmodSync(request.root, 0o700));
    expect(devApp(request)).toEqual({
      executable: request.runner,
      warning: `${WARNING}cannot make the dev app ${bundleOf(request)} (EACCES).`,
    });
  });
});

/** Every path below `directory` with its kind and, for files and links, what it holds. */
function snapshot(directory: string): Record<string, string> {
  const entries: Record<string, string> = {};
  const visit = (path: string) => {
    const stats = lstatSync(path);
    if (stats.isSymbolicLink()) entries[path] = `link ${readlinkSync(path)}`;
    else if (stats.isFile()) entries[path] = `file ${readFileSync(path)}`;
    else if (stats.isDirectory()) {
      entries[path] = "directory";
      for (const name of readdirSync(path)) visit(join(path, name));
    }
  };
  visit(directory);
  return entries;
}
