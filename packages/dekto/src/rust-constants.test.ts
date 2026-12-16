import { describe, expect, test } from "vitest";
import { FIRST_DAY, LAST_DAY } from "./date-iso.js";
import type { Batch } from "./protocol.js";
import * as protocol from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import {
  type ConstantValue,
  packageLiteral,
  readPackageConstant,
  readPackageLiteral,
  readRepoFile,
  readRustConstant,
  readRustDefault,
  rustConstant,
  rustDefaultField,
  stringConstant,
  typescriptConstant,
} from "./rust-constants.test-helper.js";
import { clampStepper, snapSlider } from "./shadow-tree.js";
import { MAX_LAYOUT_POINTS } from "./style.js";

// Every TypeScript wire limit and wire default that mirrors a Rust constant, pinned
// to the Rust declaration. The Rust side is read from source, so a changed, renamed
// or removed Rust constant fails here by name. The JS accent colour is pinned by
// controls.test.ts ("the JS accent equals the native Slider default fill colour").

const CORE = "crates/dekto-core/src";

/** One TypeScript value and the Rust declaration it mirrors. */
interface Pin {
  readonly typescript: string;
  /** Read inside the test, so a renamed TypeScript constant fails its own row. */
  readonly value: () => ConstantValue;
  readonly rust: { readonly file: string; readonly name: string };
}

const pin = (
  typescript: string,
  value: () => ConstantValue,
  file: string,
  name: string = typescript,
): Pin => ({ typescript, value, rust: { file: `${CORE}/${file}`, name } });

