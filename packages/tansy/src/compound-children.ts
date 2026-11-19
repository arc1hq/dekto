/**
 * Internal: the checks shared by components whose children are `<Component>.Item`
 * elements carrying a string or number value (Picker, RadioGroup).
 */

/**
 * Throws `${component} value must be a string or finite number` unless `value` is a
 * string or a finite number.
 */
export function validateItemValue(value: unknown, component: string): void {
  if (
    typeof value !== "string" &&
    !(typeof value === "number" && Number.isFinite(value))
  )
    throw new TypeError(`${component} value must be a string or finite number`);
}

/**
 * Throws `message` for a function or symbol child, including inside nested arrays.
 * React's Children visitor silently ignores both, so without this check a choice
 * written as one would be lost rather than reported.
 */
export function checkChildTypes(child: unknown, message: string): void {
  if (Array.isArray(child)) {
    for (const nested of child) checkChildTypes(nested, message);
  } else if (typeof child === "function" || typeof child === "symbol") {
    throw new TypeError(message);
  }
}
