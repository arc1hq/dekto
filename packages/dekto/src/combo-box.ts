import {
  createElement,
  Fragment,
  type ReactNode,
  useMemo,
  useRef,
  useState,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { useColorScheme } from "./appearance.js";
import { AppKitColor } from "./appkit-palette.js";
import {
  Pressable,
  type PressableProps,
  type SingleLineTextInputProps,
  Text,
  TextInput,
  View,
} from "./components.js";
import type { FocusTargetProps } from "./focus-props.js";
import { IndexedList, type PopupList } from "./list.js";
import { arrayRowSource } from "./list-diff.js";
import type { ListSelection } from "./list-selection.js";
import { anchorProps, usePopoverLayer } from "./menu.js";
import { splitPlacement } from "./placement.js";
import type { TextSelection } from "./protocol.js";
import { type HostProps, newAnchorToken } from "./shadow-tree.js";
import {
  MAX_LAYOUT_POINTS,
  type StyleInput,
  StyleSheet,
  type ViewStyle,
} from "./style.js";
import { fieldText } from "./wire-text.js";

/** An editable text field with an optional list of suggestions in a native popup. */
export interface ComboBoxProps<Item>
  extends FocusTargetProps,
    Pick<AccessibilityProps, "accessibilityLabel"> {
  /** What the popup lists, in order; the app filters them. */
  items: readonly Item[];
  /** A stable, unique key per item; defaults to `itemText`. */
  itemKey?: (item: Item, index: number) => string;
  /** The item's text in the popup and in the field after a commit; defaults to `String`. */
  itemText?: (item: Item) => string;
  /** A row's content; defaults to one line of `itemText`, white while highlighted. */
  renderItem?: (item: Item, info: { highlighted: boolean }) => ReactNode;
  /** Controlled text; accept edits by updating it from `onChangeText`. Fixed at mount. */
  value?: string;
  /** Initial text of an uncontrolled field. Not with `value`. */
  defaultValue?: string;
  /** Called when the field text changes by typing or completion. */
  onChangeText?: (text: string) => void;
  /**
   * Called when the user commits an item: Enter on the highlighted item, or a click on
   * one. An uncontrolled field then shows `itemText(item)`; a controlled one sets
   * `value` here. The popup closes in the same commit. As NSComboBox, Enter and a click
   * keep the selection where it maps onto the item's text (all stays all, a caret at
   * the end stays at the end, else clamped) and change nothing when the item's text
   * is the field's.
   */
  onSelect?: (item: Item, index: number) => void;
  /**
   * Enter with no highlighted item: the field's text. With the popup closed, Enter
   * also selects all of the text, as NSComboBox; with it open, Enter only closes it.
   */
  onSubmit?: (text: string) => void;
  /** Called when native moves the highlight (keys, pointer, typing clears it). */
  onHighlightChange?: (item: Item | undefined) => void;
  /**
   * Inline completion as AppKit's `completes`: typing at the end of the field appends
   * the rest of the first item whose `itemText`, as the field holds it, starts with the
   * typed text (case sensitive), selected, and highlights that item. A function returns
   * the completed text instead. Never on deletion or during composition. Defaults to
   * false.
   */
  completes?: boolean | ((typed: string) => string | undefined);
  /** Controls whether the popup is open; it shows only while the field has focus. */
  open?: boolean;
  /** Called when the popup asks to open or close. */
  onOpenChange?: (open: boolean) => void;
  /** Opens the popup on each text edit, for apps that filter. Defaults to false. */
  openOnType?: boolean;
  /** Shows the chevron button that opens the popup. Defaults to true. */
  showButton?: boolean;
  /** Rows the popup shows before it scrolls. Defaults to 5, as AppKit. */
  visibleItems?: number;
  /** Row height in points. Defaults to 18, as AppKit's regular size. */
  itemHeight?: number;
  placeholder?: string;
  editable?: boolean;
  hidden?: boolean;
  /**
   * The ComboBox's box. The keys that place it among its siblings (`width`,
   * `minWidth`, `maxWidth`, `flex`, `flexGrow`, `flexShrink`, `flexBasis`,
   * `alignSelf`, margins, `position` and offsets) size an outer box, the layout
   * frame; every other key styles the field, whose bezel draws 1 pt outside the frame on every side, as
   * NSComboBox's does, so its `height` (26 by default) is the frame's + 2. The popup
   * is the frame's width + 8 whatever the parent's layout.
   */
  style?: StyleInput<ViewStyle>;
  /** The TextInput, after the borderless defaults. */
  inputStyle?: SingleLineTextInputProps["style"];
  /** The popup list, after its defaults. */
  listStyle?: StyleInput<ViewStyle>;
}

/** A selection the next request carries, until the next user edit. */
interface Intent {
  text: string;
  selection: TextSelection;
  /** The completed item's key, highlighted while the intent lasts. */
  keys?: readonly string[];
}

const NONE: readonly string[] = [];

// Measured on NSComboBox (CB-0, CUA-2, CUA-3, CUA-4): the popup's fill, text, border
// and 5 pt row inset, the field's bezel and chevron button. The highlight is the
// native selection fill (system accent).
const styles = StyleSheet.create({
  // The outer box is AppKit's 24 pt layout frame and the field the bezel it draws 1 pt
  // outside it on every side (CUA-4 C4-8: frame 200 x 24, bezel 202 x 26). The anchor
  // box is the measured popup frame: 10 pt left of the frame and 8 pt wider, 1 pt
  // inside its top and bottom, so the popup overlaps the drawn bezel by 2 pt below
  // it or, flipped, above it (CUA-3). The field overflows the anchor through negative
  // margins and the 9 pt padding that puts it 1 pt left of the frame.
  anchor: {
    marginLeft: -10,
    paddingLeft: 9,
    marginRight: 2,
    marginVertical: 1,
  },
  field: {
    flexDirection: "row",
    alignItems: "center",
    height: 26,
    // AppKit's text-field bezel corner (CUA-4, all three text controls alike): its
    // rows match a 6.375 pt circle, which CUA-4's fit reads as 6.25 on both sides.
    borderRadius: 6.375,
    borderWidth: 1,
    // AppKit's bezel line (CUA-3); Dark is the date field's bezel pair.
    borderColor: AppKitColor.BEZEL_LINE_LIGHT,
    backgroundColor: "#ffffff",
    paddingLeft: 6,
  },
  darkField: {
    borderColor: "#282828",
    backgroundColor: AppKitColor.BACKGROUND_DARK,
  },
  overflow: { marginRight: -3, marginVertical: -2 },
  input: {
    flex: 1,
    minWidth: 0,
    height: 20,
    // Half a point below centre, where AppKit's text sits in its bezel (CUA-4).
    top: 0.5,
    borderWidth: 0,
    backgroundColor: "transparent",
    color: "#222222",
    fontSize: 13,
  },
  ink: { color: "#222222", fontSize: 13 },
  darkInk: { color: "#e6e6e6" },
  white: { color: "#ffffff" },
  // NSComboBox's chevron sits in a grey 23.5 x 17.5 pt rounded button 4 pt inside the
  // bezel line on the right, 3 pt below it at the top and 3.5 pt above it at the
  // bottom (CUA-4); Dark is AppKit's 47, 17 over the field's 30.
  button: {
    width: 23.5,
    height: 17.5,
    marginRight: 4,
    marginBottom: 0.5,
    borderRadius: 5,
    backgroundColor: "#ececec",
    alignItems: "center",
    justifyContent: "center",
  },
  darkButton: { backgroundColor: "#2f2f2f" },
  // 1 pt border + 4 pt padding keeps the rows 5 pt inside the popup's edge.
  popup: {
    padding: 4,
    borderWidth: 1,
    borderColor: "#a8a8a8",
    borderRadius: 13,
    backgroundColor: "#e6e7e6",
  },
  darkPopup: { borderColor: "#6b6b6b", backgroundColor: "#555555" },
});

/**
 * A single-line field linked natively to a popup list (macOS NSComboBox). Native moves
 * the highlight with Up/Down and the pointer, commits on Enter or click and closes on
 * Escape, Tab, focus loss or an outside press, while JS is busy too. Plain Down or the
 * chevron opens the popup, which shows only while the field has focus.
 */
export function ComboBox<Item>(props: ComboBoxProps<Item>): ReactNode {
  // What is left after the ComboBox's own props goes to the TextInput as given.
  const {
    items,
    completes,
    itemText = String,
    itemKey: keyOf = itemText,
    renderItem,
    value,
    defaultValue,
    onChangeText,
    onSelect,
    onSubmit,
    onHighlightChange,
    open: openProp,
    onOpenChange,
    openOnType,
    showButton,
    visibleItems: rows = 5,
    itemHeight: extent = 18,
    hidden,
    style,
    inputStyle,
    listStyle,
    ...field
  } = props;
  const [controlled] = useState(value !== undefined);
  if (
    controlled !== (value !== undefined) ||
    (controlled && defaultValue !== undefined) ||
    !(
      Number.isInteger(rows) &&
      rows > 0 &&
      extent > 0 &&
      rows * extent < MAX_LAYOUT_POINTS
    )
  )
    throw new TypeError(
      "ComboBox takes value or defaultValue, fixed at mount, and positive sizes",
    );
  const [localText, setLocalText] = useState(defaultValue ?? "");
  const text = value ?? localText;
  // `serial` counts closes: a close and an open in one commit remount the layer,
  // because native never shows a popover it dismissed again.
  const [popup, setPopup] = useState({ open: false, serial: 0 });
  const [focused, setFocused] = useState(false);
  const [highlight, setHighlight] = useState<ListSelection | readonly string[]>(
    NONE,
  );
  const [intent, setIntent] = useState<Intent | null>(null);
  // Whether the popup showed in the last render, and the exact-match reveal that
  // showing it made, kept by identity so the list reveals it only once.
  const [showing, setShowing] = useState(false);
  const [match, setMatch] = useState<PopupList | null>(null);
  const [tokens] = useState(() => ({
    field: newAnchorToken(),
    list: newAnchorToken(),
    button: newAnchorToken(),
  }));
  // The field's selection as JS last saw or requested it, for completion's
  // insertion test; native creates the field with a caret at the end.
  const caret = useRef<TextSelection>({
    anchor: text.length,
    head: text.length,
  });
  // Whether the last key was Enter on the shown popup. Native posts the `key_down`
  // before every `submit`, so `submit` reads the key that caused it.
  const entered = useRef(false);
  const dark = useColorScheme() === "dark";
  const ink = [styles.ink, dark && styles.darkInk];
  const open = openProp ?? popup.open;
  // An uncontrolled popup closes when the app filters every item away.
  if (openProp === undefined && popup.open && !items.length) {
    setPopup({ open: false, serial: popup.serial + 1 });
    setHighlight(NONE);
  }
  // An item as the field holds it, and as native's text reaches JS: matching compares
  // this form, so typing or opening on an item finds what committing it would show.
  // Untyped code may return a non-string, compared as given (and never equal to text).
  const fieldForm = (item: Item) => {
    const raw = itemText(item);
    return typeof raw === "string" ? fieldText(raw, false) : raw;
  };
  const shown = open && focused && items.length > 0;
  // As NSComboBox, showing the popup while the text is exactly an item's (case
  // sensitive, the first such item) highlights that item and reveals it at the top.
  if (shown !== showing) {
    setShowing(shown);
    const index = shown
      ? items.findIndex((item) => fieldForm(item) === text)
      : -1;
    setMatch(index < 0 ? null : { token: tokens.list, reveal: index });
    if (index >= 0) setHighlight([keyOf(items[index] as Item, index)]);
  }
  const live = intent?.text === text ? intent : null;
  const keys = live?.keys;
  // A new declaration reveals the completed item once, in the commit carrying it.
  const key = shown ? keys?.[0] : undefined;
  // biome-ignore lint/correctness/useExhaustiveDependencies: an inline itemKey is a new function each render; only new items or a new key may reveal again.
  const declaration = useMemo(() => {
    const index =
      key === undefined
        ? -1
        : items.findIndex((item, at) => keyOf(item, at) === key);
    return { token: tokens.list, reveal: index < 0 ? undefined : index };
  }, [key, items, tokens]);

  const setOpen = (next: boolean) => {
    if (next === open) return;
    setPopup(({ serial }) => ({ open: next, serial: serial + (next ? 0 : 1) }));
    if (!next) setHighlight(NONE);
    onOpenChange?.(next);
  };
  const request = (next: Intent) => {
    caret.current = next.selection;
    setIntent(next);
  };

  const input: SingleLineTextInputProps &
    Pick<HostProps, "combobox" | "inputSelection"> = {
    ...field,
    // Untyped props may set it, and native refuses `secure` beside `combobox`.
    secureTextEntry: false,
    value: text,
    combobox: {
      list: tokens.list,
      ...(showButton === false ? {} : { button: tokens.button }),
    },
    onChangeText(next, { selection, composing }) {
      const previous = caret.current;
      caret.current = selection;
      setIntent(null);
      if (next === text) return;
      setMatch(null);
      let shownText = next;
      // An insertion leaves more text than the old selection's surroundings.
      if (
        completes &&
        composing === null &&
        selection.anchor === next.length &&
        selection.head === next.length &&
        next.length > text.length - Math.abs(previous.head - previous.anchor)
      ) {
        let index = -1;
        let full =
          typeof completes === "function" ? completes(next) : undefined;
        if (full === undefined && completes === true) {
          index = items.findIndex((item) => fieldForm(item).startsWith(next));
          full = index < 0 ? undefined : fieldForm(items[index] as Item);
        } else if (full !== undefined) {
          // As the field will hold it, so the selection's offsets fit that text.
          const held = fieldText(full, false);
          full = held;
          index = items.findIndex((item) => fieldForm(item) === held);
        }
        if (full?.startsWith(next) && full.length > next.length) {
          shownText = full;
          request({
            text: full,
            selection: { anchor: next.length, head: full.length },
            ...(index < 0
              ? {}
              : { keys: [keyOf(items[index] as Item, index)] }),
          });
        }
      }
      if (!controlled) setLocalText(shownText);
      if (openOnType) setOpen(true);
      onChangeText?.(shownText);
    },
    onSubmit() {
      // Enter on the closed popup selects all; on the open one it only closed it.
      if (!entered.current)
        request({ text, selection: { anchor: 0, head: text.length } });
      onSubmit?.(text);
    },
    onKeyDown({ key, modifiers }) {
      // A repeated Enter, which native leaves to the input, submits with the popup
      // still open, so it too leaves the selection alone.
      entered.current = shown && key === "enter";
      // While shown, native handled Up, Down, Escape and Enter itself.
      if (!shown && key === "down" && !Object.values(modifiers).includes(true))
        setOpen(true);
    },
    onFocus: () => setFocused(true),
    // Native dismisses on blur and requests close; refocusing does not reopen.
    onBlur() {
      setFocused(false);
      setOpen(false);
    },
    style: [styles.input, dark && styles.darkInk, inputStyle],
  };
  if (live) input.inputSelection = live.selection;

  const layer = usePopoverLayer({
    component: "Popover",
    anchor: tokens.field,
    visible: shown,
    placement: "bottom-start",
    offset: 0,
    matchAnchorWidth: true,
    navigation: "none",
    initialFocus: undefined,
    style: [
      styles.popup,
      dark && styles.darkPopup,
      { height: Math.min(items.length, rows) * extent + 10 },
    ],
    focusable: false,
    accessibilityLabel: undefined,
    onRequestClose: () => setOpen(false),
    children: createElement(IndexedList<Item>, {
      source: arrayRowSource(items, keyOf),
      arrayKeyExtractor: keyOf,
      itemExtent: extent,
      windowed: items.length >= 50,
      selectionMode: "single",
      selection: keys ?? highlight,
      popup: (key === undefined && match) || declaration,
      onSelectionChange(next) {
        // Typing clears the native highlight; a completion's outlives that.
        if (!next.size && keys) return;
        setIntent(null);
        setMatch(null);
        setHighlight(next);
        const [selected] = next.keys();
        onHighlightChange?.(
          items[items.findIndex((item, at) => keyOf(item, at) === selected)],
        );
      },
      onRowAction({ item, index }) {
        onSelect?.(item, index);
        // As the field will hold it, so the selection's offsets fit that text.
        const committed = fieldForm(item);
        const length = committed.length;
        const { anchor, head } = caret.current;
        // NSComboBox's Return (NP-1) and click (CUA-3): all of the old text maps to
        // all of the new, empty included, a caret at the old end to the new end, and
        // anything else keeps its offsets, clamped and moved off a surrogate pair's
        // low half.
        const clamp = (at: number) => {
          const end = Math.min(at, length);
          return (committed.charCodeAt(end) & 0xfc00) === 0xdc00
            ? end - 1
            : end;
        };
        const selection =
          Math.abs(head - anchor) === text.length
            ? { anchor: 0, head: length }
            : anchor === text.length && head === anchor
              ? { anchor: length, head: length }
              : { anchor: clamp(anchor), head: clamp(head) };
        // The field's own text closes and changes nothing (CB-FIX-2).
        if (committed !== text) {
          if (!controlled) setLocalText(committed);
          request({ text: committed, selection });
        }
        setOpen(false);
      },
      renderItem: ({ item, selected }) =>
        renderItem?.(item, { highlighted: selected }) ??
        createElement(
          Text,
          {
            numberOfLines: 1,
            style: [ink, { lineHeight: extent, paddingHorizontal: 5 }],
            selectedStyle: styles.white,
          },
          itemText(item),
        ),
      style: [{ height: Math.min(items.length, rows) * extent }, listStyle],
    }),
  });

  const outer: Record<string, unknown> = {};
  const own: Record<string, unknown> = {};
  splitPlacement(style, outer, own);
  return createElement(
    View,
    { style: outer, ...(hidden === undefined ? {} : { hidden }) },
    createElement(
      View,
      anchorProps({ style: styles.anchor }, tokens.field),
      createElement(
        View,
        {
          style: [styles.field, dark && styles.darkField, own, styles.overflow],
        },
        createElement(TextInput, input),
        showButton === false
          ? null
          : createElement(
              Pressable,
              anchorProps<PressableProps & Pick<HostProps, "chevron">>(
                {
                  accessibilityRole: "button",
                  accessibilityLabel: "Show suggestions",
                  focusable: false,
                  onPress: () => setOpen(!shown),
                  style: [styles.button, dark && styles.darkButton],
                  // AppKit's 7.5 x 4.5 pt chevron, drawn natively centred in the
                  // button in the field's ink.
                  chevron: {
                    color: dark ? [230, 230, 230, 255] : [34, 34, 34, 255],
                  },
                },
                tokens.button,
              ),
            ),
      ),
    ),
    // Keyed by the close count, so each open after a close is a new layer.
    createElement(Fragment, { key: popup.serial }, layer),
  );
}