/** `protocol.ts` exports, keyed by export name; every `MAX_*` and `MIN_*` export must appear. */
const PROTOCOL_PINS: readonly Pin[] = [
  pin("PROTOCOL_VERSION", () => protocol.PROTOCOL_VERSION, "lib.rs"),
  pin("MAX_SLIDER_NUMBER", () => protocol.MAX_SLIDER_NUMBER, "slider.rs"),
  pin(
    "MAX_TRANSITION_DURATION_MS",
    () => protocol.MAX_TRANSITION_DURATION_MS,
    "values.rs",
  ),
  pin(
    "MAX_ACCESSIBILITY_TEXT_BYTES",
    () => protocol.MAX_ACCESSIBILITY_TEXT_BYTES,
    "accessibility.rs",
  ),
  pin(
    "MAX_LIST_METADATA_ENTRIES",
    () => protocol.MAX_LIST_METADATA_ENTRIES,
    "list.rs",
  ),
  pin(
    "MAX_BATCH_LIST_METADATA_ENTRIES",
    () => protocol.MAX_BATCH_LIST_METADATA_ENTRIES,
    "list.rs",
  ),
  pin(
    "MAX_TOTAL_LIST_METADATA_ENTRIES",
    () => protocol.MAX_TOTAL_LIST_METADATA_ENTRIES,
    "list.rs",
  ),
  pin(
    "MAX_IMAGE_PATH_BYTES",
    () => protocol.MAX_IMAGE_PATH_BYTES,
    "protocol.rs",
  ),
  pin(
    "MAX_IMAGE_DATA_BYTES",
    () => protocol.MAX_IMAGE_DATA_BYTES,
    "protocol.rs",
  ),
  pin(
    "MAX_BATCH_IMAGE_BYTES",
    () => protocol.MAX_BATCH_IMAGE_BYTES,
    "protocol.rs",
  ),
  pin(
    "MAX_TOTAL_IMAGE_BYTES",
    () => protocol.MAX_TOTAL_IMAGE_BYTES,
    "protocol.rs",
  ),
  pin("MAX_REQUEST_ROWS", () => protocol.MAX_REQUEST_ROWS, "list.rs"),
  pin(
    "MAX_DROP_FILES",
    () => protocol.MAX_DROP_FILES,
    "protocol/drop_files.rs",
  ),
  pin(
    "MAX_DROP_NAME_BYTES",
    () => protocol.MAX_DROP_NAME_BYTES,
    "protocol/drop_files.rs",
  ),
  pin(
    "MAX_DROP_PATH_BYTES",
    () => protocol.MAX_DROP_PATH_BYTES,
    "protocol/drop_files.rs",
  ),
  pin(
    "MAX_DROP_BYTES",
    () => protocol.MAX_DROP_BYTES,
    "protocol/drop_files.rs",
  ),
  // Drops share their handle table with picks, save targets and listings (DLG-1).
  pin(
    "MAX_DROP_HANDLES",
    () => protocol.MAX_DROP_HANDLES,
    "files.rs",
    "MAX_FILE_HANDLES",
  ),
  pin("MAX_TABLE_COLUMN", () => protocol.MAX_TABLE_COLUMN, "table.rs"),
  pin("MAX_KEY_BYTES", () => protocol.MAX_KEY_BYTES, "lib.rs"),
  pin("MAX_TEXT_BYTES", () => protocol.MAX_TEXT_BYTES, "tree.rs"),
  pin(
    "MAX_FONT_FAMILY_BYTES",
    () => protocol.MAX_FONT_FAMILY_BYTES,
    "font_family.rs",
  ),
  pin("MAX_FONT_FAMILIES", () => protocol.MAX_FONT_FAMILIES, "font_family.rs"),
  pin("MAX_LIST_COUNT", () => protocol.MAX_LIST_COUNT, "list.rs"),
  pin("MAX_LIST_RUNS", () => protocol.MAX_LIST_RUNS, "list.rs"),
  pin("MAX_LIST_SPLICES", () => protocol.MAX_LIST_SPLICES, "list.rs"),
  pin("MAX_CLIPBOARD_BYTES", () => protocol.MAX_CLIPBOARD_BYTES, "host_api.rs"),
  pin("MAX_URL_BYTES", () => protocol.MAX_URL_BYTES, "host_api.rs"),
  pin("MAX_SELECTION_RANGES", () => protocol.MAX_SELECTION_RANGES, "list.rs"),
  pin("MAX_SPLIT_PANES", () => protocol.MAX_SPLIT_PANES, "split.rs"),
  pin(
    "MAX_TOOLBAR_CHILDREN",
    () => protocol.MAX_TOOLBAR_CHILDREN,
    "toolbar.rs",
  ),
  pin(
    "MAX_TOOLBAR_OVERFLOW_ITEMS",
    () => protocol.MAX_TOOLBAR_OVERFLOW_ITEMS,
    "toolbar.rs",
  ),
  pin("MAX_SPLIT_THICKNESS", () => protocol.MAX_SPLIT_THICKNESS, "split.rs"),
  pin(
    "MAX_MULTILINE_LINES",
    () => protocol.MAX_MULTILINE_LINES,
    "multiline.rs",
  ),
  pin("MAX_SCROLL_OFFSET", () => protocol.MAX_SCROLL_OFFSET, "scroll.rs"),
  pin(
    "MAX_WINDOW_TITLE_BYTES",
    () => protocol.MAX_WINDOW_TITLE_BYTES,
    "menu_bar.rs",
  ),
  pin(
    "MAX_MENU_LABEL_BYTES",
    () => protocol.MAX_MENU_LABEL_BYTES,
    "menu_bar.rs",
  ),
  pin(
    "MAX_TOTAL_MENU_LABEL_BYTES",
    () => protocol.MAX_TOTAL_MENU_LABEL_BYTES,
    "menu_bar.rs",
  ),
  pin("MAX_MENUS", () => protocol.MAX_MENUS, "menu_bar.rs"),
  pin("MAX_MENU_ITEMS", () => protocol.MAX_MENU_ITEMS, "menu_bar.rs"),
  pin("MAX_MENU_DEPTH", () => protocol.MAX_MENU_DEPTH, "menu_bar.rs"),
  pin("MAX_MENU_SHORTCUTS", () => protocol.MAX_MENU_SHORTCUTS, "menu_bar.rs"),
  pin("MAX_STATUS_ITEMS", () => protocol.MAX_STATUS_ITEMS, "status_item.rs"),
  pin(
    "MAX_STATUS_MENU_ITEMS",
    () => protocol.MAX_STATUS_MENU_ITEMS,
    "status_item.rs",
  ),
  pin(
    "MAX_TOTAL_STATUS_LABEL_BYTES",
    () => protocol.MAX_TOTAL_STATUS_LABEL_BYTES,
    "status_item.rs",
  ),
  pin(
    "MAX_STATUS_TITLE_BYTES",
    () => protocol.MAX_STATUS_TITLE_BYTES,
    "status_item.rs",
  ),
  pin(
    "MAX_STATUS_TEXT_BYTES",
    () => protocol.MAX_STATUS_TEXT_BYTES,
    "status_item.rs",
  ),
  pin(
    "MAX_STATUS_SYMBOL_BYTES",
    () => protocol.MAX_STATUS_SYMBOL_BYTES,
    "status_item.rs",
  ),
  pin(
    "MAX_STATUS_ICON_PATH_BYTES",
    () => protocol.MAX_STATUS_ICON_PATH_BYTES,
    "status_item.rs",
  ),
  pin("MAX_NUMBER_OF_LINES", () => protocol.MAX_NUMBER_OF_LINES, "protocol.rs"),
  pin("MIN_ASPECT_RATIO", () => protocol.MIN_ASPECT_RATIO, "values.rs"),
  pin("MAX_ASPECT_RATIO", () => protocol.MAX_ASPECT_RATIO, "values.rs"),
  pin("MAX_SHADOW_BLUR", () => protocol.MAX_SHADOW_BLUR, "values.rs"),
  pin("MAX_SHADOW_OFFSET", () => protocol.MAX_SHADOW_OFFSET, "values.rs"),
  pin("MAX_WINDOWS", () => protocol.MAX_WINDOWS, "window.rs"),
  pin(
    "MIN_TRANSPARENT_TITLEBAR",
    () => protocol.MIN_TRANSPARENT_TITLEBAR,
    "window.rs",
  ),
  pin(
    "MAX_TRANSPARENT_TITLEBAR",
    () => protocol.MAX_TRANSPARENT_TITLEBAR,
    "window.rs",
  ),
];

/**
 * `protocol.ts` limits whose Rust declaration names another constant, which the
 * literal reader refuses by design. Each has its own test below.
 */
const DERIVED_PROTOCOL_PINS: readonly string[] = ["MAX_WINDOW_ROOT"];

/**
 * Other modules' constants. Exported ones are imported; module-private ones are
 * read from source by name (see `readPackageConstant`), so a move between modules
 * keeps the pin and a rename fails it.
 */
