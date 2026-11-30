// What a macOS `.app` asks of the names and numbers it is made from. The runner checks the
// name again when it reads it from launch.json (`app_name_rule` in
// crates/tansy-runner/src/packaged.rs, all of the rule but the decomposed length), and
// macOS reads the versions from Info.plist.

/** `tansy package` cannot make the app; the message says why and what to do. */
export class PackageError extends Error {
  override readonly name = "PackageError";
}

/**
 * The most UTF-8 bytes an app's name may have. Equals the runner's `MAX_APP_NAME_BYTES`
 * (pinned by packages/tansy/src/rust-constants.test.ts).
 */
export const MAX_APP_NAME_BYTES = 128;

/** What an app's name may be, for messages. */
export const APP_NAME_RULE = `1 to ${MAX_APP_NAME_BYTES} UTF-8 bytes, also decomposed (NFD), without "/", ":" or control characters, not starting with "." and without leading or trailing spaces`;

/**
 * The file name of the app's executable, `Contents/MacOS/<Name>`, and its
 * `CFBundleExecutable`: `name` decomposed (Unicode NFD). `codesign --verify --strict`
 * refuses an app whose executable's file name holds a precomposed character, such as "é"
 * (U+00E9) or a Hangul syllable, and verifies the same app with that name decomposed
 * (seen on macOS 26). The `.app` directory, `CFBundleName` and `CFBundleDisplayName` verify
 * in either form, so they keep the name as written.
 */
export function executableName(name: string): string {
  return name.normalize("NFD");
}

/**
 * Why `name` cannot name an app (its `.app` directory, its executable, decomposed by
 * {@link executableName}, and its `CFBundleName`), or `null` if it can. Besides
 * {@link APP_NAME_RULE}, the name must be
 * well-formed Unicode and hold no U+FFFE or U+FFFF, the characters XML 1.0 forbids that
 * the rule does not already exclude, because Info.plist is XML.
 */
export function appNameProblem(name: string): string | null {
  const bytes = Buffer.byteLength(name, "utf8");
  if (bytes === 0) return "is empty";
  if (bytes > MAX_APP_NAME_BYTES)
    return `is ${bytes} UTF-8 bytes, more than ${MAX_APP_NAME_BYTES}`;
  if (!name.isWellFormed()) return "is not well-formed Unicode";
  // Both forms are written to disk: the `.app` directory as written, the executable
  // decomposed, which can take more bytes ("é" 2, decomposed 3) or fewer.
  const decomposed = Buffer.byteLength(executableName(name), "utf8");
  if (decomposed > MAX_APP_NAME_BYTES)
    return `is ${decomposed} UTF-8 bytes decomposed (NFD), as its executable is named, more than ${MAX_APP_NAME_BYTES}`;
  if (/[/:]/.test(name)) return 'holds "/" or ":"';
  if (/\p{Cc}/u.test(name)) return "holds a control character";
  if (/[\uFFFE\uFFFF]/.test(name)) return "holds U+FFFE or U+FFFF";
  if (name.startsWith(".")) return 'starts with "."';
  if (/^\s|\s$/u.test(name)) return "starts or ends with a space";
  return null;
}

/** What an app's version may be, for messages. */
export const VERSION_RULE =
  "one to three dot-separated whole numbers without leading zeros, such as 1.2.0";

/**
 * Whether `version` can be a `CFBundleShortVersionString` or `CFBundleVersion`: one to
 * three dot-separated non-negative integers, so `1.0.0-beta.1` is refused.
 */
export function isBundleVersion(version: string): boolean {
  return /^(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){0,2}$/.test(version);
}
