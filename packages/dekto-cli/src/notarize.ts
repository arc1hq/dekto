import {
  mkdirSync,
  mkdtempSync,
  realpathSync,
  renameSync,
  rmSync,
} from "node:fs";
import { basename, dirname, join } from "node:path";
import { isObject } from "./config.js";
import { lstatOrNull, programFailure } from "./fs-errors.js";
import type { ToolStep } from "./icon.js";
import { LAUNCH_SETTINGS_FILE } from "./launch-settings.js";
import { PackageError } from "./macos-bundle.js";
import {
  MAX_ZIP_DIRECTORY_BYTES,
  onDisk,
  type Rename,
  type Run,
  type RunOutput,
  runStep,
  zip,
  zipMarker,
} from "./package.js";
import {
  authorityStep,
  DEVELOPER_ID_PREFIX,
  hasHardenedRuntime,
  isSignedAdHoc,
  signingAuthority,
} from "./signing.js";
import { printableLine } from "./terminal.js";
import { zipHasEntry } from "./zip-entries.js";

// `dekto notarize`: sends an app `dekto package --sign` wrote to Apple's notary service
// with `xcrun notarytool`, and staples the ticket to it with `xcrun stapler`. The
// developer's credentials stay in the keychain profile notarytool reads; dekto only passes
// the profile's name. The shapes of notarytool's JSON are from Apple's documentation and
// memory, not from a run.

/** The status notarytool gives a submission Apple notarized. */
export const ACCEPTED = "Accepted";

/** The most issues of a refused submission the error lists; the log has them all. */
export const MAX_LISTED_ISSUES = 10;

/** What `dekto notarize` needs to know and to do. */
export interface NotarizeRequest {
  /** The `<Name>.app` to notarize, absolute. */
  readonly app: string;
  /** The name of a keychain profile `xcrun notarytool store-credentials` made. */
  readonly profile: string;
  /** `--zip`: also write `<Name>.zip` of the stapled app beside it. */
  readonly zip?: boolean;
  /** `process.platform`. */
  readonly platform: string;
  readonly run: Run;
  /** Runs `codesign -dvv`, whose answer is on stderr. */
  readonly runOutput: RunOutput;
  /** Told what is happening before the upload, which waits for Apple's answer. */
  readonly report: (text: string) => void;
  readonly rename?: Rename;
}

/** An app Apple notarized, with its ticket stapled to it. */
export interface Notarized {
  /** The `<Name>.app`, every symlink resolved. */
  readonly app: string;
  readonly name: string;
  /** The submission's id, as notarytool gave it; `null` if it gave none of its shape. */
  readonly id: string | null;
  /** With `--zip`, `<Name>.zip` beside the app. */
  readonly zip?: string;
}

/**
 * Notarizes the app and staples its ticket. Before anything is uploaded it refuses: another
 * platform than macOS; a path that is not a `.app` directory with the marker
 * `Contents/Resources/dekto/launch.json`; with `--zip`, an existing `<Name>.zip` beside
 * it that is not a zip with the entry `<Name>.app/Contents/Resources/dekto/launch.json`;
 * and an app whose signature `codesign --verify --strict` refuses, is ad hoc, is not by a
 * Developer ID Application certificate or lacks the hardened runtime. Then ditto zips the
 * app into a fresh directory beside it, `notarytool submit --wait` uploads the zip and
 * waits, and only a submission with status {@link ACCEPTED} is stapled and validated; for
 * another status the submission's log is fetched and its first issues are in the error.
 * With `--zip` the stapled app is zipped again and moved over `<Name>.zip`. The directory
 * is removed on every path.
 */
