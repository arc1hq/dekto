import { spawn } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { stripVTControlCharacters } from "node:util";
import {
  describeResult,
  libtestCounts,
  runTestBinaries,
  testBinaries,
} from "./rust-tests.mjs";

// `pnpm check` runs this. Every step the old `&&` chain ran still runs and still fails the
// check; what changes is when. A step starts as soon as the steps it needs have passed.
// Cargo locks a target directory for a whole command, so the test build, the lints and
// docs, and the example's runner crate each build in their own directory, and steps on
// one directory take turns in the order listed. The Rust test build goes first; then the
// Rust test binaries run here, a few at once, and then vitest. Everything else runs at
// utility QoS beside them. The check never stops early; each step's output is printed
// when it ends, in full when it fails, and kept in `<target>/check-logs/<step>.log`.
// `node scripts/check.mjs <step>…` runs some steps and what they need; `--list` names
// them; `--verbose` prints every step's output.

const ROOT = fileURLToPath(new URL("..", import.meta.url));
/** How a background step is started: at utility QoS on macOS, niced elsewhere. */
const BACKGROUND_PREFIX =
  process.platform === "darwin"
    ? ["taskpolicy", "-c", "utility"]
    : ["nice", "-n", "10"];
const NATIVE_MANIFEST = "examples/native/native/Cargo.toml";

/**
 * The windowed and headless runners that packages/dekto-cli's real-runner and
 * package-real tests start; the Rust test build links both.
 */
export const RUNNER_BINARIES = ["dekto-runner", "dekto-runner-headless"];

/**
 * Rust test binaries that run longest, started first so none of them starts last. A
 * binary missing here still runs; the list only orders the queue.
 */
const SLOW_TEST_BINARIES = [
  "dekto-gpui:test:memory",
  "dekto-core:test:integration",
  "dekto-gpui:lib:dekto_gpui",
  "dekto-js:lib:dekto_js",
  "dekto-gpui:example:render_timing",
];

/**
 * Rust test binaries that run after the others, by themselves, as every binary did under
 * `cargo test`. Each holds a test that races other threads and failed in the parallel
 * pool: tests::storage::kept_changes_past_their_limit_become_a_copy_of_the_store in
 * dekto-runner's unit tests (31 of 593 runs beside the old check; it failed 5 of about 50
 * checks in the pool), and dev.rs's a_bundle_that_never_ends_is_replaced, which misses a console line
 * the runner drops when its reader falls behind. Remove an entry once its test is fixed.
 */
const ALONE_TEST_BINARIES = [
  "dekto-runner:lib:dekto_runner",
  "dekto-runner:test:dev",
];

/**
 * @typedef {{ passed: number, failed: number, ignored: number }} TestCounts
 * @typedef {{ ok: boolean, output: string, summary?: string, counts?: TestCounts, data?: unknown }} StepOutcome
 * @typedef {{
 *   track: (child: import("node:child_process").ChildProcess) => () => void,
 *   outcomeOf: (name: string) => StepOutcome | undefined,
 * }} StepContext
 * @typedef {{
 *   name: string,
 *   needs?: string[],
 *   after?: string[],
 *   lock?: string,
 *   command?: string[],
 *   env?: Record<string, string>,
 *   background?: boolean,
 *   summarize?: (output: string) => string | undefined,
 *   suite?: "Rust" | "TypeScript",
 *   countTests?: (output: string) => TestCounts,
 *   run?: (context: StepContext, step: Step) => Promise<StepOutcome>,
 * }} Step
 */

/** The target directory cargo uses here, as the TypeScript tests resolve it too. */
export function targetDirectory(environment = process.env) {
  return resolve(ROOT, environment.CARGO_TARGET_DIR ?? "target");
}

/**
 * Every step of `pnpm check`, in priority order.
 *
 * @param {{ environment?: NodeJS.ProcessEnv }} [options]
 * @returns {Step[]}
 */
