import { createElement, type ReactNode, useRef, useState } from "react";
import {
  Pressable,
  type SingleLineTextInputProps,
  Text,
  TextInput,
  View,
  type ViewProps,
} from "./components.js";
import { splitPlacement } from "./placement.js";
import type { Chevron } from "./protocol.js";
import type { HostProps } from "./shadow-tree.js";
import type { StyleInput, ViewStyle } from "./style.js";

/** The ink of the clear button. */
const SECONDARY = { light: "#737378", dark: "#a0a0a5" };
/**
 * NSSearchField's magnifier, drawn natively in the inks AppKit's has on the screen, #7f7f7f
 * and #979797 (desk-23); the wire has them as a pair. Centred with the margin, the 12.5 pt
 * mark starts 6 pt down the 24 pt frame as AppKit's does; alone it would start at 5.75,
 * which a 2x screen rounds to 5.5.
 */
const MAGNIFIER: ViewProps & Pick<HostProps, "chevron"> = {
  chevron: {
    direction: "search",
    color: [127, 127, 127, 255, 151, 151, 151, 255],
  } satisfies Chevron,
  style: { marginTop: 0.5 },
};

/** A single-line search input with native editing and a decorative magnifier. */
export interface SearchFieldProps
  extends Omit<
    SingleLineTextInputProps,
    | "onChangeText"
    | "onSubmit"
    | "onLayout"
    | "accessibilityRole"
    | "secureTextEntry"
    | "style"
  > {
  /** Called for edits and non-empty clears; accept controlled edits by updating value. */
  onChangeText?: (text: string) => void;
  /** Enter submits the current text without changing it. */
  onSubmit?: (text: string) => void;
  /** Called after onChangeText when Escape or the clear button clears text. */
  onClear?: () => void;
  /**
   * The field's box. The keys that place it among its siblings (`width`,
   * `minWidth`, `maxWidth`, `flex`, `flexGrow`, `flexShrink`, `flexBasis`,
   * `alignSelf`, margins, `position` and offsets) size an outer box, the layout
   * frame; every other key styles the rounded bezel, which draws 1 pt outside the frame on every side, as
   * NSSearchField's does, so its `height` (26 by default) is the frame's + 2.
   */
  style?: StyleInput<ViewStyle>;
  /** TextInput style, after the borderless defaults. */
  inputStyle?: SingleLineTextInputProps["style"];
}

/**
 * Controlled with value or uncontrolled with defaultValue (mode fixed at mount).
 * Escape clears non-empty text. The cancel button is outside Tab order and preserves
 * the field's focus when pressed. Placeholder defaults to Search; apps own any debouncing.
 * `ref` and `autoFocus` act on the text field, as TextInput's do.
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
  if (controlled !== (value !== undefined))
    throw new TypeError("SearchField mode is fixed at mount");
  if (value !== undefined && defaultValue !== undefined)
    throw new TypeError("SearchField cannot combine value and defaultValue");
  const text = value ?? localText;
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
  splitPlacement(style, frame, bezel);
  // NSSearchField (JSP-1 offscreen probe, regular size, both appearances): a 24 pt
  // frame whose bezel draws 1 pt outside it on every side, 26 pt tall, with round ends.
  // From the drawn left edge its magnifier ink starts at 8.5 and its text pen at 25; its
  // cancel ink ends 6.5 pt inside the drawn right edge. Its bezel (DARK-POLISH
  // offscreen probe) is an opaque NSColor.textBackgroundColor fill, 255 or 30, and
  // a line that is black at 23/255 in Light, 235 on the screen (desk-23); in Dark it is
  // white at 22/255, 49 on the 30 fill.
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
            gap: 4,
            height: 26,
            // Half the height: unlike a text field's, a search field's ends are round
            // (hue-11's probe).
            borderRadius: 13,
            borderWidth: 1,
            borderColor: {
              light: "#ebebeb",
              dark: "#313131",
            },
            backgroundColor: "textBackground",
            // After the line; the magnifier's View is its 12.5 pt ink box, so the text pen
            // lands 1 + 7.5 + 12.5 + 4 = 25 pt in.
            paddingLeft: 7.5,
            paddingRight: 4,
          },
          bezel,
          { margin: -1 },
        ],
      },
      createElement(View, MAGNIFIER),
      createElement(TextInput, {
        ...inputProps,
        // Untyped props may set it, and a search field never hides its text.
        secureTextEntry: false,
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
                style: { color: SECONDARY, fontSize: 16 },
              },
              "⊗",
            ),
          )
        : null,
    ),
  );
}