export function notarizeApp(request: NotarizeRequest): Notarized {
  const { profile, run, rename = renameSync } = request;
  if (request.platform !== "darwin")
    throw new PackageError(
      `dekto notarize runs macOS's notarytool and stapler, so it runs on macOS only, not ${request.platform}`,
    );
  const app = packagedApp(request.app);
  const name = basename(app).slice(0, -".app".length);
  const subject = basename(app);
  const zipTarget =
    request.zip === true ? join(dirname(app), `${name}.zip`) : undefined;
  if (zipTarget !== undefined)
    onDisk(`reading ${zipTarget}`, () => checkExistingZip(zipTarget, name));
  checkSignature(request, app, subject);
  const staging = onDisk(`making a staging directory in ${dirname(app)}`, () =>
    mkdtempSync(join(dirname(app), ".notarize-")),
  );
  try {
    const upload = join(staging, `${name}.zip`);
    zip(run, app, upload, name);
    request.report(
      `Uploading ${subject} to Apple's notary service and waiting for its answer; this can take minutes.`,
    );
    const id = submit(run, upload, profile, subject);
    for (const step of stapleSteps(app, subject)) runStep(run, step);
    if (zipTarget === undefined) return { app, name, id };
    const stapled = join(staging, "stapled");
    onDisk(`making ${stapled}`, () => mkdirSync(stapled));
    const stagedZip = join(stapled, `${name}.zip`);
    zip(run, app, stagedZip, name);
    onDisk(`moving the new zip to ${zipTarget}`, () =>
      rename(stagedZip, zipTarget),
    );
    return { app, name, id, zip: zipTarget };
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

/** How to sign an app so it can be notarized, for messages. */
const SIGN_IT = `sign it with dekto package --sign "${DEVELOPER_ID_PREFIX}…", a Developer ID Application identity security find-identity -v -p codesigning lists`;

/**
 * `path` with every symlink resolved, refused unless it is a `.app` directory that holds
 * the marker `Contents/Resources/dekto/launch.json`.
 */
function packagedApp(path: string): string {
  const marker = join("Contents", "Resources", "dekto", LAUNCH_SETTINGS_FILE);
  const refused = new PackageError(
    `${path} is not an app dekto package wrote (a <Name>.app directory with ${marker}); pass the <Name>.app dekto package --sign wrote`,
  );
  const app = onDisk(`resolving ${path}`, () => {
    try {
      return realpathSync(path);
    } catch {
      throw refused;
    }
  });
  const stats = onDisk(`reading ${app}`, () => lstatOrNull(app));
  const markerStats = onDisk(`reading ${app}`, () =>
    lstatOrNull(join(app, marker)),
  );
  if (
    !app.endsWith(".app") ||
    basename(app) === ".app" ||
    stats?.isDirectory() !== true ||
    markerStats?.isFile() !== true
  )
    throw refused;
  return app;
}

/**
 * Refuses an existing `target` unless it is a regular file and a zip with the entry
 * {@link zipMarker}, as `dekto package --zip` and this command write.
 */
function checkExistingZip(target: string, name: string): void {
  const stats = lstatOrNull(target);
  if (stats === null) return;
  if (
    !stats.isFile() ||
    !zipHasEntry(target, zipMarker(name), MAX_ZIP_DIRECTORY_BYTES)
  )
    throw new PackageError(
      `${target} exists, but dekto did not write it (it is not a zip with ${zipMarker(name)}); remove it yourself, or notarize without --zip`,
    );
}

/**
 * Refuses an app Apple would not notarize: its signature must verify, and
 * `codesign -dvv` must describe one that is not ad hoc, is by a Developer ID Application
 * certificate and has the hardened runtime.
 */
function checkSignature(
  { run, runOutput }: NotarizeRequest,
  app: string,
  subject: string,
): void {
  try {
    run("codesign", ["--verify", "--strict", app]);
  } catch (error) {
    throw new PackageError(
      `${subject} is not signed, or its signature does not verify (codesign --verify --strict: ${programFailure(error)}); ${SIGN_IT}`,
    );
  }
  const { program, args, flags } = authorityStep(app, subject);
  let description: string;
  try {
    description = runOutput(program, args).stderr;
  } catch (error) {
    throw new PackageError(
      `${program} ${flags} failed for ${subject}: ${programFailure(error)}`,
    );
  }
  if (isSignedAdHoc(description))
    throw new PackageError(
      `${subject} is signed ad hoc, which Apple does not notarize; ${SIGN_IT}`,
    );
  const authority = signingAuthority(description);
  if (authority === null || !authority.startsWith(DEVELOPER_ID_PREFIX))
    throw new PackageError(
      `${subject} is signed ${authority === null ? "without a certificate" : `by ${JSON.stringify(authority)}`}, not by a Developer ID Application identity, which Apple needs to notarize it; ${SIGN_IT}`,
    );
  if (!hasHardenedRuntime(description))
    throw new PackageError(
      `${subject} is signed without the hardened runtime (codesign -dvv shows no runtime flag), which Apple needs to notarize it; ${SIGN_IT}`,
    );
}

/** The runs that staple the ticket to `app` and check it is there. */
function stapleSteps(app: string, subject: string): ToolStep[] {
  return ["staple", "validate"].map((verb) => ({
    program: "xcrun",
    args: ["stapler", verb, app],
    flags: `stapler ${verb}`,
    subject,
  }));
}

/** What `notarytool submit --output-format json` said about one submission. */
interface Submission {
  /** `null` when it gave none of the shape {@link SUBMISSION_ID}. */
  readonly id: string | null;
  readonly status: string;
}

/**
 * The shape of a submission id this command passes back to notarytool: Apple's are
 * UUIDs, and a leading letter or digit keeps one from reading as an option.
 */
const SUBMISSION_ID = /^[0-9A-Za-z][0-9A-Za-z-]{0,63}$/;

/** The submission notarytool's stdout states, or `null` if it is not one as JSON. */
function submission(output: string): Submission | null {
  let value: unknown;
  try {
    value = JSON.parse(output);
  } catch {
    return null;
  }
  if (!isObject(value) || typeof value.status !== "string") return null;
  const { id } = value;
  return {
    id: typeof id === "string" && SUBMISSION_ID.test(id) ? id : null,
    status: value.status,
  };
}

/**
 * Uploads `upload` and waits for Apple's answer; returns the submission's id, if it has
 * one, when its status is {@link ACCEPTED}, and otherwise throws with its status and the
 * first issues of its log.
 */
function submit(
  run: Run,
  upload: string,
  profile: string,
  subject: string,
): string | null {
  let output: string;
  try {
    output = run("xcrun", [
      "notarytool",
      "submit",
      upload,
      "--keychain-profile",
      profile,
      "--wait",
      "--output-format",
      "json",
    ]);
  } catch (error) {
    // A refused submission may come with a non-zero exit and its JSON on stdout.
    const answered =
      error instanceof Error && "stdout" in error
        ? submission(`${error.stdout}`)
        : null;
    if (answered === null || answered.status === ACCEPTED)
      throw new PackageError(
        `xcrun notarytool submit failed for ${subject}, so nothing was stapled: ${programFailure(error)}`,
      );
    throw refusedSubmission(run, answered, profile, subject);
  }
  const answered = submission(output);
  if (answered === null)
    throw new PackageError(
      `xcrun notarytool submit gave no submission status as JSON for ${subject}, so nothing was stapled; xcrun notarytool history --keychain-profile ${profile} lists your submissions`,
    );
  if (answered.status !== ACCEPTED)
    throw refusedSubmission(run, answered, profile, subject);
  return answered.id;
}

/** The error for a submission Apple did not accept, with the first issues of its log. */
function refusedSubmission(
  run: Run,
  { id, status }: Submission,
  profile: string,
  subject: string,
): PackageError {
  const refused = `Apple did not notarize ${subject}: notarytool gave the status ${JSON.stringify(printableLine(status))}`;
  if (id === null)
    return new PackageError(
      `${refused} and no submission id, so nothing was stapled; xcrun notarytool history --keychain-profile ${profile} lists your submissions`,
    );
  const fetch = `xcrun notarytool log ${id} --keychain-profile ${profile}`;
  let issues: string[] | null;
  try {
    issues = logIssues(
      run("xcrun", ["notarytool", "log", id, "--keychain-profile", profile]),
    );
  } catch (error) {
    return new PackageError(
      `${refused} for submission ${id}, so nothing was stapled; its log could not be fetched (${programFailure(error)}): ${fetch} shows it`,
    );
  }
  if (issues === null)
    return new PackageError(
      `${refused} for submission ${id}, so nothing was stapled; its log is not JSON: ${fetch} shows it`,
    );
  const listed = issues.slice(0, MAX_LISTED_ISSUES);
  const more = issues.length - listed.length;
  return new PackageError(
    [
      `${refused} for submission ${id}, so nothing was stapled. Its log lists ${issues.length} issue${issues.length === 1 ? "" : "s"}${issues.length === 0 ? "" : ":"}`,
      ...listed.map((issue) => `  ${issue}`),
      ...(more > 0 ? [`  and ${more} more`] : []),
      `${fetch} shows the whole log.`,
    ].join("\n"),
  );
}

/**
 * The issues of a notarization log, each `<path>: <message>` on one line, or `null` if
 * the log is not a JSON object. An absent or `null` `issues` lists none.
 */
function logIssues(output: string): string[] | null {
  let value: unknown;
  try {
    value = JSON.parse(output);
  } catch {
    return null;
  }
  if (!isObject(value)) return null;
  const { issues } = value;
  if (!Array.isArray(issues)) return [];
  return issues.map((issue: unknown) => {
    const field = (key: string) =>
      isObject(issue) && typeof issue[key] === "string"
        ? printableLine(issue[key])
        : null;
    const message = field("message") ?? "(no message)";
    const path = field("path");
    return path === null ? message : `${path}: ${message}`;
  });
}
