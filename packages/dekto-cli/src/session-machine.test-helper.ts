import type { DektoPackage } from "./dekto-package.js";
import { buildFailure, type MappedError } from "./mapped-error.js";
import type { ModuleVersions } from "./native-modules.js";
import {
  advance,
  type BuildRefresh,
  initialState,
  type Problem,
  type SessionInput,
  type SessionOutput,
  type SessionState,
} from "./session.js";

// The state machine and the inputs and outputs its tests speak of.

/** Feeds inputs to the state machine and keeps what the last one produced. */
export class Machine {
  state: SessionState;
  outputs: readonly SessionOutput[] = [];

  constructor(
    interactive = true,
    dekto: DektoPackage | null = null,
    needs: ModuleVersions = new Map(),
  ) {
    this.state = initialState({
      entry: "src/index.tsx",
      runnerPath: "/bin/runner",
      dekto,
      needs,
      interactive,
    });
  }

  feed(...inputs: readonly SessionInput[]): readonly SessionOutput[] {
    const outputs: SessionOutput[] = [];
    for (const input of inputs) {
      const step = advance(this.state, input);
      this.state = step.state;
      outputs.push(...step.outputs);
    }
    this.outputs = outputs;
    return outputs;
  }
}

export const line = (message: object): SessionInput => ({
  type: "runner_line",
  line: JSON.stringify(message),
});
export const hello = line({ type: "hello", line_protocol: 1, protocol: 53 });
export const windowOpened = line({ type: "window" });
export const started = (session: number) => line({ type: "started", session });
export const loaded = (session: number) => line({ type: "loaded", session });
export const bundleOf = (build: number) => `/app/app.${build}.js`;
export const problem = buildFailure("Expected expression");
export const show = (error: MappedError): SessionOutput => ({
  type: "show",
  error,
});
export const buildStarted = (build: number): SessionInput => ({
  type: "build_started",
  build,
});
export const buildSucceeded = (
  build: number,
  more: {
    assets?: string;
    warnings?: readonly MappedError[];
    refresh?: BuildRefresh;
  } = {},
): SessionInput => ({
  type: "build_succeeded",
  build,
  bundle: bundleOf(build),
  assets: more.assets ?? null,
  milliseconds: 41.6,
  warnings: more.warnings ?? [],
  ...(more.refresh === undefined ? {} : { refresh: more.refresh }),
});
export const built = (build: number) => [
  buildStarted(build),
  buildSucceeded(build),
];
export const buildFailed = (build: number): SessionInput => ({
  type: "build_failed",
  build,
  errors: [problem],
});
export const press = (key: string): SessionInput => ({ type: "key", key });
export const exited = (
  code: number | null,
  signal: string | null = null,
): SessionInput => ({ type: "runner_exited", code, signal });

export const load = (session: number, build: number): SessionOutput => ({
  type: "send",
  command: { type: "load", session, bundle: bundleOf(build) },
});
export const removed = (build: number): SessionOutput => ({
  type: "remove",
  bundle: bundleOf(build),
});
export const print = (text: string): SessionOutput => ({ type: "print", text });
export const printError = (text: string): SessionOutput => ({
  type: "print_error",
  text,
});
export const builtText = print("Built src/index.tsx in 42 ms.");
export const waiting = printError("The build failed. Waiting for a fix.");
export const prepare: SessionOutput = { type: "prepare_screen" };
export const buildScreen = (
  screen: number,
  problem: Problem,
): SessionOutput => ({
  type: "build_screen",
  screen,
  problem,
});
export const problems: Problem = { type: "build", errors: [problem] };
export const screenBundle = (screen: number) => `/app/error.${screen}.js`;
export const screenBuilt = (screen: number): SessionInput => ({
  type: "screen_built",
  screen,
  bundle: screenBundle(screen),
});
export const screenFailed = (screen: number): SessionInput => ({
  type: "screen_failed",
  screen,
  message: 'Could not resolve "@dekto/core"',
});
export const loadScreen = (session: number, screen: number): SessionOutput => ({
  type: "send",
  command: { type: "load", session, bundle: screenBundle(screen) },
});
export const removedScreen = (screen: number): SessionOutput => ({
  type: "remove",
  bundle: screenBundle(screen),
});
export const quitting: readonly SessionOutput[] = [
  { type: "send", command: { type: "quit" } },
  { type: "stop_runner" },
];
export const exit = (code: number): SessionOutput => ({ type: "exit", code });

/** A machine whose window is open and whose first session is loaded. */
export function running(interactive = true): Machine {
  const machine = new Machine(interactive);
  machine.feed(hello, windowOpened, ...built(1), started(1), loaded(1));
  return machine;
}
