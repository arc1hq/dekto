import type {
  Accessibility,
  AccessibilityRole,
  AccessibilityState,
  AccessibilityValue,
} from "./protocol.js";
import { spokenText } from "./wire-text.js";

/**
 * React Native-shaped accessibility props shared by View, Text, Pressable, TextInput,
 * Image, ScrollView and List wrapper rows. They merge into one wire `accessibility`
 * declaration that affects neither layout nor paint. `tooltip` travels in it too.
 *
 * Where an alias pair is set, the ARIA name wins: `aria-label` over
 * `accessibilityLabel`, `aria-hidden` over `accessibilityElementsHidden`. A pair member
 * that is `undefined` does not count as set.
 *
 * Each text (label, hint, tooltip, value text) is app data, so it is repaired rather
 * than refused: a lone surrogate becomes U+FFFD and text over 4096 UTF-8 bytes is cut
 * on a code point. A label, hint or tooltip that untyped code (`any`, JSON) passes as
 * a number or bigint is spoken as `String()` writes it; `0`, `NaN` and `0n` mean none,
 * like an empty string. A boolean, a symbol or a plain object there, and a value text
 * that is not a string, throws a TypeError at render that names the prop, where an
 * error boundary above can recover; a function or an array throws there too, with a
 * TypeError that names no prop.
 *
 * An `accessibilityRole` outside the catalogue, an `accessibilityState` that is not an
 * object (a falsy one declares nothing), and a state field of the wrong type also throw a TypeError at render that
 * names the prop. A null state field means "not declared", as `undefined` does.
 */
export interface AccessibilityProps {
  /**
   * Overrides the implicit role; `"none"` removes the node from the semantic tree.
   * `"searchbox"` is a TextInput's alone: render a SearchField for a search field.
   */
  accessibilityRole?: Exclude<AccessibilityRole, "searchbox">;
  /** Announces value.text changes through native live-region support. */
  accessibilityLiveRegion?: "polite" | "assertive";
  /** Accessible name, cut to 4096 UTF-8 bytes; empty means none. */
  accessibilityLabel?: string;
  /** Alias of `accessibilityLabel` that takes precedence over it. */
  "aria-label"?: string;
  /** What acting on the node does, cut to 4096 UTF-8 bytes; empty means none. */
  accessibilityHint?: string;
  /**
   * Text native shows in a tooltip while the pointer rests on the node, cut to 4096
   * UTF-8 bytes; empty means none.
   */
  tooltip?: string;
  /**
   * The control's current value as assistive technology reads it, such as a combobox's
   * chosen item; `text` is cut to 4096 UTF-8 bytes and empty means none. Numeric
   * now/min/max must all be supplied, finite, safe in magnitude and ordered.
   */
  accessibilityValue?: AccessibilityValue;
  /**
   * Declared widget state. Absent or null `selected`, `checked` and `expanded` mean
   * "not applicable"; a present one must be a boolean (`checked` may be `"mixed"`).
   */
  accessibilityState?: AccessibilityState;
  /** Hides this node and its subtree from assistive technology only. */
  accessibilityElementsHidden?: boolean;
  /** Alias of `accessibilityElementsHidden` that takes precedence over it. */
  "aria-hidden"?: boolean;
}

/** `AccessibilityProps` with every role, as host elements carry them (validateRole). */
export interface HostAccessibilityProps
  extends Omit<AccessibilityProps, "accessibilityRole"> {
  accessibilityRole?: AccessibilityRole;
}

/**
 * The canonical wire declaration for `props`, or `undefined` when it declares nothing:
 * empty strings, `false` flags and empty objects are omitted, exactly as native stores
 * them, so equal declarations compare equal field by field.
 */
