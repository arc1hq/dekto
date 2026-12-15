import { createContext, runInContext } from "node:vm";
import { refreshRuntime } from "./refresh-app.test-helper.js";
import type { Graph, GraphModule } from "./refresh-runtime/contract.js";

// The registry of a development bundle alone, with scripts written by hand.

/** Modules by key. `imports` maps a specifier to a key; `code` is the module's. */
export type Modules = Readonly<
  Record<string, Partial<GraphModule> & { readonly code?: string }>
>;

/** An engine with nothing but the registry, `log` and `globals`. */
export async function engine(globals: Readonly<Record<string, unknown>> = {}) {
  const logged: unknown[] = [];
  const context = createContext({
    ...globals,
    log: (value: unknown) => logged.push(value),
  });
  runInContext(await refreshRuntime(), context);
  return {
    /** The value of a script, which is called `name` in stacks. */
    evaluate(script: string, name = "script"): unknown {
      return runInContext(script, context, { filename: name });
    },
    takeLog: () => logged.splice(0),
  };
}

/** A script for `modules`, which are all the app's own and hashed by their code. */
export function scriptOf(
  modules: Modules,
  change: Partial<Graph> = {},
): string {
  const graph: Graph = {
    entry: "entry",
    base: 1,
    modules: Object.fromEntries(
      Object.entries(modules).map(([key, { code, ...module }]) => [
        key,
        { hash: code ?? "", imports: {}, app: true, ...module },
      ]),
    ),
    ...change,
  };
  const definitions = Object.entries(modules).flatMap(([key, { code }]) =>
    code === undefined
      ? []
      : [
          `__dektoHot.define(${JSON.stringify(key)}, function (exports, module, require) { ${code} });`,
        ],
  );
  return `__dektoHot.begin(${JSON.stringify(graph)});${definitions.join("")}__dektoHot.run();`;
}

/** An entry that logs what its one import exports. */
export const PLAIN: Modules = {
  entry: {
    imports: { "./part": "part" },
    code: 'log("entry " + require("./part").value);',
  },
  part: { code: "exports.value = 1;" },
};
