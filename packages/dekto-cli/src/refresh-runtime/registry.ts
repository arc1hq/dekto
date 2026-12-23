import {
  createSignatureFunctionForTransform,
  getFamilyByID,
  getFamilyByType,
  injectIntoGlobalHook,
  isLikelyComponentType,
  performReactRefresh,
  register,
} from "react-refresh";
import type {
  Factory,
  Graph,
  GraphModule,
  Outcome,
  Registry,
  Reload,
} from "./contract.js";
import { type Effects, trackEffects } from "./effects.js";

// The modules of a development bundle, inside the running engine. A later script runs the
// changed ones again and React's refresh runtime swaps their components in place
// (docs/decisions/HOT-1.md).

/** The code of a module, and the hash it belongs to. */
interface Definition {
  readonly hash: string;
  readonly factory: Factory;
}

/** A script between `begin` and `run`. */
interface Script {
  readonly graph: Graph;
  readonly factories: Map<string, Factory>;
}

/** A module that ran. */
interface Instance {
  /** What it ran as. */
  readonly source: GraphModule;
  readonly module: { exports: unknown };
  /** The components its code named, in order. */
  readonly components: { readonly type: unknown; readonly name: string }[];
  /** What its code started as it ran, which ends with it. */
  readonly effects: Effects;
}

/** An instance and the key of its module. */
type Ran = readonly [key: string, instance: Instance];

/** A build the engine runs, or is about to. */
interface Build {
  readonly entry: string;
  readonly base: number;
  readonly modules: ReadonlyMap<string, GraphModule>;
  /** The code of every module that can still run. */
  readonly definitions: Map<string, Definition>;
  /** Also of packages the build no longer has: if it has one again, that one ran already. */
  readonly instances: Map<string, Instance>;
}

/** A build before it counts. The live one is whole without anything of it. */
interface Draft extends Build {
  /** Every module run for it, in the order they finished. One can be there twice. */
  readonly ran: Ran[];
}

/** Which modules a change replaces, and which of them start the others. */
interface Plan {
  readonly stale: ReadonlySet<string>;
  readonly starts: readonly string[];
}

