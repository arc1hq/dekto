import {
  Children,
  createElement,
  Fragment,
  isValidElement,
  type ReactNode,
  useState,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { AnchoredMenu, anchorProps, Menu, useAnchorToken } from "./menu.js";
import {
  Pressable,
  type PressableProps,
  ScrollView,
  Text,
  View,
} from "./renderer.js";
import {
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

/** A single controlled Picker choice; values must be unique within its Picker. */
export interface PickerItemProps {
  label: string;
  value: string | number;
  /** Defaults to true; false removes this item's press and focus. */
  enabled?: boolean;
}

/** A controlled selection rendered as a button and a native Menu popover. */
export interface PickerProps
  extends Pick<
    AccessibilityProps,
    "accessibilityLabel" | "aria-label" | "accessibilityHint"
  > {
  children?: ReactNode;
  /** The matching item supplies the label and checked state; no match shows the placeholder. */
  selectedValue?: string | number;
  /** Called only for a different enabled choice, with its zero-based item index. */
  onValueChange?: (value: string | number, index: number) => void;
  /** Defaults to true; false removes the trigger's press and focus. */
  enabled?: boolean;
  placeholder?: string;
  /** Text style shared by item titles and the trigger's value. */
  itemStyle?: StyleInput<TextStyle>;
  /** Applied directly to the trigger Pressable, which is also the menu anchor. */
  style?: StyleInput<ViewStyle>;
}

function PickerItem(_props: PickerItemProps): ReactNode {
  throw new TypeError("Picker.Item must be rendered inside a Picker");
}

function validateValue(value: unknown): void {
  if (
    typeof value !== "string" &&
    !(typeof value === "number" && Number.isFinite(value))
  )
    throw new TypeError("Picker value must be a string or finite number");
}

// React's Children visitor silently ignores functions and symbols. Picker rejects
// those too, including inside nested arrays, rather than silently losing choices.
function checkChildTypes(child: unknown): void {
  if (Array.isArray(child)) {
    for (const nested of child) checkChildTypes(nested);
  } else if (typeof child === "function" || typeof child === "symbol") {
    throw new TypeError("Picker children must be Picker.Item elements");
  }
}

// The wire caps accessibility text at 4096 UTF-8 bytes and fails the whole batch over
// it. The value is app data, so it is cut on a code-point boundary instead; the
// visible text is never cut.
const MAX_VALUE_BYTES = 4096;

function boundedValue(text: string): string {
  // A UTF-16 unit encodes to at most 3 bytes, so short text never needs a scan.
  if (text.length * 3 <= MAX_VALUE_BYTES) return text;
  let bytes = 0;
  let end = 0;
  for (const character of text) {
    const code = character.codePointAt(0) ?? 0;
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
    if (bytes > MAX_VALUE_BYTES) break;
    end += character.length;
  }
  return text.slice(0, end);
}

const styles = StyleSheet.create({
  trigger: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    height: 24,
    paddingHorizontal: 8,
    borderRadius: 5,
    borderWidth: 1,
    borderColor: "#c6c6c8",
    backgroundColor: "#ffffff",
    cursor: "pointer",
    minWidth: 100,
  },
  focus: { borderColor: "#007aff" },
  disabled: { opacity: 0.5, cursor: "default" },
  placeholder: { color: "#808080" },
});

/** A controlled, single-choice Picker; opening and navigation reuse Menu's native layer. */
export function Picker(props: PickerProps): ReactNode {
  const [open, setOpen] = useState(false);
  const token = useAnchorToken();
  const items: PickerItemProps[] = [];
  const values = new Set<string | number>();
  if (props.selectedValue !== undefined) validateValue(props.selectedValue);
  checkChildTypes(props.children);
  try {
    Children.forEach(props.children, (child) => {
      if (child === null || child === undefined || typeof child === "boolean")
        return;
      if (!isValidElement<PickerItemProps>(child) || child.type !== PickerItem)
        throw new TypeError("Picker children must be Picker.Item elements");
      const item = child.props;
      if (typeof item.label !== "string")
        throw new TypeError("Picker.Item label must be a string");
      validateValue(item.value);
      if (values.has(item.value))
        throw new TypeError("Picker.Item values must be unique");
      values.add(item.value);
      items.push(item);
    });
  } catch (error) {
    if (error instanceof TypeError) throw error;
    // React rejects object children before invoking the visitor.
    throw new TypeError("Picker children must be Picker.Item elements");
  }
  const selected = items.findIndex(
    (item) => item.value === props.selectedValue,
  );
  const text = items[selected]?.label ?? props.placeholder ?? "";
  const label = props["aria-label"] ?? props.accessibilityLabel;
  const enabled = props.enabled !== false;
  // A closed pop-up button: the label names it, the value is the shown text, and its
  // content is hidden below so the published node is childless.
  const trigger: PressableProps = {
    style: [styles.trigger, props.style, !enabled && styles.disabled],
    focusable: enabled,
    accessibilityRole: "combobox",
    accessibilityValue: { text: boundedValue(text) },
    accessibilityState: { disabled: !enabled, expanded: open },
  };
  if (label !== undefined) trigger.accessibilityLabel = label;
  if (props.accessibilityHint !== undefined)
    trigger.accessibilityHint = props.accessibilityHint;
  if (enabled) {
    trigger.onPress = () => setOpen(true);
    trigger.onKeyDown = ({ key }) => {
      if (key === "up" || key === "down") setOpen(true);
    };
    trigger.focusStyle = styles.focus;
  }
  return createElement(
    Fragment,
    null,
    createElement(
      Pressable,
      anchorProps(trigger, token),
      createElement(
        View,
        {
          accessibilityElementsHidden: true,
          style: { flexDirection: "row", alignItems: "center", gap: 8 },
        },
        createElement(
          Text,
          { style: [props.itemStyle, selected < 0 && styles.placeholder] },
          text,
        ),
        createElement(Text, null, "⌄"),
      ),
    ),
    createElement(
      AnchoredMenu,
      {
        anchor: token,
        visible: open,
        placement: "bottom-start",
        offset: 2,
        matchAnchorWidth: true,
        // Opens on the selected item, as a native pop-up button does.
        initialFocus: "checked",
        ...(label === undefined ? {} : { accessibilityLabel: label }),
        onRequestClose: () => setOpen(false),
      },
      createElement(
        ScrollView,
        null,
        items.map((item, index) =>
          createElement(Menu.Item, {
            key: index,
            title: item.label,
            titleStyle: props.itemStyle,
            role: "menuitemradio",
            checked: index === selected,
            disabled: item.enabled === false,
            onPress: () => {
              if (item.value !== props.selectedValue)
                props.onValueChange?.(item.value, index);
            },
          }),
        ),
      ),
    ),
  );
}

Picker.Item = PickerItem;