const PACKAGE_PINS: readonly Pin[] = [
  pin("date-iso FIRST_DAY", () => FIRST_DAY, "civil.rs", "MIN_DAY"),
  pin("date-iso LAST_DAY", () => LAST_DAY, "civil.rs", "MAX_DAY"),
  // What JS sends for a transparent titlebar whose app gives no height.
  pin(
    "protocol DEFAULT_TRANSPARENT_TITLEBAR",
    () => protocol.DEFAULT_TRANSPARENT_TITLEBAR,
    "window.rs",
    "DEFAULT_TRANSPARENT_TITLEBAR",
  ),
  pin(
    "style MAX_LAYOUT_POINTS",
    () => MAX_LAYOUT_POINTS,
    "values.rs",
    "MAX_MAGNITUDE",
  ),
  // Popover anchor points and offsets decode as `Finite`/`NonNegative`.
  pin(
    "menu MAX_POINTS",
    () => readPackageConstant("MAX_POINTS"),
    "values.rs",
    "MAX_MAGNITUDE",
  ),
  // The emitter names this limit when native refuses a longer batch.
  pin(
    "op-emitter MAX_OPS",
    () => readPackageConstant("MAX_OPS"),
    "tree.rs",
    "MAX_OPS",
  ),
  pin(
    "outline-source MAX_ITEMS",
    () => readPackageConstant("MAX_ITEMS"),
    "list.rs",
    "MAX_LIST_COUNT",
  ),
  pin(
    "outline-source MAX_DEPTH",
    () => readPackageConstant("MAX_DEPTH"),
    "outline.rs",
    "MAX_OUTLINE_LEVEL",
  ),
  pin(
    "alert MAX_ALERT_BUTTONS",
    () => readPackageLiteral("alert.ts", /if \(count > ([^)]+)\)/),
    "alert.rs",
    "MAX_ALERT_BUTTONS",
  ),
  pin(
    "table HOLDING_PRIORITY",
    () => readPackageConstant("HOLDING_PRIORITY"),
    "split.rs",
    "DEFAULT_SPLIT_PRIORITY",
  ),
  // Shipped modules compare against these limits as literals: importing the
  // protocol.ts name instead grew the measured minified bundles (useMenuBar's
  // three by 22 B, scrollToOffset's and the splice cap's by 10 B in a List app,
  // validateTextLines' bound and message by 10 B in the minimal app), so each
  // comparison is pinned.
  pin(
    "host-validate validateTextLines bound",
    () =>
      readPackageLiteral(
        "host-validate.ts",
        /props\.numberOfLines > ([^)]+)\)/,
      ),
    "protocol.rs",
    "MAX_NUMBER_OF_LINES",
  ),
  pin(
    "host-validate validateTextLines message",
    () =>
      readPackageLiteral(
        "host-validate.ts",
        /numberOfLines must be an integer from 1 through (\d+)"/,
      ),
    "protocol.rs",
    "MAX_NUMBER_OF_LINES",
  ),
  pin(
    "menu-bar useMenuBar depth",
    () => readPackageLiteral("menu-bar.ts", /if \(depth > ([^)]+)\)/),
    "menu_bar.rs",
    "MAX_MENU_DEPTH",
  ),
  pin(
    "menu-bar useMenuBar item count",
    () =>
      readPackageLiteral("menu-bar.ts", /menuWalk\(\s*MENU_ROLES,\s*(\d+),/),
    "menu_bar.rs",
    "MAX_MENU_ITEMS",
  ),
  pin(
    "menu-bar useMenuBar menu count",
    () =>
      readPackageLiteral(
        "menu-bar.ts",
        /if \(\(spec\.menus\?\.length \?\? 0\) > ([^)]+)\)/,
      ),
    "menu_bar.rs",
    "MAX_MENUS",
  ),
  pin(
    "list scrollToOffset offset",
    () => readPackageLiteral("list.ts", /offset > ([^)]+)\)/),
    "scroll.rs",
    "MAX_SCROLL_OFFSET",
  ),
  pin(
    "list-diff splice count",
    () =>
      readPackageLiteral("list-diff.ts", /if \(splices\.length > ([^)]+)\)/),
    "list.rs",
    "MAX_LIST_SPLICES",
  ),
  // The Files and FileListing docs state the caps an app plans around.
  pin(
    "files Files doc read cap",
    () => readPackageLiteral("files.ts", /write past (\d+) MiB\./) * 2 ** 20,
    "files.rs",
    "MAX_FILE_READ_BYTES",
  ),
  pin(
    "files Files doc write cap",
    () => readPackageLiteral("files.ts", /write past (\d+) MiB\./) * 2 ** 20,
    "files.rs",
    "MAX_FILE_WRITE_BYTES",
  ),
  pin(
    "files FileListing doc entries",
    () => readPackageLiteral("files.ts", /At most (\d+) regular files/),
    "files.rs",
    "MAX_LIST_ENTRIES",
  ),
];

const PACKAGE_JSON = "packages/dekto/package.json";

const CLI_LINES = "packages/dekto-cli/src/lines.ts";

/**
 * The numbers `dekto dev` compares with a runner's `hello`: what this package's package.json
 * says it needs, and the line protocol of the CLI. They are read as text: this package
 * depends on neither the CLI nor the crates.
 */
const RUNNER_PINS: readonly Pin[] = [
  {
    typescript: `${PACKAGE_JSON} dektoRunner.protocol`,
    value: () => dektoRunner().protocol,
    rust: { file: "crates/dekto-core/src/lib.rs", name: "PROTOCOL_VERSION" },
  },
  {
    typescript: `${PACKAGE_JSON} dektoRunner.hostInterface`,
    value: () => dektoRunner().hostInterface,
    rust: {
      file: "crates/dekto-js/src/lib.rs",
      name: "HOST_INTERFACE_VERSION",
    },
  },
  {
    typescript: `${CLI_LINES} LINE_PROTOCOL`,
    value: () =>
      typescriptConstant(readRepoFile(CLI_LINES), "LINE_PROTOCOL", CLI_LINES),
    rust: { file: "crates/dekto-runner/src/dev.rs", name: "LINE_PROTOCOL" },
  },
  {
    typescript: `${CLI_LINES} REFRESH_LINES`,
    value: () =>
      typescriptConstant(readRepoFile(CLI_LINES), "REFRESH_LINES", CLI_LINES),
    rust: {
      file: "crates/dekto-runner/src/dev/message.rs",
      name: "REFRESH_LINES",
    },
  },
  {
    typescript: `${CLI_LINES} NOTICE_LINES`,
    value: () =>
      typescriptConstant(readRepoFile(CLI_LINES), "NOTICE_LINES", CLI_LINES),
    rust: {
      file: "crates/dekto-runner/src/dev/message.rs",
      name: "NOTICE_LINES",
    },
  },
];