/** The registry of one engine. */
export function createRegistry(): Registry {
  const devtools: { __REACT_DEVTOOLS_GLOBAL_HOOK__?: object } = {};
  injectIntoGlobalHook(devtools);
  const hook = devtools.__REACT_DEVTOOLS_GLOBAL_HOOK__;
  if (hook === undefined) throw new Error("react-refresh made no hook");

  /**
   * The code of the full script. A later script leaves out every module that is as it was
   * there, also if the engine has a newer version of it by now.
   */
  let original: Map<string, Definition> = new Map();
  let live: Build | null = null;
  let draft: Draft | null = null;
  let script: Script | null = null;
  /** The module whose top level is running. */
  let current: Instance | null = null;
  const followDekto = trackEffects(() => current?.effects);

  /** The exports of `key` in `build`, whose code runs now if it has not yet. */
  function load(build: Build, key: string): unknown {
    return (build.instances.get(key) ?? run(build, key)).module.exports;
  }

  function run(build: Build, key: string): Instance {
    const source = build.modules.get(key);
    const definition = build.definitions.get(key);
    if (source === undefined || definition === undefined)
      throw new Error(`Fast Refresh: the running build has no module ${key}`);
    const instance: Instance = {
      source,
      module: { exports: {} },
      components: [],
      effects: new Set(),
    };
    // Before the code runs: modules that require each other see what is there so far.
    build.instances.set(key, instance);
    const outer = current;
    current = instance;
    try {
      const { module } = instance;
      definition.factory.call(
        module.exports,
        module.exports,
        module,
        (specifier) => {
          const target = Object.hasOwn(source.imports, specifier)
            ? source.imports[specifier]
            : undefined;
          if (target === undefined)
            throw new Error(
              `Fast Refresh: ${key} requires ${specifier}, which its build did not resolve`,
            );
          const running = draft ?? live;
          if (running === null)
            throw new Error("Fast Refresh: the app did not start");
          const exports = load(running, target);
          // Nothing can have a facade of Dekto before it required one.
          if (specifier === "@dekto/core") followDekto(exports);
          return source.nodeImports?.includes(specifier)
            ? asNodeImport(exports)
            : exports;
        },
      );
    } catch (error) {
      // As in a bundle, whoever requires it next runs it again.
      build.instances.delete(key);
      stop([instance]);
      throw error;
    } finally {
      current = outer;
    }
    if (build === draft) draft.ran.push([key, instance]);
    else adopt(build, [[key, instance]]);
    return instance;
  }

  /** Names the components of modules that are part of the live build from now on. */
  function adopt(build: Build, ran: readonly Ran[]): void {
    for (const [type, name] of namesOf(ran)) register(type, name);
    for (const [key, { source }] of ran)
      if (!source.app) {
        // It never runs again, and the code of React and Dekto is large.
        build.definitions.delete(key);
        original.delete(key);
      }
  }

  /** The build `script` makes of the live one. Throws unless every module can run. */
  function draftOf({ graph, factories }: Script): Draft {
    if (live !== null && graph.base !== live.base)
      throw new Error(
        `Fast Refresh: a script for build ${graph.base} cannot refresh build ${live.base}`,
      );
    const modules = new Map(Object.entries(graph.modules));
    if (!modules.has(graph.entry))
      throw new Error(`Fast Refresh: the script has no entry ${graph.entry}`);
    const instances = new Map(
      [...(live?.instances ?? [])].filter(
        ([key, { source }]) => modules.has(key) || !source.app,
      ),
    );
    const definitions = new Map<string, Definition>();
    for (const [key, { hash, imports }] of modules) {
      for (const target of Object.values(imports))
        if (!modules.has(target))
          throw new Error(
            `Fast Refresh: the script has no module ${target}, which ${key} imports`,
          );
      const factory = factories.get(key);
      // The live code first: a module then belongs to the script that brought its text,
      // although every later script has it too.
      const definition = [
        live?.definitions.get(key),
        factory && { hash, factory },
        original.get(key),
      ].find((known) => known?.hash === hash);
      if (definition !== undefined) definitions.set(key, definition);
      else if (instances.get(key)?.source.hash !== hash)
        throw new Error(`Fast Refresh: the script does not define ${key}`);
    }
    const { entry, base } = graph;
    return { entry, base, modules, definitions, instances, ran: [] };
  }

  /** Runs in `next` everything that differs from the live build `before`. */
  function refresh(before: Build, next: Draft): Outcome {
    const changed = [...next.modules].flatMap(([key, module]) => {
      const known = next.instances.get(key)?.source ?? before.modules.get(key);
      return known === undefined || isSame(known, module) ? [] : [key];
    });
    const importers = importersOf(next);
    const replaced = new Set(changed);
    /** Modules that export other components than before, so that their importers count. */
    const passed = new Set<string>();
    let from = changed.filter((key) => next.instances.has(key));
    while (from.length > 0) {
      const plan = planOf(from, next, importers);
      if ("reload" in plan) return plan;
      for (const key of plan.stale) {
        replaced.add(key);
        next.instances.delete(key);
      }
      // What lies between a change and a start runs when that requires it. If nothing does
      // any more, or only a later `import()`, it runs later or never.
      for (const key of plan.starts) load(next, key);
      const names = namesOf(next.ran);
      from = [];
      for (const key of plan.starts) {
        if (key === next.entry || passed.has(key)) continue;
        const exports = exportsOf(next.instances.get(key));
        if (!areComponents(exports))
          return { reload: "no longer exports only components", module: key };
        const old = before.instances.get(key);
        if (old === undefined || sameFamilies(exportsOf(old), exports, names))
          continue;
        passed.add(key);
        // One that ran for this draft has the new exports.
        for (const importer of importers.get(key) ?? [])
          if (
            next.instances.has(importer) &&
            next.instances.get(importer) === before.instances.get(importer)
          )
            from.push(importer);
      }
    }
    return { refreshed: [...replaced], changed: changed.length };
  }

  return {
    hook,
    reg(type, name) {
      current?.components.push({ type, name });
    },
    sig() {
      const reset = current?.source.request === "reset";
      const sign = createSignatureFunctionForTransform();
      return (type, key, forceReset, getCustomHooks) =>
        sign(type, key, reset || forceReset, getCustomHooks);
    },
    begin(graph) {
      script = { graph, factories: new Map() };
    },
    define(key, factory) {
      if (script === null)
        throw new Error(`Fast Refresh: ${key} is defined outside a script`);
      script.factories.set(key, factory);
    },
    run() {
      if (draft !== null)
        throw new Error("Fast Refresh: a script is running already");
      const ready = script;
      script = null;
      if (ready === null) throw new Error("Fast Refresh: no script to run");
      const next = draftOf(ready);
      draft = next;
      // A module of the draft starts its timers and listeners beside those of the live
      // module it replaces, which must keep them for as long as the draft can be dropped.
      // Nothing can fire meanwhile: from here to the end all is one synchronous call, and
      // the engine runs timers, events and promise callbacks after the script.
      let outcome: Outcome | null = null;
      try {
        if (live === null) {
          load(next, next.entry);
          outcome = { loaded: next.instances.size };
        } else outcome = refresh(live, next);
      } finally {
        draft = null;
        // One that threw stopped its own effects.
        if (outcome === null || "reload" in outcome)
          stop(next.ran.map(([, instance]) => instance));
      }
      if (!("reload" in outcome)) {
        // Also the first run of a module that had to run twice for this draft.
        const ran = [...(live?.instances ?? []), ...next.ran];
        stop(
          ran.flatMap(([key, instance]) =>
            next.instances.get(key) === instance ? [] : [instance],
          ),
        );
        if (live === null) original = new Map(next.definitions);
        live = next;
        adopt(next, next.ran);
        // After the old effects ended: what React runs now can start some of its own.
        performReactRefresh();
      }
      return JSON.stringify(outcome);
    },
  };
}