export function checkSteps({ environment = process.env } = {}) {
  const target = targetDirectory(environment);
  // Three target directories, so the three cargo lanes never wait on each other's lock:
  // the test build (whose runners vitest starts), the lints and docs, and the example's
  // runner crate, a workspace of its own. They share no artifacts that matter: clippy and
  // rustdoc build dependencies as metadata only, and the example builds the engine
  // without the test features.
  const lintTarget = join(target, "lint");
  const nativeTarget = join(target, "native");
  const rootLock = `cargo:${target}`;
  const lintLock = `cargo:${lintTarget}`;
  const nativeLock = `cargo:${nativeTarget}`;
  const lintEnv = { CARGO_TARGET_DIR: lintTarget };
  const nativeEnv = { CARGO_TARGET_DIR: nativeTarget };
  return [
    {
      name: "rust:build-tests",
      lock: rootLock,
      command: [
        "cargo",
        "test",
        "--workspace",
        "--all-features",
        "--no-run",
        "--message-format=json-render-diagnostics",
      ],
      run: buildRustTests,
    },
    {
      name: "rust:tests",
      needs: ["rust:build-tests"],
      suite: "Rust",
      run: runRustTests,
    },
    {
      name: "repo",
      background: true,
      command: ["node", "scripts/check-repo.mjs"],
    },
    {
      name: "build",
      command: ["pnpm", "build"],
    },
    {
      name: "vitest",
      needs: ["build", "rust:build-tests"],
      // Not beside the Rust test binaries: both suites hold tests that race other threads
      // or wait with a deadline. A failing Rust test does not skip it.
      after: ["rust:tests"],
      command: ["vitest", "run"],
      // packages/dekto-cli's real-runner tests skip a missing runner unless they run
      // under `pnpm check`; say so even when this script is started directly.
      env: { npm_lifecycle_event: "check" },
      summarize: vitestSummary,
      suite: "TypeScript",
      countTests: vitestCounts,
      run: (context, step) => runVitest(context, step, target),
    },
    {
      name: "rust:fmt",
      background: true,
      command: ["cargo", "fmt", "--all", "--check"],
    },
    {
      name: "rust:doctests",
      needs: ["rust:build-tests"],
      lock: rootLock,
      background: true,
      command: ["cargo", "test", "--workspace", "--all-features", "--doc"],
      suite: "Rust",
      countTests: libtestCounts,
    },
    {
      name: "rust:clippy",
      lock: lintLock,
      env: lintEnv,
      background: true,
      command: [
        "cargo",
        "clippy",
        "--workspace",
        "--all-targets",
        "--all-features",
        "--",
        "-D",
        "warnings",
      ],
    },
    {
      // The libraries and binaries as apps build them: no test cfg, no features.
      name: "rust:clippy-lib",
      lock: lintLock,
      env: lintEnv,
      background: true,
      command: ["cargo", "clippy", "--workspace", "--", "-D", "warnings"],
    },
    {
      // dekto-gpui's tests without test-support.
      name: "rust:clippy-gpui-tests",
      lock: lintLock,
      env: lintEnv,
      background: true,
      command: [
        "cargo",
        "clippy",
        "-p",
        "dekto-gpui",
        "--tests",
        "--",
        "-D",
        "warnings",
      ],
    },
    {
      name: "rust:doc",
      lock: lintLock,
      env: lintEnv,
      background: true,
      command: [
        "cargo",
        "doc",
        "--workspace",
        "--no-deps",
        "--document-private-items",
      ],
    },
    {
      name: "native:fmt",
      background: true,
      command: ["cargo", "fmt", "--manifest-path", NATIVE_MANIFEST, "--check"],
    },
    {
      name: "native:clippy",
      lock: nativeLock,
      env: nativeEnv,
      background: true,
      command: [
        "cargo",
        "clippy",
        "--offline",
        "--locked",
        "--manifest-path",
        NATIVE_MANIFEST,
        "--all-targets",
        "--",
        "-D",
        "warnings",
      ],
    },
    {
      name: "native:test",
      lock: nativeLock,
      env: nativeEnv,
      background: true,
      suite: "Rust",
      countTests: libtestCounts,
      command: [
        "cargo",
        "test",
        "--offline",
        "--locked",
        "--manifest-path",
        NATIVE_MANIFEST,
      ],
    },
    {
      name: "biome",
      background: true,
      command: ["biome", "check", "--error-on-warnings", "."],
    },
    {
      name: "directives",
      background: true,
      // It reads every .ts file in the workspace, dekto-cli's dist/ included, which
      // `pnpm build` rewrites.
      needs: ["build"],
      command: ["node", "scripts/check-directives.mjs"],
    },
    {
      name: "typecheck",
      background: true,
      needs: ["build"],
      command: ["pnpm", "-r", "typecheck"],
    },
  ];
}

