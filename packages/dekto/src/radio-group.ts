import {
  Children,
  createElement,
  Fragment,
  isValidElement,
  type ReactNode,
  useMemo,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { Text, View } from "./components.js";
import { checkChildTypes, validateItemValue } from "./compound-children.js";
import { fadedLabel, greyToggle, toggle, toggleFace } from "./controls.js";
import {
  plainColor,
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

/** A labelled choice whose value is unique within its RadioGroup. */
export interface RadioGroupItemProps {
  value: string | number;
  label: string;
  enabled?: boolean;
  accessibilityLabel?: string;
}

/**
 * A controlled radio group; an absent or unmatched value selects nothing. `Value` is the type
 * of the selection, inferred from `value`, so `onValueChange={setChoice}` takes a
 * `useState("a")` setter. Item values are not checked against it: give every
 * `RadioGroup.Item` a value of that type.
 */
export interface RadioGroupProps<
  Value extends string | number = string | number,
> extends Pick<
    AccessibilityProps,
    "accessibilityLabel" | "aria-label" | "accessibilityHint"
  > {
  children?: ReactNode;
  /** The selected item's value; `undefined` or no match selects nothing. */
  value?: Value | undefined;
  onValueChange?: (value: Value, index: number) => void;
  enabled?: boolean;
  /** Layout and native arrow navigation; defaults to vertical. */
  orientation?: "horizontal" | "vertical";
  /**
   * Fill of the selected item's circle, round a white dot, in place of the accent colour. An
   * unselected circle is black at 25/255 in Light and white at 25/255 in Dark, or 13/255
   * while disabled, when the label fades too. A selected circle is grey with a dark dot, light
   * in Dark, whatever the colour, while it is disabled and in a window that is not key.
   */
  color?: string;
  style?: StyleInput<ViewStyle>;
  itemStyle?: StyleInput<ViewStyle>;
  labelStyle?: StyleInput<TextStyle>;
}

function RadioGroupItem(_props: RadioGroupItemProps): ReactNode {
  throw new TypeError("RadioGroup.Item must be rendered inside a RadioGroup");
}

function parseItems(children: ReactNode): RadioGroupItemProps[] {
  checkChildTypes(
    children,
    "RadioGroup children must be RadioGroup.Item elements",
  );
  const items: RadioGroupItemProps[] = [];
  // String keys avoid QuickJS's pathological integer Map hashing. Prefixes keep
  // numeric and string values distinct while preserving SameValueZero for -0.
  const values = new Set<string>();
  try {
    Children.forEach(children, (child) => {
      if (child === null || child === undefined || typeof child === "boolean")
        return;
      if (
        !isValidElement<RadioGroupItemProps>(child) ||
        child.type !== RadioGroupItem
      )
        throw new TypeError(
          "RadioGroup children must be RadioGroup.Item elements",
        );
      const item = child.props;
      if (typeof item.label !== "string")
        throw new TypeError("RadioGroup.Item label must be a string");
      validateItemValue(item.value, "RadioGroup");
      if (item.enabled !== undefined && typeof item.enabled !== "boolean")
        throw new TypeError("RadioGroup.Item enabled must be a boolean");
      if (
        item.accessibilityLabel !== undefined &&
        typeof item.accessibilityLabel !== "string"
      )
        throw new TypeError(
          "RadioGroup.Item accessibilityLabel must be a string",
        );
      const key = `${typeof item.value}:${String(item.value)}`;
      if (values.has(key))
        throw new TypeError("RadioGroup.Item values must be unique");
      values.add(key);
      items.push(item);
    });
  } catch (error) {
    if (error instanceof TypeError) throw error;
    throw new TypeError("RadioGroup children must be RadioGroup.Item elements");
  }
  return items;
}

// NSButton's radio, drawn offscreen (hue-11's probe, macOS 27.2): a 16 pt disc in the
// checkbox's faces, with a white dot 5 pt across when selected.
const styles = StyleSheet.create({
  group: { gap: 8 },
  circle: { borderRadius: 8 },
  dot: { width: 5, height: 5, borderRadius: 2.5, backgroundColor: "#ffffff" },
  // No min-content floor, so a long label wraps inside a narrow group.
  label: { minWidth: 0 },
});

/** Uses native Pressable activation and focus; selection always comes from value. */
export function RadioGroup<Value extends string | number = string | number>(
  props: RadioGroupProps<Value>,
): ReactNode;
export function RadioGroup(props: RadioGroupProps): ReactNode {
  if (props.value !== undefined) validateItemValue(props.value, "RadioGroup");
  if (props.enabled !== undefined && typeof props.enabled !== "boolean")
    throw new TypeError("RadioGroup enabled must be a boolean");
  const orientation =
    props.orientation === undefined ? "vertical" : props.orientation;
  if (orientation !== "vertical" && orientation !== "horizontal")
    throw new TypeError(
      "RadioGroup orientation must be horizontal or vertical",
    );
  const items = useMemo(() => parseItems(props.children), [props.children]);
  const color = plainColor(props.color, "RadioGroup", "color") ?? "accent";
  return createElement(
    View,
    {
      focusGroup: { orientation, wrap: true, activation: "automatic" },
      accessibilityRole: "radiogroup",
      accessibilityLabel: props["aria-label"] ?? props.accessibilityLabel ?? "",
      ...(props.accessibilityHint === undefined
        ? {}
        : { accessibilityHint: props.accessibilityHint }),
      style: [
        styles.group,
        props.style,
        { flexDirection: orientation === "horizontal" ? "row" : "column" },
      ],
    },
    items.map((item, index) => {
      const checked = item.value === props.value;
      const enabled = props.enabled !== false && item.enabled !== false;
      const grey = greyToggle(!enabled);
      return createElement(
        Fragment,
        { key: index },
        toggle(
          {
            disabled: !enabled,
            accessibilityLabel: item.accessibilityLabel ?? item.label,
            ...(props.itemStyle === undefined
              ? {}
              : { style: props.itemStyle }),
          },
          "radio",
          checked,
          () => {
            if (!checked) props.onValueChange?.(item.value, index);
          },
          createElement(
            View,
            {
              accessibilityElementsHidden: true,
              ...toggleFace(styles.circle, checked, !enabled, color),
            },
            createElement(View, {
              style: [
                styles.dot,
                !enabled && grey.dot,
                { opacity: checked ? 1 : 0 },
              ],
              ...(checked && enabled && { inactiveStyle: grey.dot }),
            }),
          ),
          // The label is the group's own Text, so it fades itself: no extra View.
          createElement(
            Text,
            {
              accessibilityElementsHidden: true,
              style: [styles.label, props.labelStyle, !enabled && fadedLabel],
            },
            item.label,
          ),
        ),
      );
    }),
  );
}

RadioGroup.Item = RadioGroupItem;
