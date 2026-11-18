import { createElement, type ReactNode, useRef, useState } from "react";
import { useColorScheme } from "./appearance.js";
import {
  Pressable,
  type SingleLineTextInputProps,
  Text,
  TextInput,
  View,
} from "./renderer.js";
import type { StyleInput, ViewStyle } from "./style.js";

/** A single-line search input with native editing and a decorative magnifier. */
export interface SearchFieldProps
  extends Omit<
    SingleLineTextInputProps,
    "onChangeText" | "onSubmit" | "accessibilityRole" | "style"
  > {
  /** Called for edits and non-empty clears; accept controlled edits by updating value. */
  onChangeText?: (text: string) => void;
  /** Enter submits the current text without changing it. */
  onSubmit?: (text: string) => void;
  /** Called after onChangeText when Escape or the clear button clears text. */
  onClear?: () => void;
  /**
   * The field's box. The keys that place it among its siblings (`width`,
   * `minWidth`, `maxWidth`, `flex`, `flexGrow`, `flexShrink`, `flexBasis`, margins,
   * `position` and offsets) size an outer box, the layout frame; every other key
   * styles the rounded bezel, which draws 1 pt outside the frame on every side, as
   * NSSearchField's does, so its `height` (26 by default) is the frame's + 2.
   */
  style?: StyleInput<ViewStyle>;
  /** TextInput style, after the borderless defaults. */
  inputStyle?: SingleLineTextInputProps["style"];
}

// Keys that place the field among its siblings; they go on the frame (as ComboBox's).
const PLACEMENT =
  /^(width|minWidth|maxWidth|flex|flexGrow|flexShrink|flexBasis|position|inset|top|right|bottom|left|margin\w*)$/;

/** Splits `style` into the frame's placement keys and the bezel's own keys. */
function split(
  style: StyleInput<ViewStyle>,
  frame: Record<string, unknown>,
  bezel: Record<string, unknown>,
): void {
  if (Array.isArray(style))
    for (const entry of style) split(entry, frame, bezel);
  else if (style)
    for (const key of Object.keys(style))
      (PLACEMENT.test(key) ? frame : bezel)[key] = Reflect.get(style, key);
}

/**
 * Controlled with value or uncontrolled with defaultValue (mode fixed at mount).
 * Escape clears non-empty text. The cancel button is outside Tab order and preserves
 * the field's focus when pressed. Placeholder defaults to Search; apps own any debouncing.
 * Like TextInput, this component exposes no imperative focus/blur ref API.
 */
export function SearchField(props: SearchFieldProps): ReactNode {
  const {
    value,
    defaultValue,
    onChangeText,
    onSubmit,
    onClear,
    style,
    inputStyle,
    onKeyDown,
    placeholder = "Search",
    hidden,
    ...inputProps
  } = props;
  const [controlled] = useState(value !== undefined);
  const [localText, setLocalText] = useState(defaultValue ?? "");
  const dark = useColorScheme() === "dark";
  if (controlled !== (value !== undefined))
    throw new TypeError("SearchField mode is fixed at mount");
  if (value !== undefined && defaultValue !== undefined)
    throw new TypeError("SearchField cannot combine value and defaultValue");
  const text = value ?? localText;
  const secondary = dark ? "#a0a0a5" : "#737378";
  // Escape during IME composition cancels the marked text, not the query.
  const composing = useRef(false);
  const change = (next: string) => {
    if (!controlled) setLocalText(next);
    onChangeText?.(next);
  };
  const clear = () => {
    if (text === "" || props.editable === false) return;
    change("");
    onClear?.();
  };
  const frame: Record<string, unknown> = {};
  const bezel: Record<string, unknown> = {};
  split(style, frame, bezel);
  // NSSearchField (JSP-1 offscreen probe, regular size, both appearances): a 24 pt
  // frame whose bezel draws 1 pt outside it on every side, 26 pt tall. From the
  // drawn left edge its magnifier ink starts at 8.5 and its text pen at 25; its
  // cancel ink ends 6.5 pt inside the drawn right edge. Its bezel (DARK-POLISH
  // offscreen probe) is an opaque NSColor.textBackgroundColor fill, 255 or 30, and
  // a line that is black at 23/255 in Light, the same line as NSTextField's and
  // NSComboBox's, so it takes ComboBox's on-screen 243; in Dark it is white at
  // 22/255, 49 on the 30 fill.
  return createElement(
    View,
    { style: frame, ...(hidden === undefined ? {} : { hidden }) },
    createElement(
      View,
      {
        style: [
          {
            flexDirection: "row",
            alignItems: "center",
            gap: 3.25,
            height: 26,
            // AppKit's text-field bezel corner (CUA-4), as ComboBox's.
            borderRadius: 6.375,
            borderWidth: 1,
            borderColor: dark ? "#313131" : "#f3f3f3",
            backgroundColor: dark ? "#1e1e1e" : "#ffffff",
            paddingLeft: 6.75,
            paddingRight: 4,
          },
          bezel,
          { margin: -1 },
        ],
      },
      createElement(
        Text,
        {
          accessibilityElementsHidden: true,
          // The emoji's 12.5 pt ink (CoreText) is AppKit's magnifier; it starts 0.75
          // into a 14 pt advance, so the text pen lands 25 pt in.
          style: { color: secondary, fontSize: 10 },
        },
        "🔍︎",
      ),
      createElement(TextInput, {
        ...inputProps,
        value: text,
        placeholder,
        accessibilityRole: "searchbox",
        onChangeText: (next, metadata) => {
          composing.current = metadata.composing !== null;
          change(next);
        },
        onSubmit: () => onSubmit?.(text),
        onKeyDown: (event) => {
          if (event.key === "escape" && !composing.current) clear();
          onKeyDown?.(event);
        },
        style: [
          {
            flex: 1,
            minWidth: 0,
            height: 24,
            // Half a point below centre, where AppKit's text sits, as ComboBox's.
            top: 0.5,
            borderWidth: 0,
            backgroundColor: "transparent",
            // No colour: the value and placeholder take the native label and
            // placeholder inks, as an NSSearchField's do, in either appearance.
            fontSize: 13,
          },
          inputStyle,
        ],
      }),
      text !== "" && props.editable !== false
        ? createElement(
            Pressable,
            {
              accessibilityLabel: "Clear search",
              accessibilityRole: "button",
              focusable: false,
              onPress: clear,
              style: {
                width: 16,
                height: 20,
                alignItems: "center",
                justifyContent: "center",
              },
            },
            createElement(
              Text,
              {
                accessibilityElementsHidden: true,
                // 12.75 pt of ink ending 1.5 pt inside the button, 6.5 pt inside the
                // drawn edge: AppKit's 13 pt cancel button.
                style: { color: secondary, fontSize: 16 },
              },
              "⊗",
            ),
          )
        : null,
    ),
  );
}