/** The child environment: node_modules/.bin on PATH, as under a pnpm script. */
function childEnvironment(extra = {}) {
  const bin = join(ROOT, "node_modules", ".bin");
  return {
    ...process.env,
    PATH: [bin, process.env.PATH ?? ""].join(delimiter),
    ...extra,
  };
}

/**
 * Runs a command to completion, keeping stdout and stderr apart.
 *
 * @param {string[]} command
 * @param {StepContext} context
 * @param {{ env?: Record<string, string>, background?: boolean }} [options]
 * @returns {Promise<{ ok: boolean, stdout: string, stderr: string, combined: string }>}
 */
export function runCommand(command, context, options = {}) {
  // Background steps run at utility QoS, inherited by every process they start, which
  // keeps them mostly on the efficiency cores and leaves the performance cores to the
  // test binaries and vitest. Some tests race other threads or wait with a deadline and
  // fail under load: dekto-runner's
  // tests::storage::kept_changes_past_their_limit_become_a_copy_of_the_store failed 31 of
  // 593 runs beside the old `&&` check. `nice` was not enough: niced work still took the
  // cores the tests needed.
  const [program = "", ...args] = options.background
    ? [...BACKGROUND_PREFIX, ...command]
    : command;
  return new Promise((resolvePromise) => {
    const child = spawn(program, args, {
      cwd: ROOT,
      env: childEnvironment(options.env),
      stdio: ["ignore", "pipe", "pipe"],
      // Its own process group, so an interrupt reaches grandchildren too.
      detached: true,
    });
    const untrack = context.track(child);
    let stdout = "";
    let stderr = "";
    let combined = "";
    child.stdout.setEncoding("utf8").on("data", (text) => {
      stdout += text;
      combined += text;
    });
    child.stderr.setEncoding("utf8").on("data", (text) => {
      stderr += text;
      combined += text;
    });
    const finish = (ok, note) => {
      untrack();
      if (note) combined += `\n${note}\n`;
      resolvePromise({ ok, stdout, stderr, combined });
    };
    child.on("error", (error) =>
      finish(false, `could not start ${program}: ${error.message}`),
    );
    child.on("close", (code, signal) =>
      finish(
        code === 0,
        code === 0
          ? ""
          : `${command.join(" ")} exited with ${signal ?? `status ${code}`}`,
      ),
    );
  });
}

/** @param {StepContext} context @param {Step} step @returns {Promise<StepOutcome>} */
async function buildRustTests(context, step) {
  const result = await runCommand(step.command ?? [], context);
  // stdout carries cargo's JSON messages; stderr the rendered diagnostics and progress.
  if (!result.ok) return { ok: false, output: result.stderr };
  const binaries = testBinaries(result.stdout);
  if (binaries.length === 0)
    return {
      ok: false,
      output: `${result.stderr}\ncargo reported no test executables\n`,
    };
  return {
    ok: true,
    output: result.stderr,
    summary: `${binaries.length} test binaries`,
    data: binaries,
  };
}

/** @param {StepContext} context @returns {Promise<StepOutcome>} */
async function runRustTests(context) {
  const binaries = /** @type {import("./rust-tests.mjs").TestBinary[]} */ (
    context.outcomeOf("rust:build-tests")?.data ?? []
  );
  const results = await runTestBinaries(binaries, {
    concurrency: rustTestConcurrency(),
    slowFirst: SLOW_TEST_BINARIES,
    alone: ALONE_TEST_BINARIES,
    track: context.track,
  });
  const failed = results.filter((result) => !result.ok);
  const totals = results.reduce(
    (sum, { counts }) => ({
      passed: sum.passed + counts.passed,
      failed: sum.failed + counts.failed,
      ignored: sum.ignored + counts.ignored,
    }),
    { passed: 0, failed: 0, ignored: 0 },
  );
  const lines = results
    .slice()
    .sort((left, right) => right.seconds - left.seconds)
    .map(describeResult);
  const failures = failed.map(
    (result) =>
      `──── ${result.binary.executable}\n${result.output.trimEnd()}\n`,
  );
  return {
    ok: failed.length === 0 && results.length === binaries.length,
    output: [...failures, ...lines].join("\n"),
    summary: `${describeCounts(totals)} in ${results.length} binaries`,
    counts: totals,
  };
}

