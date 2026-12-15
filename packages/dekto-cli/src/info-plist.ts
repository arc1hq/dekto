// A packaged app's `Contents/Info.plist`, written as XML text. Every string comes from a
// rule that excludes the characters XML 1.0 forbids (the app id rule, the name rule and
// the version rule), so escaping `&`, `<` and `>` is all it needs.

import { executableName } from "./macos-bundle.js";

/** What Info.plist states about the app. */
export interface InfoPlist {
  /** `CFBundleIdentifier`: the app id. */
  readonly identifier: string;
  /**
   * `CFBundleName` and `CFBundleDisplayName` as written, and decomposed by
   * {@link executableName}, `CFBundleExecutable` unless {@link InfoPlist.executable} names it.
   */
  readonly name: string;
  /**
   * `CFBundleExecutable`, the file name in `Contents/MacOS`, when it is not the name: the
   * dev app's `dekto-runner`.
   */
  readonly executable?: string;
  /** `CFBundleShortVersionString`. */
  readonly version: string;
  /** `CFBundleVersion`. */
  readonly build: string;
  /**
   * `LSMinimumSystemVersion`: the runner's own minimum macOS; absent, the key is left out,
   * as in the dev app, whose runner `dekto dev` starts itself.
   */
  readonly minimumSystemVersion?: string;
  /**
   * `LSUIElement`: whether the app runs from the menu bar only, so that macOS starts it
   * with no Dock icon and no menu bar of its own.
   */
  readonly menuBarApp?: boolean;
  /** `CFBundleIconFile`, the icon's name in `Contents/Resources`; absent without an icon. */
  readonly iconFile?: string;
}

/**
 * The text of the Info.plist that states `plist`, keys in a fixed order;
 * `LSMinimumSystemVersion` only with a minimum, `LSUIElement` only for a menu-bar-only
 * app, and `CFBundleIconFile` last, and only with an icon.
 */
export function infoPlist(plist: InfoPlist): string {
  const strings: readonly (readonly [string, string])[] = [
    ["CFBundleIdentifier", plist.identifier],
    ["CFBundleName", plist.name],
    ["CFBundleDisplayName", plist.name],
    ["CFBundleExecutable", plist.executable ?? executableName(plist.name)],
    ["CFBundlePackageType", "APPL"],
    ["CFBundleInfoDictionaryVersion", "6.0"],
    ["CFBundleShortVersionString", plist.version],
    ["CFBundleVersion", plist.build],
    ...(plist.minimumSystemVersion === undefined
      ? []
      : [["LSMinimumSystemVersion", plist.minimumSystemVersion] as const]),
  ];
  return [
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">',
    '<plist version="1.0">',
    "<dict>",
    ...strings.flatMap(([key, value]) => [
      `\t<key>${key}</key>`,
      `\t<string>${escapeXml(value)}</string>`,
    ]),
    "\t<key>NSHighResolutionCapable</key>",
    "\t<true/>",
    ...(plist.menuBarApp === true
      ? ["\t<key>LSUIElement</key>", "\t<true/>"]
      : []),
    ...(plist.iconFile === undefined
      ? []
      : [
          "\t<key>CFBundleIconFile</key>",
          `\t<string>${escapeXml(plist.iconFile)}</string>`,
        ]),
    "</dict>",
    "</plist>",
    "",
  ].join("\n");
}

function escapeXml(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}