/** Ends what modules that no build has any more started as they ran. */
function stop(instances: readonly Instance[]): void {
  for (const { effects } of instances) for (const end of effects) end();
}

/**
 * Climbs from each module of `from` through its importers to the nearest ones that can run
 * again without theirs: those that export only components, which React swaps wherever they
 * are, and the entry, whose `render` updates the window's root.
 */
function planOf(
  from: readonly string[],
  { entry, modules, instances }: Build,
  importers: ReadonlyMap<string, readonly string[]>,
): Plan | Reload {
  const stale = new Set(from);
  const starts: string[] = [];
  // Visits what it adds, too.
  for (const key of stale) {
    const module = modules.get(key);
    if (!module?.app) return { reload: "is not part of the app", module: key };
    if (module.request === "reload")
      return { reload: "asks for a reload", module: key };
    if (key === entry || areComponents(exportsOf(instances.get(key))))
      starts.push(key);
    else
      for (const importer of importers.get(key) ?? [])
        if (instances.has(importer)) stale.add(importer);
  }
  return { stale, starts };
}

function importersOf({ modules }: Build): ReadonlyMap<string, string[]> {
  const importers = new Map<string, string[]>();
  for (const [key, { imports }] of modules)
    for (const target of Object.values(imports)) {
      const known = importers.get(target);
      if (known === undefined) importers.set(target, [key]);
      else known.push(key);
    }
  return importers;
}

/**
 * What a `require` gives instead of `exports` so that the code around it, which takes the
 * `default` of exports that say `__esModule`, gets all of them. It is what esbuild's bundle
 * makes there: the prototype, getters for the rest, and `exports` as `default`.
 */
