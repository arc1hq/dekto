import { readFileSync } from "node:fs";
import { AppSources } from "./app-sources.js";
import { BundleMap } from "./bundle-map.js";
import type { FailureLine } from "./mapped-error.js";

/** What the real engine reported; see `fixtures/stacks/README.md`. */
interface Capture {
  readonly path: string;
  readonly bundle: string;
  readonly map: string;
  readonly reports: readonly (
    | {
        readonly message: string;
        readonly stack: string;
        readonly rejection: boolean;
      }
    | { readonly console: string; readonly text: string }
  )[];
}

const capture: Capture = JSON.parse(
  readFileSync(
    new URL("../fixtures/stacks/engine.json", import.meta.url),
    "utf8",
  ),
);

/** The path of the captured bundle. */
export const bundlePath = capture.path;

/** The captured bundle, line by line. */
export const bundleLines: readonly string[] = capture.bundle.split("\n");

/** The captured bundle with its map. */
export const bundle = new BundleMap(
  capture.path,
  Buffer.from(capture.bundle),
  capture.map,
);

/** The scripts of the captured engine. */
export const scripts: ReadonlyMap<string, BundleMap> = new Map([
  [bundlePath, bundle],
]);

/** Where the captured app would be. */
export const sources = new AppSources("/apps/my app (1)");

/** Everything reported as an exception, in order. */
export const failures: readonly FailureLine[] = capture.reports.flatMap(
  (report) =>
    "message" in report
      ? [
          {
            type: "exception" as const,
            session: 1,
            truncated: false,
            ...report,
          },
        ]
      : [],
);

/** The console texts, in order. */
export const consoleTexts: readonly string[] = capture.reports.flatMap(
  (report) => ("text" in report ? [report.text] : []),
);

/** The exception with this message. */
export function failure(
  message: string,
): Extract<FailureLine, { readonly type: "exception" }> {
  for (const line of failures)
    if (line.type === "exception" && line.message === message) return line;
  throw new Error(`no captured exception ${message}`);
}