const CLI_UPDATE_LIMITS = "packages/dekto-cli/src/update-limits.ts";

const UPDATES_LIB = "crates/dekto-updates/src/lib.rs";

/** The update package caps `dekto build` and `dekto publish` enforce, read as text. */
const UPDATE_PINS: readonly Pin[] = [
  "MANIFEST_FORMAT",
  "MODULES_MANIFEST_FORMAT",
  "MAX_MANIFEST_BYTES",
  "MAX_FILES",
  "MAX_BUNDLE_BYTES",
  "MAX_ASSET_BYTES",
  "MAX_TOTAL_BYTES",
].map((name) => ({
  typescript: `${CLI_UPDATE_LIMITS} ${name}`,
  value: () =>
    typescriptConstant(
      readRepoFile(CLI_UPDATE_LIMITS),
      name,
      CLI_UPDATE_LIMITS,
    ),
  rust: { file: UPDATES_LIB, name },
}));

const ASSETS_FONTS = "crates/dekto-assets/src/fonts.rs";

/** The font caps `dekto build` refuses and `dekto dev` warns of, read as text. */
const FONT_PINS: readonly Pin[] = [
  { name: "MAX_FONT_FAMILY_BYTES", file: `${CORE}/font_family.rs` },
  { name: "MAX_FONT_FAMILIES", file: `${CORE}/font_family.rs` },
  { name: "MAX_FONT_BYTES", file: ASSETS_FONTS },
  { name: "MAX_FONT_FACES", file: ASSETS_FONTS },
  { name: "MAX_FONT_TOTAL_BYTES", file: ASSETS_FONTS },
].map(({ name, file }) => ({
  typescript: `${CLI_UPDATE_LIMITS} ${name}`,
  value: () =>
    typescriptConstant(
      readRepoFile(CLI_UPDATE_LIMITS),
      name,
      CLI_UPDATE_LIMITS,
    ),
  rust: { file, name },
}));

const CLI_MODULE_LIMITS = "packages/dekto-cli/src/module-limits.ts";

const MODULE_LIMITS = "crates/dekto-module/src/limits.rs";

/**
 * The native module limits `"dekto".native`, an update's requirements and the module types
 * a runner prints obey, as text.
 */
const MODULE_PINS: readonly Pin[] = [
  "MAX_MODULES",
  "MAX_NAME_BYTES",
  "MAX_FUNCTIONS",
  "MAX_VALUE_DEPTH",
  "MAX_PARAMETERS",
  "MAX_EVENTS",
  "MAX_TYPE_NODES",
  "MAX_DEFINITIONS",
  "MAX_SAFE_INTEGER",
].map((name) => ({
  typescript: `${CLI_MODULE_LIMITS} ${name}`,
  value: () =>
    typescriptConstant(
      readRepoFile(CLI_MODULE_LIMITS),
      name,
      CLI_MODULE_LIMITS,
    ),
  rust: { file: MODULE_LIMITS, name },
}));

const CLI_APP_ID = "packages/dekto-cli/src/app-id.ts";

const UPDATES_APP = "crates/dekto-updates/src/app.rs";

/** The app id rule `dekto build` applies and the runner's `--update-app` checks, as text. */
const APP_ID_PINS: readonly Pin[] = [
  {
    typescript: `${CLI_APP_ID} MAX_APP_ID_LENGTH`,
    value: () =>
      typescriptConstant(
        readRepoFile(CLI_APP_ID),
        "MAX_APP_ID_LENGTH",
        CLI_APP_ID,
      ),
    rust: { file: UPDATES_APP, name: "MAX_APP_ID_LENGTH" },
  },
  {
    // A label is a first and a last character around at most this many inner ones.
    typescript: `${CLI_APP_ID} APP_LABEL inner characters + 2`,
    value: () =>
      packageLiteral(
        readRepoFile(CLI_APP_ID),
        /\[a-z0-9-\]\{0,(\d+)\}/,
        CLI_APP_ID,
      ) + 2,
    rust: { file: UPDATES_APP, name: "MAX_APP_LABEL_LENGTH" },
  },
];

const CLI_UPDATE_SOURCE = "packages/dekto-cli/src/update-source.ts";

const CLI_UPDATE_MANIFEST = "packages/dekto-cli/src/update-manifest.ts";

/** What `dekto publish` writes into an update source's `latest.json`, read as text. */
const SOURCE_PINS: readonly Pin[] = [
  {
    typescript: `${CLI_UPDATE_SOURCE} SOURCE_FORMAT`,
    value: () =>
      typescriptConstant(
        readRepoFile(CLI_UPDATE_SOURCE),
        "SOURCE_FORMAT",
        CLI_UPDATE_SOURCE,
      ),
    rust: { file: UPDATES_LIB, name: "SOURCE_FORMAT" },
  },
  {
    // A sequence is a positive integer JavaScript holds exactly; the guard names no constant.
    typescript: `${CLI_UPDATE_MANIFEST} isSequence Number.MAX_SAFE_INTEGER`,
    value: () => {
      expect(readRepoFile(CLI_UPDATE_MANIFEST)).toContain(
        "Number.isSafeInteger(value) && value > 0",
      );
      return Number.MAX_SAFE_INTEGER;
    },
    rust: { file: UPDATES_LIB, name: "MAX_LATEST_SEQUENCE" },
  },
];

const CLI_LAUNCH_SETTINGS = "packages/dekto-cli/src/launch-settings.ts";

