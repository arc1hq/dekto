import type {
  Accessibility,
  AccessibilityRole,
  AccessibilityState,
  AccessibilityValue,
} from "./protocol.js";

/**
 * React Native-shaped accessibility props shared by View, Text, Pressable, TextInput,
 * Image, ScrollView and List wrapper rows. They merge into one wire `accessibility`
 * declaration that affects neither layout nor paint. `tooltip` travels in it too.
 *
 * Where an alias pair is set, the ARIA name wins: `aria-label` over
 * `accessibilityLabel`, `aria-hidden` over `accessibilityElementsHidden`. A pair member
 * that is `undefined` does not count as set.
 */
export interface AccessibilityProps {
  /** Overrides the implicit role; `"none"` removes the node from the semantic tree. */
  accessibilityRole?: AccessibilityRole;
  /** Accessible name, at most 4096 UTF-8 bytes; empty means none. */
  accessibilityLabel?: string;
  /** Alias of `accessibilityLabel` that takes precedence over it. */
  "aria-label"?: string;
  /** What acting on the node does, at most 4096 UTF-8 bytes; empty means none. */
  accessibilityHint?: string;
  /**
   * Text native shows in a tooltip while the pointer rests on the node, at most 4096
   * UTF-8 bytes; empty means none.
   */
  tooltip?: string;
  /**
   * The control's current value as assistive technology reads it, such as a combobox's
   * chosen item; `text` is at most 4096 UTF-8 bytes and empty means none.
   */
  accessibilityValue?: AccessibilityValue;
  /** Declared widget state. Absent `selected`, `checked` and `expanded` mean "not applicable". */
  accessibilityState?: AccessibilityState;
  /** Hides this node and its subtree from assistive technology only. */
  accessibilityElementsHidden?: boolean;
  /** Alias of `accessibilityElementsHidden` that takes precedence over it. */
  "aria-hidden"?: boolean;
}

/**
 * The canonical wire declaration for `props`, or `undefined` when it declares nothing:
 * empty strings, `false` flags and empty objects are omitted, exactly as native stores
 * them, so equal declarations compare equal field by field.
 */
export function accessibilityDeclaration(
  props: AccessibilityProps,
): Accessibility | undefined {
  const label = props["aria-label"] ?? props.accessibilityLabel;
  const hidden = props["aria-hidden"] ?? props.accessibilityElementsHidden;
  const declared = props.accessibilityState;
  const role = props.accessibilityRole;
  const hint = props.accessibilityHint;
  const tooltip = props.tooltip;
  const value = props.accessibilityValue?.text;
  if (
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
  if (role !== undefined) result.role = role;
  if (label) result.label = label;
  if (hint) result.hint = hint;
  if (tooltip) result.tooltip = tooltip;
  if (value) result.value = { text: value };
  if (hidden) result.hidden = true;
  if (declared) {
    const state: AccessibilityState = {};
    if (declared.disabled) state.disabled = true;
    if (declared.selected !== undefined) state.selected = declared.selected;
    if (declared.checked !== undefined) state.checked = declared.checked;
    if (declared.expanded !== undefined) state.expanded = declared.expanded;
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
    left.role === right.role &&
    left.label === right.label &&
    left.hint === right.hint &&
    left.tooltip === right.tooltip &&
    left.value?.text === right.value?.text &&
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
