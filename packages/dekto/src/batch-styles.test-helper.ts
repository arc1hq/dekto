import type { Rgba } from "./contrast.test-helper.js";
import type { Batch, ColorValue, Props, SystemColor } from "./protocol.js";

/**
 * Readers of the Views and Texts a sequence of batches creates, the style each holds
 * after them and the colours a window draws for it, for tests that check which nodes a
 * component creates and which colours it draws. Dev-only: nothing in the package entry
 * reaches this file.
 */

/**
 * The system colours Dekto's own components name, as native draws them where AppKit
 * cannot be asked (dekto-gpui `system_colors::measured`).
 */
const NAMED: Record<"light" | "dark", Partial<Record<SystemColor, Rgba>>> = {
  light: {
    accent: [0, 122, 255, 255],
    accent_pressed: [0, 110, 230, 255],
    control_background: [255, 255, 255, 255],
    destructive: [255, 56, 60, 255],
    fill: [0, 0, 0, 20],
    label: [0, 0, 0, 216],
    selected_label: [255, 255, 255, 255],
    selection: [0, 100, 225, 255],
    secondary_label: [0, 0, 0, 127],
    tertiary_label: [0, 0, 0, 66],
    text_background: [255, 255, 255, 255],
    window_background: [255, 255, 255, 255],
  },
  dark: {
    accent: [0, 122, 255, 255],
    accent_pressed: [26, 135, 255, 255],
    control_background: [30, 30, 30, 255],
    destructive: [255, 66, 69, 255],
    fill: [255, 255, 255, 20],
    label: [255, 255, 255, 216],
    selected_label: [255, 255, 255, 255],
    selection: [0, 89, 209, 255],
    secondary_label: [255, 255, 255, 140],
    tertiary_label: [255, 255, 255, 63],
    text_background: [30, 30, 30, 255],
    window_background: [30, 30, 30, 255],
  },
};

/** The one colour a window in `scheme` draws for a declared `color`; no scheme is Light. */
export function drawnColor(
  color: ColorValue,
  scheme: "light" | "dark" | null,
): Rgba {
  if (typeof color === "string") {
    const named = NAMED[scheme ?? "light"][color];
    if (!named) throw new Error(`no value is written here for ${color}`);
    return named;
  }
  const [red, green, blue, alpha] =
    color.length === 8 && scheme === "dark" ? color.slice(4) : color;
  if (
    red === undefined ||
    green === undefined ||
    blue === undefined ||
    alpha === undefined
  )
    throw new Error(`not a colour: ${color}`);
  return [red, green, blue, alpha];
}

/** The properties of a style, a chevron and a split that take a {@link ColorValue}. */
const COLOR_KEYS: ReadonlySet<string> = new Set([
  "background",
  "border_color",
  "color",
  "divider_color",
  "inactive_color",
  "text_decoration_color",
]);

/**
 * `value`, props or a style or any object of them, with every such colour replaced by
 * the one a window in `scheme` draws, so a test states what a reader sees there.
 */
export function drawnIn<Value>(
  value: Value,
  scheme: "light" | "dark" | null,
): Value {
  return JSON.parse(JSON.stringify(value), (key, member) =>
    COLOR_KEYS.has(key) && member !== null
      ? drawnColor(member, scheme)
      : member,
  );
}

/** A created View or Text and the props it was created with. */
export type Creation = { id: number; props: Props };

/** Every created View or Text of `batches`, in creation order, with its props. */
export function created(batches: (Batch | undefined)[]): Creation[] {
  const found: Creation[] = [];
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "create") continue;
      const props =
        "view" in op.kind
          ? op.kind.view
          : "text" in op.kind
            ? op.kind.text
            : undefined;
      if (props) found.push({ id: op.id, props });
    }
  return found;
}

/** Every created View of `batches`, in creation order, with its props. */
export function createdViews(batches: (Batch | undefined)[]): Creation[] {
  const found: Creation[] = [];
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if (op.op === "create" && "view" in op.kind)
        found.push({ id: op.id, props: op.kind.view });
  return found;
}

/** A node's declared style. */
export type Style = Props["style"];

/** Every node's style after `batches`: its create style, then each patch's. */
export function currentStyles(
  batches: (Batch | undefined)[],
): Map<number, Style> {
  const found = new Map<number, Style>();
  for (const node of created(batches)) found.set(node.id, node.props.style);
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "patch" || op.props.style === undefined) continue;
      const change = op.props.style;
      if (change === "reset") found.set(op.id, undefined);
      else if (change !== "keep") found.set(op.id, change.set);
    }
  return found;
}

/** Created Views and Texts of `batches` whose accessibility role is `role`, in creation order. */
export function withRole(
  batches: (Batch | undefined)[],
  role: string,
): Creation[] {
  return created(batches).filter(
    (node) => node.props.accessibility?.role === role,
  );
}

/** Each node's children after `batches`, in order. */
export function childrenOf(
  batches: (Batch | undefined)[],
): Map<number, number[]> {
  const children = new Map<number, number[]>();
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "append" && op.op !== "insert") continue;
      const list = children.get(op.parent) ?? [];
      const at = op.op === "insert" ? list.indexOf(op.before) : list.length;
      list.splice(at, 0, op.child);
      children.set(op.parent, list);
    }
  return children;
}
