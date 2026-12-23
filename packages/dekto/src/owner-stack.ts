/**
 * React's `captureOwnerStack`, which the host config hands over in development: so this
 * module, and the style code that uses it, import nothing at run time.
 */
let captureOwnerStack: (() => string | null) | null = null;

/** Development only: where {@link withOwnerStack} reads the owner stack from. */
export function readOwnerStacksWith(capture: () => string | null): void {
  captureOwnerStack = capture;
}

/** Errors that carry the owner stack already: one can pass more than one place that adds it. */
const extended = /* @__PURE__ */ new WeakSet<object>();

/**
 * Development only: a prop Dekto refuses was written in the app, but only React and Dekto
 * are on the stack when Dekto checks it, while a component renders or a host element is made
 * or updated, and React's component stack names components without their places. React knows
 * where each element up to the app was created; this puts that owner stack after `error`'s
 * own, so `dekto dev` shows the app's place first. Returns `error`.
 */
export function withOwnerStack<Thrown>(error: Thrown): Thrown {
  if (
    captureOwnerStack === null ||
    !(error instanceof Error) ||
    typeof error.stack !== "string" ||
    extended.has(error)
  )
    return error;
  // React starts it with the host element's own name, a line without a place: `at Text`,
  // or `at Text (<anonymous>)` in an engine whose frames all have one.
  const owners = captureOwnerStack()
    ?.split("\n")
    .filter(
      (line) =>
        line.trim() !== "" &&
        !/^\s*at [\w$.]+(?: \(<anonymous>\))?$/.test(line),
    );
  if (owners?.length) {
    error.stack = `${error.stack.trimEnd()}\n${owners.join("\n")}`;
    extended.add(error);
  }
  return error;
}
