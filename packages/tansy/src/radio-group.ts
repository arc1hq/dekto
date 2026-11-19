import {
  Children,
  createElement,
  Fragment,
  isValidElement,
  type ReactNode,
  useMemo,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { AppKitColor } from "./appkit-palette.js";
import { checkChildTypes, validateItemValue } from "./compound-children.js";
import { toggle } from "./controls.js";
import { Text, View } from "./renderer.js";
import {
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

/** A controlled radio group; an absent or unmatched value selects nothing. */
export interface RadioGroupProps
  extends Pick<
    AccessibilityProps,
    "accessibilityLabel" | "aria-label" | "accessibilityHint"
  > {
  children?: ReactNode;
  value?: string | number;
  onValueChange?: (value: string | number, index: number) => void;
  enabled?: boolean;
  /** Layout and native arrow navigation; defaults to vertical. */
  orientation?: "horizontal" | "vertical";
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

const styles = StyleSheet.create({
  group: { gap: 8 },
  circle: {
    width: 16,
    height: 16,
    borderWidth: 1,
    borderRadius: 8,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: "#ffffff",
  },
  dot: { width: 8, height: 8, borderRadius: 4 },
});

/** Uses native Pressable activation and focus; selection always comes from value. */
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
  const color = props.color ?? AppKitColor.ACCENT;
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
            children: createElement(
              Text,
              { accessibilityElementsHidden: true, style: props.labelStyle },
              item.label,
            ),
          },
          "radio",
          checked,
          color,
          () => {
            if (!checked) props.onValueChange?.(item.value, index);
          },
          createElement(
            View,
            {
              accessibilityElementsHidden: true,
              style: [
                styles.circle,
                { borderColor: checked ? color : "#8c9096" },
              ],
            },
            createElement(View, {
              style: [
                styles.dot,
                { backgroundColor: color, opacity: checked ? 1 : 0 },
              ],
            }),
          ),
        ),
      );
    }),
  );
}

RadioGroup.Item = RadioGroupItem;
