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
export function stylesEqual(left: Style, right: Style): boolean {
  return equalValue(left, right);
}
