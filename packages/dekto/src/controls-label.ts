import { createElement, type ReactNode } from "react";
import { Text } from "./components.js";
import type { StyleInput, TextStyle } from "./style.js";

/**
 * Internal: a control's label children, in one Text when they are plain text: every child a
 * string or a number, at any array depth, apart from the holes React skips (null, undefined
 * and booleans), and at least one of them. That is the tree an app's own `<Text>` child
 * gives, so `<Switch>Lamp {count}</Switch>` looks, sits and is named as
 * `<Switch><Text>Lamp {count}</Text></Switch>` is. Any other children are returned as they
 * are: a View still refuses raw text beside an element, as it does everywhere. `style` is
 * the Text's.
 */
export function textLabel(
  children: ReactNode,
  style?: StyleInput<TextStyle>,
): ReactNode {
  return plainText(children) === true
    ? createElement(Text, style === undefined ? null : { style }, children)
    : children;
}

/** True for some text and nothing else, false for anything else, undefined for holes only. */
function plainText(child: unknown): boolean | undefined {
  if (typeof child === "string" || typeof child === "number") return true;
  if (child === null || child === undefined || typeof child === "boolean")
    return undefined;
  if (!Array.isArray(child)) return false;
  let text: boolean | undefined;
  for (const nested of child) {
    const found = plainText(nested);
    if (found === false) return false;
    if (found) text = true;
  }
  return text;
}