function asNodeImport(exports: unknown): unknown {
  // Of any others, the code takes all by itself.
  if (!Object(exports).__esModule) return exports;
  const from = exports as Readonly<Record<string, unknown>>;
  const copy = Object.create(Object.getPrototypeOf(from), {
    default: { value: from, enumerable: true },
  });
  for (const name of Object.getOwnPropertyNames(from))
    if (name !== "default")
      Object.defineProperty(copy, name, {
        get: () => from[name],
        enumerable: Object.prototype.propertyIsEnumerable.call(from, name),
      });
  return copy;
}

/** Whether a module can stay as it is: its code, and the modules its imports mean. */
function isSame(before: GraphModule, after: GraphModule): boolean {
  const imports = Object.entries(after.imports);
  return (
    before.hash === after.hash &&
    // One whose import turned from CommonJS into an ES module, or back, got the other kind.
    String(before.nodeImports) === String(after.nodeImports) &&
    imports.length === Object.keys(before.imports).length &&
    imports.every(([specifier, target]) => before.imports[specifier] === target)
  );
}

/**
 * A name for every component of `ran` that React could have to swap: the one its own module
 * gives it, or else the export it is. oxc names no `export default memo(…)` in a file whose
 * name has a small initial. Functions that are no component get one too, which does nothing.
 *
 * Packages come first. An app's `export { Text as default } from "@dekto/core"` would else name
 * Dekto's component after the app's file, and with another default export there, every `Text`
 * of the app would become that.
 */
function namesOf(ran: readonly Ran[]): ReadonlyMap<unknown, string> {
  const names = new Map<unknown, string>();
  const add = (type: unknown, name: string) => {
    if (
      !names.has(type) &&
      (typeof type === "function" || isLikelyComponentType(type))
    )
      names.set(type, name);
  };
  for (const [key, instance] of ran)
    if (!instance.source.app)
      for (const [name, type] of exportsOf(instance))
        if (isLikelyComponentType(type)) add(type, `${key} export ${name}`);
  for (const [key, { components }] of ran)
    for (const { type, name } of components) add(type, `${key} ${name}`);
  for (const [key, instance] of ran)
    if (instance.source.app)
      for (const [name, type] of exportsOf(instance))
        add(type, `${key} export ${name}`);
  return names;
}

/** What a module exports, by name. `module.exports = Button` is one export without a name. */
function exportsOf(instance: Instance | undefined): Map<string, unknown> {
  const exports = instance?.module.exports;
  if (typeof exports !== "object" || exports === null)
    return new Map([["", exports]]);
  return new Map(
    Object.keys(exports)
      .filter((name) => name !== "__esModule")
      .map((name) => [name, exportOf(exports, name)]),
  );
}

/**
 * An ES module's export is a getter, which throws while the module it comes from has not got
 * that far: modules that import each other finish one before the other. It is no component
 * then. Neither is a getter of a CommonJS module, which is not called: some packages warn
 * there that an export will go.
 */
function exportOf(exports: object, name: string): unknown {
  const readable = exports as Readonly<Record<string, unknown>>;
  if (
    readable.__esModule !== true &&
    Object.getOwnPropertyDescriptor(exports, name)?.get !== undefined
  )
    return undefined;
  try {
    return readable[name];
  } catch {
    return undefined;
  }
}

function areComponents(exports: ReadonlyMap<string, unknown>): boolean {
  return exports.size > 0 && [...exports.values()].every(isLikelyComponentType);
}

/**
 * Whether each export is a newer version of the component it was. If not, a module that has
 * the old exports would go on showing, say, what the default export used to be.
 */
function sameFamilies(
  before: ReadonlyMap<string, unknown>,
  after: ReadonlyMap<string, unknown>,
  names: ReadonlyMap<unknown, string>,
): boolean {
  return (
    before.size === after.size &&
    [...after].every(([name, type]) => {
      const family =
        getFamilyByType(type) ?? getFamilyByID(names.get(type) ?? "");
      return (
        family !== undefined && family === getFamilyByType(before.get(name))
      );
    })
  );
}
