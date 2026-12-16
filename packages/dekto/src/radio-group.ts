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
import {
  DISABLED_OFF,
  fadedLabel,
  inactiveToggle,
  OFF_EDGE,
  OFF_FACE,
  toggle,
  toggleFill,
} from "./controls.js";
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
  /**
   * Ring and dot of the selected item, and the focus ring, in place of the accent colour;
   * a disabled item draws it at 111/255 of its alpha. Each circle is white in Light, with
   * a #8c9096 ring when unselected; in Dark it is white at 25/255, with no ring when
   * unselected. A disabled circle is AppKit's disabled off face, black or white at 13/255,
   * and its label fades. In a window that is not key a selected circle is a grey disc with a
   * dark dot, light in Dark, whatever the colour.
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

// Dark is NSButton's radio drawn offscreen under darkAqua (DARK-3): an off circle is
// one flat face of white at 25/255 with no stroke. AppKit fills a selected circle with
// the accent and a white dot; Dekto keeps its Light design, an accent ring and dot,
// over the Dark face. In a window that is not key there is no accent to keep, and the
// circle is AppKit's: a grey disc with a dot in the label ink (hue-5d).
const styles = StyleSheet.create({
  group: { gap: 8 },
  // Never shrinks, so a long label wraps or overflows beside the whole circle.
  circle: {
    width: 16,
    height: 16,
    flexShrink: 0,
    borderWidth: 1,
    borderRadius: 8,
    alignItems: "center",
    justifyContent: "center",
    borderColor: OFF_EDGE,
    backgroundColor: OFF_FACE,
  },
  disabledCircle: { borderColor: "transparent", backgroundColor: DISABLED_OFF },
  dot: { width: 8, height: 8, borderRadius: 4 },
  // No min-content floor, so a long label wraps inside a narrow group.
  label: { minWidth: 0 },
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
      const fill = toggleFill(props.color, !enabled, "RadioGroup");
      const inactive = inactiveToggle(!enabled);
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
                !enabled && styles.disabledCircle,
                checked && { borderColor: fill },
              ],
              ...(checked && { inactiveStyle: inactive.face }),
            },
            createElement(View, {
              style: [
                styles.dot,
                { backgroundColor: fill, opacity: checked ? 1 : 0 },
              ],
              ...(checked && { inactiveStyle: inactive.dot }),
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