const RUNNER_PACKAGED = "crates/dekto-runner/src/packaged.rs";

/** What `dekto package` writes into a packaged app's `launch.json`, read as text. */
const LAUNCH_PINS: readonly Pin[] = [
  "LAUNCH_SETTINGS_FORMAT",
  "MAX_LAUNCH_SETTINGS_BYTES",
].map((name) => ({
  typescript: `${CLI_LAUNCH_SETTINGS} ${name}`,
  value: () =>
    typescriptConstant(
      readRepoFile(CLI_LAUNCH_SETTINGS),
      name,
      CLI_LAUNCH_SETTINGS,
    ),
  rust: { file: RUNNER_PACKAGED, name },
}));

const CLI_MACOS_BUNDLE = "packages/dekto-cli/src/macos-bundle.ts";

/** The bound on an app's name `dekto package` applies and the runner checks `name` by. */
const APP_NAME_PINS: readonly Pin[] = [
  {
    typescript: `${CLI_MACOS_BUNDLE} MAX_APP_NAME_BYTES`,
    value: () =>
      typescriptConstant(
        readRepoFile(CLI_MACOS_BUNDLE),
        "MAX_APP_NAME_BYTES",
        CLI_MACOS_BUNDLE,
      ),
    rust: { file: RUNNER_PACKAGED, name: "MAX_APP_NAME_BYTES" },
  },
];

const CLI_CONFIG = "packages/dekto-cli/src/config.ts";

const GPUI_TRANSPORT = "crates/dekto-gpui/src/transport.rs";

/**
 * The window size the runner opens with when the app states none, which `dekto dev` and
 * `dekto package` check a minimum size against, read as text.
 */
const WINDOW_PINS: readonly Pin[] = [
  "DEFAULT_WINDOW_WIDTH",
  "DEFAULT_WINDOW_HEIGHT",
].map((name) => ({
  typescript: `${CLI_CONFIG} ${name}`,
  value: () => typescriptConstant(readRepoFile(CLI_CONFIG), name, CLI_CONFIG),
  rust: { file: GPUI_TRANSPORT, name },
}));

function dektoRunner(): { protocol: number; hostInterface: number } {
  return JSON.parse(readRepoFile(PACKAGE_JSON)).dektoRunner;
}

describe("TypeScript wire limits equal the Rust constants they mirror", () => {
  test("every protocol.ts MAX_* export has a pin, and every pin names an export", () => {
    const exported = Object.keys(protocol).filter(
      (name) =>
        name.startsWith("MAX_") ||
        name.startsWith("MIN_") ||
        name === "PROTOCOL_VERSION",
    );
    const pinned = [
      ...PROTOCOL_PINS.map(({ typescript }) => typescript),
      ...DERIVED_PROTOCOL_PINS,
    ];
    expect([...pinned].sort()).toEqual([...exported].sort());
    expect(new Set(pinned).size).toBe(pinned.length);
  });

  test(`MAX_WINDOW_ROOT = MAX_WINDOW_ROOT (${CORE}/window.rs), declared as FIRST_NODE_ID - 1`, () => {
    expect(readRepoFile(`${CORE}/window.rs`)).toMatch(
      /^pub const MAX_WINDOW_ROOT: u64 = FIRST_NODE_ID - 1;$/m,
    );
    expect(protocol.MAX_WINDOW_ROOT + 1).toEqual(
      readRustConstant(`${CORE}/lib.rs`, "FIRST_NODE_ID"),
    );
  });

  test("every constant of the CLI's update limits has a pin", () => {
    const declared = [
      ...readRepoFile(CLI_UPDATE_LIMITS).matchAll(/^export const (\w+)/gm),
    ].map(([, name]) => `${CLI_UPDATE_LIMITS} ${name}`);
    expect(
      [...UPDATE_PINS, ...FONT_PINS].map(({ typescript }) => typescript).sort(),
    ).toEqual(declared.sort());
  });

  test("every constant of the CLI's module limits has a pin", () => {
    const declared = [
      ...readRepoFile(CLI_MODULE_LIMITS).matchAll(/^export const (\w+)/gm),
    ].map(([, name]) => `${CLI_MODULE_LIMITS} ${name}`);
    expect(MODULE_PINS.map(({ typescript }) => typescript).sort()).toEqual(
      declared.sort(),
    );
  });

  test("every numeric constant of the CLI's launch settings has a pin", () => {
    const declared = [
      ...readRepoFile(CLI_LAUNCH_SETTINGS).matchAll(
        /^export const (\w+) = \d/gm,
      ),
    ].map(([, name]) => `${CLI_LAUNCH_SETTINGS} ${name}`);
    expect(LAUNCH_PINS.map(({ typescript }) => typescript).sort()).toEqual(
      declared.sort(),
    );
  });

  // A loop rather than test.each: `$label` interpolation truncates long names.
  for (const { typescript, value, rust } of [
    ...PROTOCOL_PINS,
    ...PACKAGE_PINS,
    ...RUNNER_PINS,
    ...UPDATE_PINS,
    ...FONT_PINS,
    ...MODULE_PINS,
    ...APP_ID_PINS,
    ...SOURCE_PINS,
    ...LAUNCH_PINS,
    ...APP_NAME_PINS,
    ...WINDOW_PINS,
  ])
    test(`${typescript} = ${rust.name} (${rust.file})`, () => {
      expect(value()).toEqual(readRustConstant(rust.file, rust.name));
    });

  test(`${CLI_LAUNCH_SETTINGS} LAUNCH_SETTINGS_FILE = LAUNCH_SETTINGS_FILE (${RUNNER_PACKAGED})`, () => {
    expect(
      stringConstant(
        readRepoFile(CLI_LAUNCH_SETTINGS),
        "LAUNCH_SETTINGS_FILE",
        CLI_LAUNCH_SETTINGS,
        "typescript",
      ),
    ).toBe(
      stringConstant(
        readRepoFile(RUNNER_PACKAGED),
        "LAUNCH_SETTINGS_FILE",
        RUNNER_PACKAGED,
        "rust",
      ),
    );
  });

  test(`${CLI_UPDATE_SOURCE} LATEST_FILE = LATEST_FILE (${UPDATES_LIB})`, () => {
    expect(
      stringConstant(
        readRepoFile(CLI_UPDATE_SOURCE),
        "LATEST_FILE",
        CLI_UPDATE_SOURCE,
        "typescript",
      ),
    ).toBe(
      stringConstant(
        readRepoFile(UPDATES_LIB),
        "LATEST_FILE",
        UPDATES_LIB,
        "rust",
      ),
    );
  });
});

