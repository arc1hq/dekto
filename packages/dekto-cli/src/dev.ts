import { join, relative } from "node:path";
import { AppSources } from "./app-sources.js";
import { BundleFiles } from "./bundle-files.js";
import {
  type DevSettings,
  type NativeSettings,
  runnerArguments,
} from "./config.js";
import type { DektoPackage } from "./dekto-package.js";
import { devApp } from "./dev-app.js";
import { ErrorScreen, screenFailure } from "./error-screen.js";
import { formatError, formatLines } from "./error-text.js";
import { isInteractive, listenForKeys } from "./keys.js";
import { type MappingContext, mapFailure, mapText } from "./mapped-error.js";
import {
  generateModuleTypes,
  moduleTypesLine,
  moduleTypesPath,
} from "./module-types-file.js";
import { askVersions, checkMenuBarApp, runProgram } from "./package.js";
import { loadRefreshBuilds } from "./refresh-builds.js";
import { startRunner } from "./runner-process.js";
import { screenData } from "./screen-data.js";
import {
  advance,
  baseOf,
  type EndSignal,
  initialState,
  type Problem,
  type SessionInput,
  type SessionOutput,
} from "./session.js";
import { printable, styleFor, usesColor } from "./terminal.js";
import { newerModuleTexts } from "./update-build.js";
import { watchBuilds } from "./watch.js";

/** How long a runner that was asked to quit may take before it is killed. */
const GRACE_MILLISECONDS = 3000;

const END_SIGNALS: readonly EndSignal[] = ["SIGINT", "SIGTERM", "SIGHUP"];

/**
 * Runs the app until its window closes or the command is ended, and resolves to the exit
 * code. A save refreshes the running app or loads it again, as `session.ts` decides. At the
 * end everything it started is stopped and every bundle it wrote is removed.
 * With `"dekto".native`, the app's module types are written first
 * ({@link moduleTypesOnStart}); a refusal there throws before anything else is done. With
 * `"dekto".menuBarApp`, the runner is asked whether it knows the mode and refused when it
 * does not: one from before it would answer the flag with its usage alone. On macOS, an
 * app with an id runs the runner through its dev app ({@link devApp}), which stays for the
 * next run.
 */