/**
 * Binaries run at once. libtest already runs each binary's tests on every core, and three
 * at once measured the same wall time as six with less contention for the racy tests.
 */
function rustTestConcurrency() {
  const configured = Number(process.env.DEKTO_CHECK_TEST_JOBS);
  if (Number.isInteger(configured) && configured > 0) return configured;
  return Math.max(2, Math.floor(availableParallelism() / 4));
}

/**
 * @param {StepContext} context
 * @param {Step} step
 * @param {string} target
 * @returns {Promise<StepOutcome>}
 */
async function runVitest(context, step, target) {
  const missing = missingRunners(target);
  if (missing.length > 0)
    return {
      ok: false,
      output: `the Rust test build did not leave ${missing.join(", ")}\n`,
    };
  const result = await runCommand(step.command ?? [], context, {
    env: step.env,
    background: step.background,
  });
  return { ok: result.ok, output: result.combined };
}

/**
 * The runners the real-runner tests start that are not in `target`. The check fails
 * vitest on any, so those tests can never skip there.
 *
 * @param {string} target
 */
export function missingRunners(target) {
  return RUNNER_BINARIES.map((name) => join(target, "debug", name)).filter(
    (path) => !existsSync(path),
  );
}

/** @param {TestCounts} counts */
function describeCounts(counts) {
  return `${counts.passed} passed, ${counts.failed} failed, ${counts.ignored} ignored`;
}

/**
 * vitest's test counts, from its final `Tests` line.
 *
 * @param {string} output
 * @returns {TestCounts}
 */
export function vitestCounts(output) {
  const line =
    /^\s*Tests\s+(.+)$/m.exec(stripVTControlCharacters(output))?.[1] ?? "";
  const count = (label) =>
    Number(new RegExp(`(\\d+) ${label}`).exec(line)?.[1] ?? 0);
  return {
    passed: count("passed"),
    failed: count("failed"),
    ignored: count("skipped") + count("todo"),
  };
}

/**
 * Each suite's test counts summed over the steps that ran it.
 *
 * @param {Step[]} steps
 * @param {Map<string, { outcome?: StepOutcome }>} reports
 */
export function suiteTotals(steps, reports) {
  /** @type {Map<string, TestCounts & { steps: string[] }>} */
  const totals = new Map();
  for (const step of steps) {
    const outcome = reports.get(step.name)?.outcome;
    if (!step.suite || !outcome) continue;
    const counts = outcome.counts ?? step.countTests?.(outcome.output);
    if (!counts) continue;
    const total = totals.get(step.suite) ?? {
      passed: 0,
      failed: 0,
      ignored: 0,
      steps: [],
    };
    total.passed += counts.passed;
    total.failed += counts.failed;
    total.ignored += counts.ignored;
    total.steps.push(step.name);
    totals.set(step.suite, total);
  }
  return totals;
}

/** vitest's final file and test counts. */
export function vitestSummary(output) {
  const plain = stripVTControlCharacters(output);
  const lines = ["Test Files", "Tests"].flatMap((label) => {
    const match = new RegExp(`^\\s*${label}\\s+(.+)$`, "m").exec(plain);
    return match ? [`${label} ${match[1].trim()}`] : [];
  });
  return lines.length > 0 ? lines.join(", ") : undefined;
}

/**
 * The named steps and every step they need, in priority order.
 *
 * @param {Step[]} steps
 * @param {string[]} names
 */
export function selectSteps(steps, names) {
  const byName = new Map(steps.map((step) => [step.name, step]));
  const unknown = names.filter((name) => !byName.has(name));
  if (unknown.length > 0)
    throw new Error(
      `unknown step ${unknown.join(", ")}; steps: ${steps.map((step) => step.name).join(", ")}`,
    );
  const wanted = new Set();
  const visit = (name) => {
    if (wanted.has(name)) return;
    wanted.add(name);
    for (const need of byName.get(name)?.needs ?? []) visit(need);
  };
  for (const name of names) visit(name);
  return steps.filter((step) => wanted.has(step.name));
}