// Defaults and bounds that live in parameters, guards or comparisons rather than in
// named constants are pinned through what the code does with the Rust value.
const source = `import React from 'react';
import {createRoot, Slider, SplitView, Stepper, Text} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
globalThis.api = {
  slider() { root.render(h(Slider)) },
  stepper() { root.render(h(Stepper)) },
  split(props, pane) {
    root.render(h(SplitView, props, h(SplitView.Pane, {id: 'a', ...pane}, h(Text, null, 'a'))));
  },
  declared(split) { root.render(h('View', {split})) },
  declaredPane(splitPane) {
    root.render(h('View', {split: {}}, h('View', {splitPane, splitPaneHandle: {id: 'a', collapsed: false, binding: null}})));
  },
  focusGroup(focusGroup) { root.render(h('View', {focusGroup})) },
};`;

const script = await compile(source);

type Props = Record<string, unknown>;

interface Api {
  slider(): void;
  stepper(): void;
  split(props: Props, pane: Props): void;
  declared(split: Props): void;
  declaredPane(splitPane: Props): void;
  focusGroup(focusGroup: Props): void;
}

function realm() {
  const realm = createRealm(script, {
    caught: "errors",
    environmentService: true,
    settle: true,
  });
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    errors: realm.errors,
    run(call: (api: Api) => void) {
      call(api);
      realm.drain();
    },
  };
}

/** The payloads of the nodes a batch creates with kind `kind`. */
function createdKinds(batch: Batch | undefined, kind: string): Props[] {
  return (batch?.ops ?? []).flatMap((op) => {
    const payload =
      op.op === "create" ? (op.kind as Record<string, unknown>)[kind] : null;
    return typeof payload === "object" && payload !== null
      ? [payload as Props]
      : [];
  });
}

/** The one payload under `kind` that declares `field`, or the one `kind` node. */
function created(batch: Batch | undefined, kind: string, field?: string) {
  const matches = createdKinds(batch, kind).filter(
    (props) => field === undefined || field in props,
  );
  expect(matches).toHaveLength(1);
  const [match] = matches;
  if (match === undefined) throw new Error(`no created ${kind}`);
  return field === undefined ? match : (match[field] as Props);
}

const rustNumber = (name: string, file = "split.rs") => {
  const value = readRustConstant(`${CORE}/${file}`, name);
  if (typeof value !== "number") throw new Error(`${name} is not a number`);
  return value;
};

/** The Rust split divider default as `[r, g, b, a]`, and the colour one alpha step off. */
function rustDividerColor() {
  const color = readRustConstant(`${CORE}/split.rs`, "DEFAULT_DIVIDER_COLOR");
  if (typeof color === "number") throw new Error("expected a Color literal");
  const { r, g, b, a } = color;
  if (r === undefined || g === undefined || b === undefined || a === undefined)
    throw new Error("Color literal lacks a channel");
  return { channels: [r, g, b, a], shifted: [r, g, b, a + 1] };
}

