import type { Style } from "./protocol.js";

/** Normalized wire values contain only primitives, fixed tuples and lengths. */
function equalValue(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (
    typeof left !== "object" ||
    left === null ||
    typeof right !== "object" ||
    right === null
  )
    return false;
  const keys = Object.keys(left);
  return (
    keys.length === Object.keys(right).length &&
    keys.every((key) =>
      equalValue(Reflect.get(left, key), Reflect.get(right, key)),
    )
  );
}
/** Whether two normalized styles are the same declaration; undefined is one that sets nothing. */
export function stylesEqual(
  left: Style | undefined,
  right: Style | undefined,
): boolean {
  return equalValue(left, right);
}