export function accessibilityDeclaration(
  props: HostAccessibilityProps,
): Accessibility | undefined {
  const ariaLabel = props["aria-label"];
  const label = ariaLabel ?? props.accessibilityLabel;
  const hidden = props["aria-hidden"] ?? props.accessibilityElementsHidden;
  const declared = props.accessibilityState;
  const role = props.accessibilityRole;
  const hint = props.accessibilityHint;
  const tooltip = props.tooltip;
  const value = canonicalValue(props.accessibilityValue);
  if (
    props.accessibilityLiveRegion === undefined &&
    !label &&
    !hidden &&
    !declared &&
    role === undefined &&
    !hint &&
    !tooltip &&
    !value
  )
    return undefined;
  const result: Accessibility = {};
  if (props.accessibilityLiveRegion !== undefined) {
    if (
      props.accessibilityLiveRegion !== "polite" &&
      props.accessibilityLiveRegion !== "assertive"
    )
      throw new TypeError("Invalid accessibility live region");
    result.live = props.accessibilityLiveRegion;
  }
  if (role !== undefined) result.role = role;
  if (label)
    result.label = spokenText(
      label,
      ariaLabel == null ? "accessibilityLabel" : "aria-label",
    );
  if (hint) result.hint = spokenText(hint, "accessibilityHint");
  if (tooltip) result.tooltip = spokenText(tooltip, "tooltip");
  if (value) result.value = value;
  if (hidden) result.hidden = true;
  // A falsy state, such as `cond && { selected: true }`, declares nothing.
  if (declared) {
    if (typeof declared !== "object")
      throw new TypeError("accessibilityState must be an object");
    // Native decodes these strictly; null is React Native's "not declared".
    const { selected, checked, expanded } = declared;
    const state: AccessibilityState = {};
    if (declared.disabled) state.disabled = true;
    if (selected != null) {
      if (typeof selected !== "boolean")
        throw new TypeError("accessibilityState.selected must be a boolean");
      state.selected = selected;
    }
    if (checked != null) {
      if (typeof checked !== "boolean" && checked !== "mixed")
        throw new TypeError(
          'accessibilityState.checked must be a boolean or "mixed"',
        );
      state.checked = checked;
    }
    if (expanded != null) {
      if (typeof expanded !== "boolean")
        throw new TypeError("accessibilityState.expanded must be a boolean");
      state.expanded = expanded;
    }
    if (declared.busy) state.busy = true;
    if (Object.keys(state).length) result.state = state;
  }
  return Object.keys(result).length ? result : undefined;
}

/** Field-wise equality of two canonical declarations. */
export function accessibilityEqual(
  left: Accessibility | undefined,
  right: Accessibility | undefined,
): boolean {
  if (left === right) return true;
  if (!left || !right) return false;
  const leftState = left.state;
  const rightState = right.state;
  return (
    left.live === right.live &&
    left.role === right.role &&
    left.label === right.label &&
    left.hint === right.hint &&
    left.tooltip === right.tooltip &&
    left.value?.text === right.value?.text &&
    left.value?.now === right.value?.now &&
    left.value?.min === right.value?.min &&
    left.value?.max === right.value?.max &&
    left.hidden === right.hidden &&
    (leftState === rightState ||
      (leftState !== undefined &&
        rightState !== undefined &&
        leftState.disabled === rightState.disabled &&
        leftState.selected === rightState.selected &&
        leftState.checked === rightState.checked &&
        leftState.expanded === rightState.expanded &&
        leftState.busy === rightState.busy))
  );
}

/** Validates before canonicalization so malformed declarations cannot disappear. */
function canonicalValue(
  value: AccessibilityValue | undefined,
): AccessibilityValue | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object" || Array.isArray(value))
    throw new TypeError("accessibility value must be an object");
  for (const key of Object.keys(value)) {
    if (
      !["text", "now", "min", "max"].includes(key) ||
      value[key as keyof AccessibilityValue] === undefined
    )
      throw new TypeError("invalid accessibility value key");
  }
  if (value.text !== undefined && typeof value.text !== "string")
    throw new TypeError("accessibility value text must be a string");
  const result: AccessibilityValue = {};
  if (value.text)
    result.text = spokenText(value.text, "accessibilityValue.text");
  const { now, min, max } = value;
  if (now !== undefined || min !== undefined || max !== undefined) {
    if (
      now === undefined ||
      min === undefined ||
      max === undefined ||
      [now, min, max].some(
        (number) =>
          typeof number !== "number" ||
          !Number.isFinite(number) ||
          Math.abs(number) > Number.MAX_SAFE_INTEGER,
      ) ||
      min > now ||
      now > max
    )
      throw new TypeError(
        "accessibility value requires finite safe min <= now <= max",
      );
    result.now = now === 0 ? 0 : now;
    result.min = min === 0 ? 0 : min;
    result.max = max === 0 ? 0 : max;
  }
  return Object.keys(result).length ? result : undefined;
}

/** Every role native decodes, as own keys, so a lookup costs one hash (validateRole). */
const ROLES: Record<AccessibilityRole, true> = {
  none: true,
  button: true,
  link: true,
  text: true,
  header: true,
  image: true,
  checkbox: true,
  switch: true,
  radio: true,
  radiogroup: true,
  tab: true,
  tablist: true,
  tabpanel: true,
  list: true,
  menu: true,
  menuitem: true,
  menuitemcheckbox: true,
  menuitemradio: true,
  toolbar: true,
  alert: true,
  searchbox: true,
  textbox: true,
  dialog: true,
  alertdialog: true,
  combobox: true,
  progressbar: true,
  grid: true,
};

/** Whether `role` is in native's closed catalogue; inherited keys are not. */
export function isRole(role: unknown): role is AccessibilityRole {
  return typeof role === "string" && Object.hasOwn(ROLES, role);
}

/**
 * The TypeError for an enumerated prop given a value native does not decode: it names
 * the prop and the value, a string quoted.
 */
export function unknownValue(prop: string, value: unknown): TypeError {
  return new TypeError(
    `Unknown ${prop} ${typeof value === "string" ? JSON.stringify(value) : String(value)}`,
  );
}
