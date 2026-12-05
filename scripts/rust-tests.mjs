import { spawn } from "node:child_process";
import { dirname } from "node:path";

// `cargo test` runs its test binaries one after another, and the slowest few take most of
// its time. `pnpm check` instead builds them with `cargo test --no-run`, reads the
// executables from cargo's JSON messages and runs them here, several at once, each the way
// cargo would: in its package's directory with cargo's package variables set. Separate
// processes share no heap, so the per-process heap measurements in dekto-js and dekto-gpui
// see what they see under `cargo test`. Doctests stay with cargo (`cargo test --doc`).

/**
 * @typedef {{
 *   name: string,
 *   kind: string,
 *   packageName: string,
 *   packageVersion: string,
 *   manifestPath: string,
 *   executable: string,
 * }} TestBinary
 * @typedef {{ passed: number, failed: number, ignored: number, filtered: number }} TestCounts
 * @typedef {{ binary: TestBinary, ok: boolean, output: string, counts: TestCounts, seconds: number }} BinaryResult
 */

/**
 * The test executables in the JSON messages of a `cargo test --no-run
 * --message-format=json…` build, once each, in the order cargo reported them. Plain
 * binaries and examples that cargo builds only so tests can run them are not test
 * executables: their artifacts are not built with the test profile flag.
 *
 * @param {string} jsonLines cargo's standard output
 * @returns {TestBinary[]}
 */
export function testBinaries(jsonLines) {
  /** @type {Map<string, TestBinary>} */
  const byExecutable = new Map();
  for (const line of jsonLines.split("\n")) {
    if (!line.startsWith("{")) continue;
    const message = JSON.parse(line);
    if (
      message.reason !== "compiler-artifact" ||
      message.profile?.test !== true ||
      typeof message.executable !== "string"
    )
      continue;
    const { name, version } = packageOf(message.package_id);
    byExecutable.set(message.executable, {
      name: message.target.name,
      kind: message.target.kind.join(","),
      packageName: name,
      packageVersion: version,
      manifestPath: message.manifest_path,
      executable: message.executable,
    });
  }
  return [...byExecutable.values()];
}

/**
 * A package's name and version from a cargo package ID, in either the
 * `path+file:///…/name#version` spec or the older `name version (source)` form.
 *
 * @param {string} packageId
 */
export function packageOf(packageId) {
  const spec =
    /^[a-z+]+:\/\/[^#]*?\/([^/#]+)(?:#(?:([^@#]+)@)?([^#@]+))?$/.exec(
      packageId,
    );
  if (spec) {
    const [, lastSegment, explicitName, version] = spec;
    return {
      name: explicitName ?? lastSegment,
      version: version ?? "",
    };
  }
  const [name = "", version = ""] = packageId.split(" ");
  return { name, version };
}

/**
 * The counts in every libtest `test result:` line of one binary's output, summed. A
 * binary that printed no such line reports zeros; its exit status decides whether it
 * passed.
 *
 * @param {string} output
 * @returns {TestCounts}
 */
export function libtestCounts(output) {
  const counts = { passed: 0, failed: 0, ignored: 0, filtered: 0 };
  const pattern =
    /^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out/gm;
  for (const match of output.matchAll(pattern)) {
    counts.passed += Number(match[1]);
    counts.failed += Number(match[2]);
    counts.ignored += Number(match[3]);
    counts.filtered += Number(match[4]);
  }
  return counts;
}

/** The variables cargo sets for a test binary it runs (cargo's `fill_env`). */
function cargoEnvironment(binary) {
  const [, major = "", minor = "", patch = "", pre = ""] =
    /^(\d+)\.(\d+)\.(\d+)(?:-([^+]*))?/.exec(binary.packageVersion) ?? [];
  return {
    CARGO_MANIFEST_DIR: dirname(binary.manifestPath),
    CARGO_MANIFEST_PATH: binary.manifestPath,
    CARGO_PKG_NAME: binary.packageName,
    CARGO_PKG_VERSION: binary.packageVersion,
    CARGO_PKG_VERSION_MAJOR: major,
    CARGO_PKG_VERSION_MINOR: minor,
    CARGO_PKG_VERSION_PATCH: patch,
    CARGO_PKG_VERSION_PRE: pre,
  };
}

