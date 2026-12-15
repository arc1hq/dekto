import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { infoPlist } from "./info-plist.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

const NOTES = {
  identifier: "com.example.notes",
  name: "Notes",
  version: "1.2.0",
  build: "42",
  minimumSystemVersion: "11.0",
};

test("Info.plist states the app in a fixed order", () => {
  expect(infoPlist(NOTES)).toBe(`<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
\t<key>CFBundleIdentifier</key>
\t<string>com.example.notes</string>
\t<key>CFBundleName</key>
\t<string>Notes</string>
\t<key>CFBundleDisplayName</key>
\t<string>Notes</string>
\t<key>CFBundleExecutable</key>
\t<string>Notes</string>
\t<key>CFBundlePackageType</key>
\t<string>APPL</string>
\t<key>CFBundleInfoDictionaryVersion</key>
\t<string>6.0</string>
\t<key>CFBundleShortVersionString</key>
\t<string>1.2.0</string>
\t<key>CFBundleVersion</key>
\t<string>42</string>
\t<key>LSMinimumSystemVersion</key>
\t<string>11.0</string>
\t<key>NSHighResolutionCapable</key>
\t<true/>
</dict>
</plist>
`);
});

test("CFBundleIconFile comes last, and only with an icon", () => {
  const without = infoPlist(NOTES);
  expect(without).not.toContain("CFBundleIconFile");
  expect(infoPlist({ ...NOTES, iconFile: "AppIcon" })).toBe(
    without.replace(
      "\t<true/>\n",
      "\t<true/>\n\t<key>CFBundleIconFile</key>\n\t<string>AppIcon</string>\n",
    ),
  );
});

test("LSUIElement is there only for a menu-bar-only app, before the icon", () => {
  const icon = { ...NOTES, iconFile: "AppIcon" };
  const without = infoPlist(icon);
  expect(without).not.toContain("LSUIElement");
  expect(infoPlist({ ...icon, menuBarApp: false })).toBe(without);
  expect(infoPlist({ ...icon, menuBarApp: true })).toBe(
    without.replace(
      "\t<true/>\n",
      "\t<true/>\n\t<key>LSUIElement</key>\n\t<true/>\n",
    ),
  );
});

test("&, < and > in the name are escaped", () => {
  const text = infoPlist({ ...NOTES, name: 'Notes & <Co> > "it\'s"' });
  expect(text).toContain(
    '\t<string>Notes &amp; &lt;Co&gt; &gt; "it\'s"</string>',
  );
  expect(text).not.toContain("<Co>");
});

test("CFBundleExecutable is the name decomposed (NFD), and CFBundleName and CFBundleDisplayName keep it as written", () => {
  const text = infoPlist({ ...NOTES, name: "H\u00e9llo" });
  expect(text).toContain(
    "\t<key>CFBundleName</key>\n\t<string>H\u00e9llo</string>\n\t<key>CFBundleDisplayName</key>\n\t<string>H\u00e9llo</string>\n\t<key>CFBundleExecutable</key>\n\t<string>He\u0301llo</string>\n",
  );
});

test("an executable that is not the name, and no minimum macOS, as the dev app has", () => {
  const text = infoPlist({
    identifier: NOTES.identifier,
    name: "Notes Dev",
    executable: "dekto-runner",
    version: NOTES.version,
    build: NOTES.build,
  });
  expect(text).toContain(
    "\t<key>CFBundleExecutable</key>\n\t<string>dekto-runner</string>\n",
  );
  expect(text).not.toContain("LSMinimumSystemVersion");
  expect(text).toBe(
    infoPlist({ ...NOTES, name: "Notes Dev" })
      .replace(
        "<string>Notes Dev</string>\n\t<key>CFBundlePackageType",
        "<string>dekto-runner</string>\n\t<key>CFBundlePackageType",
      )
      .replace(
        "\t<key>LSMinimumSystemVersion</key>\n\t<string>11.0</string>\n",
        "",
      ),
  );
});

test("plutil accepts it, and reads back every value", ({ skip }) => {
  skip(process.platform !== "darwin", "plutil is part of macOS only");
  const path = join(temporaryDirectory(), "Info.plist");
  const name = "Notes & <Co> ✎";
  writeFileSync(
    path,
    infoPlist({ ...NOTES, name, iconFile: "AppIcon", menuBarApp: true }),
  );
  expect(execFileSync("plutil", ["-lint", path], { encoding: "utf8" })).toBe(
    `${path}: OK\n`,
  );
  const json = JSON.parse(
    execFileSync("plutil", ["-convert", "json", "-o", "-", path], {
      encoding: "utf8",
    }),
  );
  expect(json).toEqual({
    CFBundleIdentifier: "com.example.notes",
    CFBundleName: name,
    CFBundleDisplayName: name,
    CFBundleExecutable: name,
    CFBundlePackageType: "APPL",
    CFBundleInfoDictionaryVersion: "6.0",
    CFBundleShortVersionString: "1.2.0",
    CFBundleVersion: "42",
    LSMinimumSystemVersion: "11.0",
    NSHighResolutionCapable: true,
    LSUIElement: true,
    CFBundleIconFile: "AppIcon",
  });
});