const hex = (channels: readonly number[]) =>
  `#${channels.map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;

describe("TypeScript wire defaults equal the Rust defaults they mirror", () => {
  for (const { component, type, file } of [
    { component: "slider", type: "SliderProps", file: "slider.rs" },
    { component: "stepper", type: "StepperProps", file: "stepper.rs" },
  ] as const)
    test(`a ${component} without props sends Rust's ${type}::default() range`, () => {
      const runtime = realm();
      runtime.run((api) => api[component]());
      expect(runtime.errors).toEqual([]);
      const declared = created(runtime.batches[0], component);
      for (const field of ["min", "max", "step"])
        expect({ field, value: declared[field] }).toEqual({
          field,
          value: readRustDefault(`${CORE}/${file}`, type, field),
        });
    });

  test("the shadow tree reads an absent slider or stepper range as Rust's default", () => {
    const slider = (field: string) =>
      readRustDefault(`${CORE}/slider.rs`, "SliderProps", field);
    const stepper = (field: string) =>
      readRustDefault(`${CORE}/stepper.rs`, "StepperProps", field);
    // Out-of-range requests clamp to the default bounds; with the default step a
    // slider value between them is kept as is (step 0 is continuous).
    expect(slider("step")).toBe(0);
    const inside = (slider("min") + slider("max")) / 3;
    expect([
      snapSlider({}, -1e9),
      snapSlider({}, 1e9),
      snapSlider({}, inside),
    ]).toEqual([slider("min"), slider("max"), inside]);
    expect([clampStepper({}, -1e9), clampStepper({}, 1e9)]).toEqual([
      stepper("min"),
      stepper("max"),
    ]);
  });

  test("a SplitView in the light scheme omits Rust's split defaults", () => {
    const { channels, shifted } = rustDividerColor();
    const thickness = rustNumber("SplitThickness::DEFAULT");
    const splits = [
      {},
      { dividerColor: hex(channels), dividerThickness: thickness },
      { dividerColor: hex(shifted), dividerThickness: thickness + 1 },
    ].map((props) => {
      const runtime = realm();
      runtime.run((api) => api.split(props, {}));
      expect(runtime.errors).toEqual([]);
      return created(runtime.batches[0], "view", "split");
    });
    expect(splits).toEqual([
      {},
      {},
      { divider_color: shifted, thickness: thickness + 1 },
    ]);
  });

  test("an absent split field compares equal to its Rust default", () => {
    const { channels, shifted } = rustDividerColor();
    const thickness = rustNumber("SplitThickness::DEFAULT");
    for (const [same, different] of [
      [{ divider_color: channels }, { divider_color: shifted }],
      [{ thickness }, { thickness: thickness + 1 }],
    ]) {
      const runtime = realm();
      runtime.run((api) => api.declared({}));
      runtime.run((api) => api.declared({ ...same }));
      expect(runtime.batches).toHaveLength(1);
      runtime.run((api) => api.declared({ ...different }));
      expect(runtime.batches).toHaveLength(2);
    }
  });

  test("an absent split_pane priority compares equal to Rust's DEFAULT_SPLIT_PRIORITY", () => {
    const priority = rustNumber("DEFAULT_SPLIT_PRIORITY");
    const runtime = realm();
    runtime.run((api) => api.declaredPane({}));
    runtime.run((api) => api.declaredPane({ priority }));
    expect(runtime.errors).toEqual([]);
    expect(runtime.batches).toHaveLength(1);
    runtime.run((api) => api.declaredPane({ priority: priority + 1 }));
    expect(runtime.batches).toHaveLength(2);
  });

  test("a pane at Rust's DEFAULT_SPLIT_PRIORITY omits priority; the bounds are Rust's", () => {
    const minimum = rustNumber("MIN_SPLIT_PRIORITY");
    const maximum = rustNumber("MAX_SPLIT_PRIORITY");
    const priorities = [
      rustNumber("DEFAULT_SPLIT_PRIORITY"),
      minimum,
      maximum,
    ].map((holdingPriority) => {
      const runtime = realm();
      runtime.run((api) => api.split({}, { holdingPriority }));
      expect(runtime.errors).toEqual([]);
      return created(runtime.batches[0], "view", "split_pane").priority;
    });
    expect(priorities).toEqual([undefined, minimum, maximum]);
    for (const holdingPriority of [minimum - 1, maximum + 1]) {
      const runtime = realm();
      runtime.run((api) => api.split({}, { holdingPriority }));
      expect(runtime.batches).toHaveLength(0);
      expect(runtime.errors.flat().join(" ")).toContain(
        "SplitView holdingPriority must be an integer",
      );
    }
  });

  test("focusGroup columns accepts Rust's MAX_FOCUS_GROUP_COLUMNS and no more", () => {
    const maximum = rustNumber(
      "MAX_FOCUS_GROUP_COLUMNS",
      "protocol/focus_group.rs",
    );
    const accepted = realm();
    accepted.run((api) => api.focusGroup({ columns: maximum }));
    expect(accepted.errors).toEqual([]);
    expect(created(accepted.batches[0], "view", "focus_group").columns).toBe(
      maximum,
    );
    const rejected = realm();
    rejected.run((api) => api.focusGroup({ columns: maximum + 1 }));
    expect(rejected.batches).toHaveLength(0);
    expect(rejected.errors.flat().join(" ")).toContain(
      "Invalid focusGroup declaration",
    );
  });
});