/**
 * @typedef {{ status: "passed" | "failed" | "skipped", seconds: number, outcome?: StepOutcome, reason?: string }} StepReport
 */

/**
 * Runs the steps: each starts once every step it needs has passed, every step it comes
 * `after` has ended (passed or not; a step not in the run is ignored), and no running
 * step holds its lock, earlier steps first. A step whose need failed or was skipped is
 * skipped. Never stops early, so every independent failure is reported.
 *
 * @param {Step[]} steps
 * @param {{
 *   execute: (step: Step, context: StepContext) => Promise<StepOutcome>,
 *   track: StepContext["track"],
 *   onStart?: (step: Step) => void,
 *   onFinish?: (step: Step, report: StepReport) => void,
 * }} options
 * @returns {Promise<Map<string, StepReport>>}
 */
export function runSteps(steps, options) {
  const names = new Set(steps.map((step) => step.name));
  for (const step of steps)
    for (const need of step.needs ?? [])
      if (!names.has(need))
        throw new Error(`${step.name} needs ${need}, which is not a step`);
  /** @type {Map<string, StepReport>} */
  const reports = new Map();
  const running = new Set();
  const heldLocks = new Set();
  const context = {
    track: options.track,
    outcomeOf: (name) => reports.get(name)?.outcome,
  };
  return new Promise((resolvePromise) => {
    const advance = () => {
      let progressed = true;
      while (progressed) {
        progressed = false;
        for (const step of steps) {
          if (reports.has(step.name) || running.has(step.name)) continue;
          const needs = step.needs ?? [];
          const blocked = needs.find((need) => {
            const status = reports.get(need)?.status;
            return status === "failed" || status === "skipped";
          });
          if (blocked) {
            const report = {
              status: /** @type {const} */ ("skipped"),
              seconds: 0,
              reason: `${blocked} did not pass`,
            };
            reports.set(step.name, report);
            options.onFinish?.(step, report);
            progressed = true;
            continue;
          }
          if (!needs.every((need) => reports.get(need)?.status === "passed"))
            continue;
          const after = (step.after ?? []).filter((name) => names.has(name));
          if (!after.every((name) => reports.has(name))) continue;
          if (step.lock && heldLocks.has(step.lock)) continue;
          start(step);
        }
      }
      if (running.size === 0) resolvePromise(reports);
    };
    const start = (step) => {
      running.add(step.name);
      if (step.lock) heldLocks.add(step.lock);
      options.onStart?.(step);
      const started = performance.now();
      const settle = (outcome) => {
        running.delete(step.name);
        if (step.lock) heldLocks.delete(step.lock);
        const report = {
          status: outcome.ok
            ? /** @type {const} */ ("passed")
            : /** @type {const} */ ("failed"),
          seconds: (performance.now() - started) / 1000,
          outcome,
        };
        reports.set(step.name, report);
        options.onFinish?.(step, report);
        advance();
      };
      options
        .execute(step, context)
        .then(settle, (error) =>
          settle({ ok: false, output: `${error?.stack ?? error}\n` }),
        );
    };
    advance();
  });
}

/**
 * Keeps the processes the steps start, each the leader of its own process group, and
 * stops them all on `stop`: SIGTERM to every group, SIGKILL to what is left after
 * `graceMs`, then `onGiveUp`. A process tracked after `stop` is stopped at once, so no
 * step starts anything new.
 *
 * @param {{ onStop?: (signal: string, count: number) => void, onGiveUp?: () => void, graceMs?: number }} [options]
 */
export function childTracker(options = {}) {
  const children = new Set();
  let stopped = false;
  const signalGroup = (child, signal) => {
    try {
      if (child.pid !== undefined) process.kill(-child.pid, signal);
    } catch {
      // Already gone.
    }
  };
  return {
    /** @param {import("node:child_process").ChildProcess} child */
    track(child) {
      if (stopped) signalGroup(child, "SIGTERM");
      children.add(child);
      return () => children.delete(child);
    },
    /** @param {string} signal */
    stop(signal) {
      if (stopped) return;
      stopped = true;
      options.onStop?.(signal, children.size);
      for (const child of children) signalGroup(child, "SIGTERM");
      setTimeout(() => {
        for (const child of children) signalGroup(child, "SIGKILL");
        options.onGiveUp?.();
      }, options.graceMs ?? 2000).unref();
    },
    stopped: () => stopped,
  };
}

