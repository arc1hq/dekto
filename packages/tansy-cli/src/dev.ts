import { join, relative } from "node:path";
import { BundleFiles } from "./bundle-files.js";
import { type DevSettings, runnerArguments } from "./config.js";
import { isInteractive, listenForKeys } from "./keys.js";
import { startRunner } from "./runner-process.js";
import {
  advance,
  type EndSignal,
  initialState,
  type SessionInput,
  type SessionOutput,
} from "./session.js";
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
): Promise<number> {
  const interactive = isInteractive(process.stdin);
  const files = new BundleFiles(
    join(settings.app, "node_modules/.cache/tansy/dev"),
  );
  const finished = Promise.withResolvers<number>();
  let grace: NodeJS.Timeout | undefined;
  let state = initialState({
    entry: relative(settings.app, settings.entry),
    runnerPath,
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
        process.stdout.write(`${output.text}\n`);
        break;
      case "print_error":
        process.stderr.write(`${output.text}\n`);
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
  const runner = startRunner(runnerPath, runnerArguments(settings), dispatch);
  const signalListeners = END_SIGNALS.map((signal) => {
    const listener = () => dispatch({ type: "signal", signal });
    process.on(signal, listener);
    return { signal, listener };
  });
  const stopKeys = listenForKeys(process.stdin, (key) =>
    dispatch({ type: "key", key }),
  );
  if (interactive) process.stdout.write("Press r to reload, q to quit.\n");
  try {
    const stopBuilds = await watchBuilds(settings, files, dispatch);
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
    files.clear();
  }
}