describe("the constant reader evaluates a whitelisted grammar and fails by name", () => {
  test.each([
    ["1 << 24", 16_777_216],
    ["256 * 1024", 262_144],
    ["1_048_576", 1_048_576],
    ["u32::MAX", 4_294_967_295],
    ["i32::MIN", -2_147_483_648],
    ["9_007_199_254_740_991.0", Number.MAX_SAFE_INTEGER],
    ["64.0_f64", 64],
    ["-719_162", -719_162],
    ["0x10 + 0b11", 19],
    ["7 / 2", 3],
    ["7.0 / 2.0", 3.5],
    ["(1 + 2) * 3 - 4 % 3", 8],
    ["1 << 4 + 1", 32],
    ["10 >> 1", 5],
    ["(8 * 1024 * 1024usize).div_ceil(3) * 4", 11_184_812],
    ['"data:image/jpeg;base64,".len() + 1', 24],
    ['"é".len()', 2],
    ["255 as u32 as f64", 255],
    ["/* why */ 4096 // cap\n", 4096],
  ])("%j = %d", (expression, expected) => {
    expect(
      rustConstant(`pub const X: usize =\n    ${expression};\n`, "X", "test"),
    ).toBe(expected);
  });

  test("struct literals evaluate to their numeric fields", () => {
    const source = `impl SliderProps {
    /// Doc.
    pub const DEFAULT_FILL_COLOR: crate::Color = crate::Color {
        r: 0,
        g: 122,
        b: 255,
        a: 255,
    };
}`;
    expect(rustConstant(source, "DEFAULT_FILL_COLOR", "test")).toEqual({
      r: 0,
      g: 122,
      b: 255,
      a: 255,
    });
  });

  test("impl Default fields evaluate; the impl and the field must be unique", () => {
    const source = `impl Default for StepperProps {
    fn default() -> Self {
        Self {
            min: 0.0,
            max: 59.0,
            step: 1.0,
        }
    }
}

impl Default for Other {
    fn default() -> Self {
        Self { max: 9.0 }
    }
}`;
    expect(rustDefaultField(source, "StepperProps", "max", "t")).toBe(59);
    expect(() =>
      rustDefaultField(source, "StepperProps", "wraps", "t"),
    ).toThrow(
      "expected one `wraps:` in `impl Default for StepperProps` in t, found 0",
    );
    expect(() => rustDefaultField(source, "Missing", "max", "t")).toThrow(
      "expected one `impl Default for Missing` in t, found 0",
    );
  });

  test("TypeScript declarations allow `**` and `.length`, not Rust forms", () => {
    expect(typescriptConstant("const X = 2 ** 24;", "X", "t")).toBe(16_777_216);
    expect(typescriptConstant("export const X = 7 / 2;", "X", "t")).toBe(3.5);
    expect(
      typescriptConstant('const X: number = "data:".length + 1;', "X", "t"),
    ).toBe(6);
    expect(() => typescriptConstant("const X = 4usize;", "X", "t")).toThrow(
      "X in t: type suffix in 4usize",
    );
    expect(() => rustConstant("const X: u32 = 2 ** 4;", "X", "t")).toThrow(
      "X in t: unexpected `*`",
    );
  });

  test.each([
    ["const Y: usize = 1;", "expected one Rust declaration of X in t, found 0"],
    [
      "const X: usize = 1;\nconst X: usize = 2;",
      "expected one Rust declaration of X in t, found 2",
    ],
    [
      "/// const X: usize = 1;",
      "expected one Rust declaration of X in t, found 0",
    ],
    [
      "const X: usize = 2 * MAX_NODES;",
      "X in t: references `MAX_NODES`; only literal expressions are supported",
    ],
    [
      "const X: usize = Duration::from_millis(100);",
      "X in t: references `Duration::from_millis`; only literal expressions are supported",
    ],
    ["const X: u64 = u64::MAX;", "X in t: u64::MAX is not a safe integer"],
    [
      "const X: u64 = 9_007_199_254_740_992;",
      "X in t: literal 9_007_199_254_740_992 is outside exact arithmetic",
    ],
    [
      "const X: u64 = 1 << 53;",
      "X in t: 9007199254740992 is outside exact arithmetic",
    ],
    ["const X: u32 = 1 / 0;", "X in t: division by zero"],
    ["const X: u32 = 1 + 2 3;", "X in t: expected `;`, found number 3"],
    ["const X: u32 = 300 as u8;", "X in t: `as u8` would change 300"],
    ["const X: u8 = -1 as u8;", "X in t: `as u8` would change -1"],
    ["const X: u32 = 1.5 << 2;", "X in t: `<<` on a float"],
    ['const X: &str = "a";', "X in t: evaluates to a string"],
    ['const X: &str = "\\n".len();', "X in t: escapes in string literals"],
    ["const X: u32 = 1", "X in t: unexpected end of source"],
    ["const X: u32 = 1 + #;", 'X in t: unsupported character "#"'],
  ])("%j fails: %s", (source, message) => {
    expect(() => rustConstant(source, "X", "t")).toThrow(message);
  });

  const site = /if \(depth > ([^)]+)\)/;

  test("a literal site evaluates the expression its one match captures", () => {
    expect(packageLiteral("if (depth > 2 ** 2) x();", site, "t")).toBe(4);
    expect(() => packageLiteral("depth > 4", /depth > \d/, "t")).toThrow(
      "/depth > \\d/ captures no expression",
    );
  });

  test.each([
    ["if (level > 4) x();", `expected one match of ${site} in t, found 0`],
    [
      "if (depth > 4) x(); if (depth > 4) y();",
      `expected one match of ${site} in t, found 2`,
    ],
    [
      "if (depth > MAX_MENU_DEPTH) x();",
      `${site} in t: references \`MAX_MENU_DEPTH\`; only literal expressions are supported`,
    ],
    ['if (depth > "4") x();', `${site} in t: evaluates to a string`],
    ["if (depth > 4 4) x();", `${site} in t: expected \`;\`, found number 4`],
  ])("literal site %j fails: %s", (source, message) => {
    expect(() => packageLiteral(source, site, "t")).toThrow(message);
  });

  test("a string constant is one literal in either language", () => {
    expect(
      stringConstant('pub const X: &str = "latest.json";', "X", "t", "rust"),
    ).toBe("latest.json");
    expect(
      stringConstant('export const X = "latest.json";', "X", "t", "typescript"),
    ).toBe("latest.json");
    for (const [source, message] of [
      ['const X: &str = "a".len();', "X in t: evaluates to a number"],
      ["const X: u32 = 1;", "X in t: evaluates to a number"],
      ['const X: &str = "a\\n";', "X in t: escapes in string literals"],
      ['const X: &str = "a" "b";', "X in t: expected `;`"],
      [
        'const Y: &str = "a";',
        "expected one Rust declaration of X in t, found 0",
      ],
    ] as const)
      expect(() => stringConstant(source, "X", "t", "rust")).toThrow(message);
  });

  test("a module-private TypeScript constant must be declared exactly once", () => {
    expect(() => readPackageConstant("NO_SUCH_CONSTANT")).toThrow(
      "expected one TypeScript declaration of NO_SUCH_CONSTANT in packages/dekto/src, found 0",
    );
  });
});

const CLI_UPDATE_KEYS = "packages/dekto-cli/src/update-keys.ts";

// The cap on `manifest.sig` that `dekto package --embed` reads a signature within.
test(`${CLI_UPDATE_KEYS} MAX_SIGNATURE_BYTES = MAX_SIGNATURE_FILE_BYTES (${UPDATES_LIB})`, () => {
  expect(
    typescriptConstant(
      readRepoFile(CLI_UPDATE_KEYS),
      "MAX_SIGNATURE_BYTES",
      CLI_UPDATE_KEYS,
    ),
  ).toEqual(readRustConstant(UPDATES_LIB, "MAX_SIGNATURE_FILE_BYTES"));
});
