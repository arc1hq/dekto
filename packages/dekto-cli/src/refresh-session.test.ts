import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, onTestFinished, test } from "vitest";
import { ErrorScreen } from "./error-screen.js";
import { buildFailure } from "./mapped-error.js";
import { missing, RUNNER } from "./real-runner.test-helper.js";
import { RefreshApp } from "./refresh-app.test-helper.js";
import type { RefreshScript } from "./refresh-link.js";
import { startRunner } from "./runner-process.js";
import {
  advance,
  initialState,
  SETTLE_SCRIPT,
  type SessionInput,
  type SessionOutput,
  type SessionState,
} from "./session.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// What the command says of a refresh against what the app did: the state machine with the real
// headless runner, Dekto's real renderer and scripts of the real linker. `dev.ts` is left out,
// and so is its clock: a test says when the time of a refresh is over.

/** An app whose `@dekto/core` and `react` the error screen is built with. */
const COUNTER = fileURLToPath(
  new URL("../../../examples/counter", import.meta.url),
);

/** What happened, in order, with a word for its kind. */
type Event =
  | `print: ${string}`
  | `console: ${string}`
  | `failure: ${string}`
  | "error screen asked for"
  | "error screen up"
  | `send ${"load" | "refresh"} ${string}`
  | `notice ${number}: ${string}`;

class DevRun {
  readonly events: Event[] = [];
  readonly #directory = temporaryDirectory();
  readonly #screen = new ErrorScreen({
    app: COUNTER,
    entry: join(COUNTER, "src/index.tsx"),
  });
  readonly #expires: boolean;
  readonly #ended = Promise.withResolvers<SessionInput>();
  readonly #runner = startRunner(RUNNER, ["--dev"], (input) => {
    if (input.type !== "runner_line") this.#ended.resolve(input);
    this.feed(input);
  });
  #state: SessionState = initialState({
    entry: "src/index.tsx",
    runnerPath: RUNNER,
    dekto: null,
    needs: new Map(),
    interactive: true,
  });
  #build = 0;
  /** Looks at the events again. */
  #look = () => {};

  /** With `expires` the time of every refresh is over as soon as it is sent. */
  constructor(expires = false) {
    this.#expires = expires;
    writeFileSync(this.#path("settle"), SETTLE_SCRIPT);
    onTestFinished(() => {
      this.#runner.kill();
      return this.#screen.dispose();
    });
  }

  /** A build whose patch, unless it is the first, is `script`. */
  save({ script }: RefreshScript): void {
    this.#build += 1;
    const build = this.#build;
    const bundle = this.#path(`app.${build}`);
    const patch = this.#path(`patch.${build}`);
    // The full script of a later build is not at hand: `later` stands for it.
    writeFileSync(bundle, build === 1 ? script : 'console.log("later");');
    writeFileSync(patch, script);
    this.feed({ type: "build_started", build });
    this.feed({
      type: "build_succeeded",
      build,
      bundle,
      assets: null,
      milliseconds: 1,
      warnings: [],
      refresh:
        build === 1
          ? { reload: null }
          : {
              bundle: patch,
              base: 1,
              bytes: script.length,
              settle: this.#path("settle"),
            },
    });
  }

  /** A build that fails. */
  fail(message: string): void {
    this.#build += 1;
    const build = this.#build;
    this.feed({ type: "build_started", build });
    const errors = [buildFailure(message)];
    this.feed({ type: "build_failed", build, errors });
  }

  feed(input: SessionInput): void {
    const { state, outputs } = advance(this.#state, input);
    this.#state = state;
    for (const output of outputs) this.#perform(output);
    if (
      input.type === "runner_line" &&
      input.line.includes('"type":"loaded"') &&
      state.running?.kind === "screen"
    )
      this.events.push("error screen up");
    this.#look();
  }

  /** Waits for `event` and returns everything up to it since the last call. */
  async until(event: Event): Promise<readonly Event[]> {
    const { promise, resolve } = Promise.withResolvers<void>();
    this.#look = () => {
      if (this.events.includes(event)) resolve();
    };
    this.#look();
    await Promise.race([
      promise,
      this.#ended.promise.then((input) => {
        throw new Error(
          `no ${event} in ${JSON.stringify(this.events)}: ${JSON.stringify(input)}`,
        );
      }),
    ]);
    return this.events.splice(0, this.events.indexOf(event) + 1);
  }

  #path(name: string): string {
    return join(this.#directory, `${name}.js`);
  }

  #perform(output: SessionOutput): void {
    switch (output.type) {
      case "send": {
        const { command } = output;
        if (command.type === "notice")
          this.events.push(`notice ${command.session}: ${command.text ?? ""}`);
        else if (command.type !== "quit") {
          const { bundle } = command;
          const name = bundle.slice(this.#directory.length + 1, -3);
          // How often the settle script is asked depends on what else the engine has to do.
          if (name !== "settle")
            this.events.push(`send ${command.type} ${name}`);
        }
        this.#runner.send(command);
        break;
      }
      case "print":
      case "print_error":
        this.events.push(`print: ${output.text}`);
        break;
      case "show_console":
        this.events.push(`console: ${output.text}`);
        break;
      case "show_failure": {
        const { line } = output;
        const text = line.type === "stopped" ? line.detail : line.message;
        this.events.push(`failure: ${text}`);
        break;
      }
      case "build_screen":
        this.events.push("error screen asked for");
        void this.#buildScreen(output.screen);
        break;
      case "start_refresh_timer":
        if (this.#expires) {
          const { refresh } = output;
          queueMicrotask(() => this.feed({ type: "refresh_expired", refresh }));
        }
        break;
    }
  }

  async #buildScreen(screen: number): Promise<void> {
    const script = await this.#screen.build({ problems: [], omitted: 0 });
    const bundle = this.#path(`error.${screen}`);
    writeFileSync(bundle, script);
    this.feed({ type: "screen_built", screen, bundle });
  }
}

