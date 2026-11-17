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
  /** Outer rounded field style. */
  style?: StyleInput<ViewStyle>;
  /** TextInput style, after the borderless defaults. */
  inputStyle?: SingleLineTextInputProps["style"];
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
  return createElement(
    View,
    {
      ...(hidden === undefined ? {} : { hidden }),
      style: [
        {
          flexDirection: "row",
          alignItems: "center",
          gap: 6,
          height: 28,
          // AppKit's text-field bezel corner (CUA-4), as ComboBox's.
          borderRadius: 6.375,
          borderWidth: 1,
          borderColor: dark ? "#555558" : "#c6c6c8",
          backgroundColor: dark ? "#303033" : "#ffffff",
          paddingHorizontal: 7,
        },
        style,
      ],
    },
    createElement(
      Text,
      {
        accessibilityElementsHidden: true,
        style: { color: secondary, fontSize: 15 },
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
          borderWidth: 0,
          backgroundColor: "transparent",
          color: dark ? "#f5f5f7" : "#1d1d1f",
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
              style: { color: secondary, fontSize: 14 },
            },
            "⊗",
          ),
        )
      : null,
  );
}