export async function dev(
  settings: DevSettings,
  runnerPath: string,
  dekto: DektoPackage | null,
): Promise<number> {
  if (settings.menuBarApp === true)
    checkMenuBarApp(
      "is passed to the runner as --menu-bar-app",
      askVersions(runProgram, runnerPath),
      runnerPath,
    );
  const newerModules =
    settings.native === undefined
      ? []
      : moduleTypesOnStart(settings.app, settings.native, runnerPath);
  const interactive = isInteractive(process.stdin);
  // Before the runner starts: a run that cannot write bundles opens no window.
  const files = new BundleFiles(
    join(settings.app, "node_modules/.cache/dekto/dev"),
  );
  const sources = new AppSources(settings.app);
  const errorScreen = new ErrorScreen(settings);
  const contextOf = (bundle: string | null): MappingContext => ({
    scripts: bundle === null ? new Map() : files.scriptsOf(bundle),
    sources,
  });
  const { stdout, stderr } = process;
  const outputStyle = styleFor(usesColor(stdout, stdout, process.env));
  const errorStyle = styleFor(usesColor(stderr, stdout, process.env));
  const finished = Promise.withResolvers<number>();
  let grace: NodeJS.Timeout | undefined;
  let refreshTimer: NodeJS.Timeout | undefined;
  let state = initialState({
    entry: relative(settings.app, settings.entry),
    runnerPath,
    dekto,
    needs: settings.native?.modules ?? new Map(),
    interactive,
  });
  const dispatch = (input: SessionInput) => {
    const step = advance(state, input);
    // Only an accepted `hello` moves the runner on from "starting".
    const greeted =
      state.runner === "starting" && step.state.runner !== "starting";
    state = step.state;
    for (const output of step.outputs) perform(output);
    if (greeted)
      for (const text of newerModules) stderr.write(`${printable(text)}\n`);
  };
  const perform = (output: SessionOutput) => {
    switch (output.type) {
      case "send":
        runner.send(output.command);
        break;
      case "print":
        stdout.write(`${printable(output.text)}\n`);
        break;
      case "print_error":
        stderr.write(`${printable(output.text)}\n`);
        break;
      case "show":
        stderr.write(`${formatError(output.error, errorStyle)}\n`);
        break;
      case "show_failure": {
        const error = mapFailure(output.line, contextOf(output.bundle));
        stderr.write(`${formatError(error, errorStyle)}\n`);
        break;
      }
      case "show_console": {
        const { level, text, bundle } = output;
        const isError = level === "warn" || level === "error";
        const lines = mapText(`[${level}] ${text}`, contextOf(bundle));
        // A stack ends in a newline of its own.
        (isError ? stderr : stdout).write(
          `${formatLines(lines, isError ? errorStyle : outputStyle).trimEnd()}\n`,
        );
        break;
      }
      case "prepare_screen":
        void errorScreen.prepare();
        break;
      case "build_screen":
        void buildScreen(output.screen, output.problem);
        break;
      case "remove":
        files.remove(output.bundle);
        break;
      case "patch_counts":
        files.patchCounts(output.bundle);
        break;
      case "start_refresh_timer": {
        const { refresh, milliseconds } = output;
        // No answer stops it: after `refresh_failed` it can be the only thing still to come.
        clearTimeout(refreshTimer);
        refreshTimer = setTimeout(
          () => dispatch({ type: "refresh_expired", refresh }),
          milliseconds,
        );
        break;
      }
      case "stop_runner":
        runner.closeInput();
        grace = setTimeout(
          () => dispatch({ type: "grace_expired" }),
          GRACE_MILLISECONDS,
        );
        break;
      case "kill_runner":
        runner.kill();
        break;
      case "exit":
        finished.resolve(output.code);
        break;
    }
  };
  const buildScreen = async (screen: number, problem: Problem) => {
    const errors =
      problem.type === "build"
        ? problem.errors
        : [mapFailure(problem.line, contextOf(problem.bundle))];
    let built: SessionInput;
    try {
      const script = await errorScreen.build(screenData(errors));
      const bundle = files.writeScreen(screen, script);
      built = { type: "screen_built", screen, bundle };
    } catch (error) {
      const message = screenFailure(error);
      built = { type: "screen_failed", screen, message };
    }
    dispatch(built);
  };
  // Started through `<Name> Dev.app` for notifications; messages still name the runner's
  // own path.
  const launch = devApp({
    app: settings.app,
    appId: settings.appId,
    name: settings.name,
    title: settings.title,
    menuBarApp: settings.menuBarApp === true,
    runner: runnerPath,
    platform: process.platform,
  });
  if (launch.warning !== undefined)
    stderr.write(`${printable(launch.warning)}\n`);
  const runner = startRunner(
    launch.executable,
    runnerArguments(settings),
    dispatch,
  );
  const signalListeners = END_SIGNALS.map((signal) => {
    const listener = () => dispatch({ type: "signal", signal });
    process.on(signal, listener);
    return { signal, listener };
  });
  const stopKeys = listenForKeys(process.stdin, (key) =>
    dispatch({ type: "key", key }),
  );
  if (interactive) stdout.write("Press r to reload, q to quit.\n");
  try {
    const stopBuilds = await watchBuilds({
      settings,
      files,
      sources,
      refresh:
        settings.fastRefresh === false
          ? null
          : await loadRefreshBuilds(settings.app, dekto?.directory ?? null),
      base: () => baseOf(state),
      report: dispatch,
    });
    try {
      return await finished.promise;
    } finally {
      await stopBuilds();
    }
  } finally {
    clearTimeout(grace);
    clearTimeout(refreshTimer);
    runner.kill();
    stopKeys();
    for (const { signal, listener } of signalListeners)
      process.off(signal, listener);
    await errorScreen.dispose();
    files.clear();
  }
}

/**
 * Asks the runner for its module types before it starts and writes them to the app's
 * declaration file when that is missing or stale (`generateModuleTypes`), saying so in one
 * line; a runner older than `--module-types` is one line on stderr, and the file is left
 * as it is. Throws, writing nothing, when the runner's types are refused, its modules do
 * not serve `"dekto".native`, or the file is not one dekto wrote. Returns the warnings to
 * print once the runner's `hello` is accepted: one for each module the types state newer
 * than package.json needs.
 */
function moduleTypesOnStart(
  app: string,
  native: NativeSettings,
  runner: string,
): readonly string[] {
  const outcome = generateModuleTypes({
    path: moduleTypesPath(app, native),
    needs: native.modules,
    runner,
    check: false,
  });
  if (outcome.type !== "fresh") {
    const { failed, text } = moduleTypesLine(process.cwd(), outcome);
    (failed ? process.stderr : process.stdout).write(`${text}\n`);
  }
  if (outcome.type !== "written" && outcome.type !== "fresh") return [];
  return newerModuleTexts(
    native.modules,
    outcome.modules,
    relative(app, outcome.path),
  );
}