const BUILT = "print: Built src/index.tsx in 1 ms.";

const ENTRY = `
  import { render } from "@dekto/core";
  import { App } from "./app";
  render(<App />);`;

/**
 * A component that says `label` and how many were mounted before it in its engine, with `inside`
 * in its body and `outside` around it.
 */
const app = (label: string, inside = "", outside = "") => `
  import { Text } from "@dekto/core";
  import { useEffect, useLayoutEffect, useState } from "react";
  ${outside}
  export function App() {
    const [mount] = useState(() => {
      globalThis.mounts = (globalThis.mounts ?? 0) + 1;
      return globalThis.mounts;
    });
    ${inside}
    console.log("${label}, mount " + mount);
    return <Text>${label}</Text>;
  }`;

/**
 * Tasks that are queued before what React queues. There are so many that another refresh comes
 * while most still wait: the engine runs one task, then looks for a refresh.
 */
const BUSY =
  "for (let task = 0; task < 50_000; task += 1) setImmediate(() => {});";

const REFRESHED = "print: Refreshed src/app.tsx.";

describe.skipIf(missing)("in the real runner", () => {
  /** The app `one`, loaded, and the scripts of `edits` of its component. */
  async function start(edits: readonly string[], expires = false) {
    const [full, ...patches] = await RefreshApp.scripts(
      { "src/index.tsx": ENTRY, "src/app.tsx": app("one") },
      ...edits.map((source) => ({ "src/app.tsx": source })),
    );
    const run = new DevRun(expires);
    run.save(full);
    await run.until("print: Loaded src/index.tsx.");
    // React renders in a task of its own, after the script.
    await run.until("console: one, mount 1");
    return { run, patches };
  }

  test("a save that works keeps the state of the app, and that is said once", async () => {
    const { run, patches } = await start([
      app("two"),
      app("three", "useEffect(() => {}, []);", BUSY),
    ]);
    for (const [index, patch] of patches.entries()) {
      run.save(patch);
      expect(await run.until(REFRESHED)).toEqual([
        BUILT,
        `send refresh patch.${index + 2}`,
        // React's refresh runtime mounts a component anew whose hooks are others.
        ["console: two, mount 1", "console: three, mount 2"][index],
        REFRESHED,
      ]);
    }
  });

  test.each([
    ["a render", 'throw new Error("broken");', ""],
    [
      "a layout effect",
      'useLayoutEffect(() => { throw new Error("broken"); });',
      "",
    ],
    ["an effect", 'useEffect(() => { throw new Error("broken"); });', ""],
    ["a render behind other tasks", 'throw new Error("broken");', BUSY],
    ["a module", "", 'throw new Error("broken");'],
    [
      "a task of a module",
      "",
      'setImmediate(() => { throw new Error("broken"); });',
    ],
    ["a promise of a module", "", 'void Promise.reject(new Error("broken"));'],
  ])(
    "an error in %s is shown in place of success, and the fix is a load",
    async (_where, inside, outside) => {
      const { run, patches } = await start([
        app("two", inside, outside),
        app("three"),
      ]);
      const [broken, fixed] = patches;
      if (broken === undefined || fixed === undefined)
        throw new Error("no patches");
      run.save(broken);
      const events = await run.until("error screen up");
      expect(events).toContain("send refresh patch.2");
      expect(
        events.filter((event) => !/^(console|send):? /.test(event)),
      ).toEqual([
        BUILT,
        "failure: Error: broken",
        "error screen asked for",
        "error screen up",
      ]);
      run.save(fixed);
      expect(
        await run.until("print: Reloaded src/index.tsx: it was not running."),
      ).toEqual([
        BUILT,
        "send load app.3",
        "console: later",
        "print: Reloaded src/index.tsx: it was not running.",
      ]);
    },
  );

  test("a build that fails is said over the app that runs on until the fix", async () => {
    const { run, patches } = await start([app("two")]);
    const [fixed] = patches;
    if (fixed === undefined) throw new Error("no patch");
    run.fail("Expected expression");
    run.save(fixed);
    // Whatever the runner did not take would be a line of its own between these.
    expect(await run.until(REFRESHED)).toEqual([
      "print: The build failed. The app keeps running; waiting for a fix.",
      "notice 1: Build failed: Expected expression",
      BUILT,
      "send refresh patch.3",
      "notice 1: ",
      "console: two, mount 1",
      REFRESHED,
    ]);
  });

  test("a tree that the window refuses ends at the error screen, also after a success", async () => {
    const { run, patches } = await start([
      `import { View } from "@dekto/core";
       const nested = (depth) => <View>{depth > 0 ? nested(depth - 1) : null}</View>;
       export const App = () => nested(256);`,
    ]);
    const [deep] = patches;
    if (deep === undefined) throw new Error("no patch");
    run.save(deep);
    const events = await run.until("error screen up");
    // JavaScript does not wait for the window, so nothing orders this against the success.
    expect(events).toContainEqual(expect.stringMatching(/^failure: op .*256/));
    expect(
      events.filter((event) => event === "error screen asked for"),
    ).toHaveLength(1);
  });

  test("a patch that never ends is replaced by a load of the whole build", async () => {
    const { run, patches } = await start([app("two", "", "for (;;);")], true);
    const [endless] = patches;
    if (endless === undefined) throw new Error("no patch");
    run.save(endless);
    const reloaded =
      "print: Reloaded src/index.tsx: it did not answer within 2 seconds.";
    expect(await run.until(reloaded)).toEqual([
      BUILT,
      "send refresh patch.2",
      "send load app.2",
      "console: later",
      reloaded,
    ]);
  });
});
