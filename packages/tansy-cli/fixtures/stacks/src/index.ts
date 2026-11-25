import { fail } from "./odd (name)/fail.ts";

// Each case runs in a task of its own, so the engine reports every error by itself.

// biome-ignore lint/security/noGlobalEval: two cases capture frames of evaluated code.
const evaluate = eval;

const cases: Record<string, () => unknown> = {
  "a (named) function"() {
    fail("a (named) function");
  },
  arrow: () => fail("arrow"),
  native: () => [1].map(() => fail("native")),
  evaluated: () =>
    evaluate("(function inner() { throw Error('evaluated') })()"),
  "syntax error": () => evaluate("let 1 = 2"),
  async async() {
    await null;
    fail("async");
  },
  async "async caller"() {
    async function inner() {
      await null;
      fail("async caller");
    }
    await inner();
  },
  // esbuild leaves regular expressions and tagged templates in UTF-8, so on this line the
  // bytes before the call outnumber the UTF-16 units.
  "non-ASCII line": () =>
    /日é😀/u.test(String.raw`\日é😀${fail("non-ASCII line")}`),
  "two on a line": () => [fail, fail].map((each) => each("two on a line")),
  // esbuild's own helper, which calls the module, has no mapping.
  "no mapping": () => require("./module.cjs"),
  "field initialiser": () => new Thrower(),
  "template line": () => `one
two ${fail("template line")}`,
  "proxy trap": () => new Proxy({}, { get: () => fail("proxy trap") }).any,
  "a string": () => {
    throw "a string";
  },
  "console error": () => console.error("failed:", new Error("console error")),
  "console object": () => console.warn({ error: new Error("console object") }),
};

class Thrower {
  readonly field = fail("field initialiser");
}

for (const run of Object.values(cases)) setImmediate(run);
