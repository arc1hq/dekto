// What a linked development script says to the registry in the engine, and what the registry
// answers (docs/decisions/HOT-1.md). A script is
//
//   __dektoHot.begin(graph);
//   __dektoHot.define("src/app.tsx", function (exports, module, require) { … });
//   __dektoHot.run();
//
// and its value is what `run` returns: an `Outcome` as JSON.

/** One module of a build. */
export interface GraphModule {
  /** Differs if the file's text or its compiled code does. */
  readonly hash: string;
  /** The key of the module each specifier of the code means. */
  readonly imports: Readonly<Record<string, string>>;
  /**
   * The specifiers of CommonJS modules this one imports as an ES module of Node does: the
   * default import is all of `module.exports`, also if those say `__esModule`. The app's
   * bundle has it so, and the code of the module alone cannot: it only requires.
   */
  readonly nodeImports?: readonly string[];
  /** The app's own file. No other module ever runs twice. */
  readonly app?: boolean;
  /** What a `// @refresh` comment of the file asks for. */
  readonly request?: "reset" | "reload";
}

/** Every module of a build, whether the script defines it or not. */
export interface Graph {
  /** The key of the module that starts the app. */
  readonly entry: string;
  /** The build whose full script the engine started with; a full script names its own. */
  readonly base: number;
  /** By key, which is the name people read: the path from the app's directory. */
  readonly modules: Readonly<Record<string, GraphModule>>;
}

/** The code of a module. Its `this` is `exports`. */
export type Factory = (
  exports: unknown,
  module: { exports: unknown },
  require: (specifier: string) => unknown,
) => void;

/** Why a build cannot refresh the app and has to be loaded whole. */
export interface Reload {
  /** Words that follow the name in `module`. */
  readonly reload: string;
  /** The module, or the other thing, that it is about. */
  readonly module: string;
}

/** What became of a script that did not throw. */
export type Outcome =
  /** The app started, with this many modules. */
  | { readonly loaded: number }
  /**
   * The app goes on with the new code. These modules were replaced: first the `changed`
   * ones, which differ from what the engine had, then those that ran again because they use
   * one. Empty if nothing differs. A changed module that nothing has needed yet is in the
   * list too, and runs once something does.
   */
  | { readonly refreshed: readonly string[]; readonly changed: number }
  /** Nothing was taken over, and the build needs a full load. */
  | Reload;

/** The global `__dektoHot`. No member uses `this`. */
export interface Registry {
  /** The DevTools hook React's reconciler gives its refresh functions to as it starts. */
  readonly hook: object;
  /** `$RefreshReg$` of the code: names a component of the module that is running. */
  reg(type: unknown, name: string): void;
  /** `$RefreshSig$` of the code: what signs a component with its hooks. */
  sig(): import("react-refresh").Signature;
  /** Starts a script, and forgets one that did not get as far as `run`. */
  begin(graph: Graph): void;
  /**
   * Gives the code of a module of the graph. A full script defines every one, a later script
   * at least those whose hash is not the one they had in the full script.
   */
  define(key: string, factory: Factory): void;
  /**
   * Runs what the script changes and returns an {@link Outcome} as JSON.
   *
   * All of the script counts or none: if it is incomplete or is for another full script, or
   * if a module throws, this throws and every module, and React, stay with the code they had.
   * What a module did to the world outside before that, a call of `render` included, is done,
   * but for the timers it started and the listeners it gave Dekto's facades: those end with
   * the module, be it dropped with its script, replaced or left out by a later one.
   */
  run(): string;
}
