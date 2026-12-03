import { join, relative } from "node:path";
import { AppSources } from "./app-sources.js";
import { BundleFiles } from "./bundle-files.js";
import { type DevSettings, runnerArguments } from "./config.js";
import type { DektoPackage } from "./dekto-package.js";
import { ErrorScreen, screenFailure } from "./error-screen.js";
import { formatError, formatLines } from "./error-text.js";
import { isInteractive, listenForKeys } from "./keys.js";
import { type MappingContext, mapFailure, mapText } from "./mapped-error.js";
import { startRunner } from "./runner-process.js";
import { screenData } from "./screen-data.js";
import {
  advance,
  type EndSignal,
  initialState,
  type Problem,
  type SessionInput,
  type SessionOutput,
} from "./session.js";
import { printable, styleFor, usesColor } from "./terminal.js";
import { watchBuilds } from "./watch.js";

/** How long a runner that was asked to quit may take before it is killed. */
const GRACE_MILLISECONDS = 3000;

const END_SIGNALS: readonly EndSignal[] = ["SIGINT", "SIGTERM", "SIGHUP"];

/**
 * Runs the app until its window closes or the command is ended, and resolves to the exit
 * code. By then everything it started is stopped and every bundle it wrote is removed.
 */
export async function dev(
  settings: DevSettings,
  runnerPath: string,
  dekto: DektoPackage | null,
): Promise<number> {
  const interactive = isInteractive(process.stdin);
  // Before the runner starts: a run that cannot write bundles opens no window.
  const files = new BundleFiles(
    join(settings.app, "node_modules/.cache/dekto/dev"),
  );
  const sources = new AppSources(settings.app);
  const errorScreen = new ErrorScreen(settings);
  const contextOf = (bundle: string | null): MappingContext => ({
    bundle: (bundle === null ? undefined : files.mapOf(bundle)) ?? null,
    sources,
  });
  const { stdout, stderr } = process;
  const outputStyle = styleFor(usesColor(stdout, stdout, process.env));
  const errorStyle = styleFor(usesColor(stderr, stdout, process.env));
  const finished = Promise.withResolvers<number>();
  let grace: NodeJS.Timeout | undefined;
  let state = initialState({
    entry: relative(settings.app, settings.entry),
    runnerPath,
    dekto,
    needs: settings.native?.modules ?? new Map(),
    interactive,
  });
  const dispatch = (input: SessionInput) => {
    const step = advance(state, input);
    state = step.state;
    for (const output of step.outputs) perform(output);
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
  const runner = startRunner(runnerPath, runnerArguments(settings), dispatch);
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
    const stopBuilds = await watchBuilds(settings, files, sources, dispatch);
    try {
      return await finished.promise;
    } finally {
      await stopBuilds();
    }
  } finally {
    clearTimeout(grace);
    runner.kill();
    stopKeys();
    for (const { signal, listener } of signalListeners)
      process.off(signal, listener);
    await errorScreen.dispose();
    files.clear();
  }
}