/**
 * Runs one test binary to completion and collects its output.
 *
 * @param {TestBinary} binary
 * @param {{ track: (child: import("node:child_process").ChildProcess) => () => void }} context
 * @returns {Promise<BinaryResult>}
 */
function runBinary(binary, context) {
  const started = performance.now();
  return new Promise((resolve) => {
    const child = spawn(binary.executable, [], {
      cwd: dirname(binary.manifestPath),
      env: { ...process.env, ...cargoEnvironment(binary) },
      stdio: ["ignore", "pipe", "pipe"],
      detached: true,
    });
    const untrack = context.track(child);
    let output = "";
    child.stdout.setEncoding("utf8").on("data", (text) => {
      output += text;
    });
    child.stderr.setEncoding("utf8").on("data", (text) => {
      output += text;
    });
    const finish = (ok, note) => {
      untrack();
      if (note) output += `\n${note}\n`;
      resolve({
        binary,
        ok,
        output,
        counts: libtestCounts(output),
        seconds: (performance.now() - started) / 1000,
      });
    };
    child.on("error", (error) =>
      finish(false, `could not start ${binary.executable}: ${error.message}`),
    );
    child.on("close", (code, signal) =>
      finish(
        code === 0,
        code === 0 ? "" : `exited with ${signal ?? `status ${code}`}`,
      ),
    );
  });
}

/**
 * A binary's key in `slowFirst` and `alone`: `<package>:<kind>:<target>`, for example
 * `dekto-runner:lib:dekto_runner`.
 *
 * @param {TestBinary} binary
 */
export function binaryKey(binary) {
  return `${binary.packageName}:${binary.kind}:${binary.name}`;
}

/**
 * The order binaries run in: `shared` runs first, several at once, those named in
 * `slowFirst` at its head in that order; `alone` runs after them, one at a time.
 *
 * @param {TestBinary[]} binaries
 * @param {{ slowFirst?: string[], alone?: string[] }} options
 */
export function testSchedule(binaries, options) {
  const rank = (binary) => {
    const index = (options.slowFirst ?? []).indexOf(binaryKey(binary));
    return index === -1 ? Number.POSITIVE_INFINITY : index;
  };
  const alone = new Set(options.alone ?? []);
  const isAlone = (binary) => alone.has(binaryKey(binary));
  return {
    shared: binaries
      .filter((binary) => !isAlone(binary))
      .sort((left, right) => rank(left) - rank(right)),
    alone: binaries.filter(isAlone),
  };
}

/**
 * Runs every binary in the order `testSchedule` gives, at most `concurrency` at a time
 * and the `alone` ones by themselves, and never stops early: one failing binary does not
 * hide another's failures.
 *
 * @param {TestBinary[]} binaries
 * @param {{
 *   concurrency: number,
 *   slowFirst?: string[],
 *   alone?: string[],
 *   track: (child: import("node:child_process").ChildProcess) => () => void,
 * }} options
 * @returns {Promise<BinaryResult[]>}
 */
export async function runTestBinaries(binaries, options) {
  const { shared, alone } = testSchedule(binaries, options);
  /** @type {BinaryResult[]} */
  const results = [];
  const runQueue = async (queue, concurrency) => {
    const worker = async () => {
      for (let binary = queue.shift(); binary; binary = queue.shift()) {
        const result = await runBinary(binary, options);
        results.push(result);
      }
    };
    await Promise.all(Array.from({ length: Math.max(1, concurrency) }, worker));
  };
  await runQueue(shared, options.concurrency);
  await runQueue(alone, 1);
  return results;
}

/**
 * The line a binary gets in the step's report.
 *
 * @param {BinaryResult} result
 */
export function describeResult(result) {
  const { binary, counts } = result;
  const label = `${binary.packageName} ${binary.kind} ${binary.name}`;
  return `${result.ok ? "ok  " : "FAIL"} ${label}: ${counts.passed} passed, ${counts.failed} failed, ${counts.ignored} ignored (${result.seconds.toFixed(1)} s)`;
}