/** Runs one step: its own `run`, or its command. @type {(step: Step, context: StepContext) => Promise<StepOutcome>} */
async function executeStep(step, context) {
  if (step.run) return step.run(context, step);
  const result = await runCommand(step.command ?? [], context, {
    env: step.env,
    background: step.background,
  });
  return { ok: result.ok, output: result.combined };
}

/** @param {Step} step @param {StepOutcome} outcome */
function describeOutcome(step, outcome) {
  if (outcome.summary) return outcome.summary;
  const summarized = step.summarize?.(outcome.output);
  if (summarized) return summarized;
  return step.countTests ? describeCounts(step.countTests(outcome.output)) : "";
}

function formatSeconds(seconds) {
  return `${seconds.toFixed(1)} s`;
}

async function main(argv) {
  const verbose = argv.includes("--verbose");
  const names = argv.filter((arg) => !arg.startsWith("--"));
  const allSteps = checkSteps();
  if (argv.includes("--list")) {
    for (const step of allSteps)
      console.log(
        `${step.name.padEnd(24)} ${(step.command ?? []).join(" ")}${step.needs ? `  (needs ${step.needs.join(", ")})` : ""}${step.after ? `  (after ${step.after.join(", ")})` : ""}`,
      );
    return 0;
  }
  const steps = names.length > 0 ? selectSteps(allSteps, names) : allSteps;
  const logDirectory = join(targetDirectory(), "check-logs");
  mkdirSync(logDirectory, { recursive: true });

  const children = childTracker({
    onStop: (signal, count) =>
      console.error(`\ncheck: ${signal}, stopping ${count} processes`),
    onGiveUp: () => process.exit(130),
  });
  const { track } = children;
  const stopAll = children.stop;
  process.on("SIGINT", () => stopAll("SIGINT"));
  process.on("SIGTERM", () => stopAll("SIGTERM"));

  const started = performance.now();
  const reports = await runSteps(steps, {
    execute: executeStep,
    track,
    onStart: (step) => console.log(`▶ ${step.name}`),
    onFinish: (step, report) => {
      if (children.stopped()) return;
      const outcome = report.outcome;
      if (outcome)
        writeFileSync(join(logDirectory, `${step.name}.log`), outcome.output);
      const summary = outcome ? describeOutcome(step, outcome) : "";
      const head = `${report.status === "passed" ? "✓" : report.status === "failed" ? "✗" : "-"} ${step.name} ${report.status}${report.status === "skipped" ? ` (${report.reason})` : ` in ${formatSeconds(report.seconds)}`}${summary ? `: ${summary}` : ""}`;
      if (report.status === "failed" || (verbose && outcome)) {
        console.log(`\n──── ${step.name} output ────`);
        console.log(outcome?.output.trimEnd() ?? "");
        console.log(`──── end of ${step.name} ────`);
      }
      console.log(head);
    },
  });
  if (children.stopped()) return 130;

  const wall = (performance.now() - started) / 1000;
  console.log("\nSummary");
  for (const step of steps) {
    const report = reports.get(step.name);
    if (!report) continue;
    const summary = report.outcome
      ? describeOutcome(step, report.outcome)
      : (report.reason ?? "");
    console.log(
      `  ${report.status.padEnd(7)} ${step.name.padEnd(24)} ${report.status === "skipped" ? "".padStart(8) : formatSeconds(report.seconds).padStart(8)}  ${summary}`,
    );
  }
  for (const [suite, total] of suiteTotals(steps, reports))
    console.log(
      `  ${suite} tests: ${describeCounts(total)} (${total.steps.join(", ")})`,
    );
  const failed = steps.filter(
    (step) => reports.get(step.name)?.status !== "passed",
  );
  console.log(
    `\n${failed.length === 0 ? "check passed" : `check FAILED: ${failed.map((step) => step.name).join(", ")}`} in ${formatSeconds(wall)}; logs in ${logDirectory}`,
  );
  return failed.length === 0 ? 0 : 1;
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
)
  process.exitCode = await main(process.argv.slice(2));
