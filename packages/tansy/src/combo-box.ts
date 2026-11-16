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
import { IndexedList } from "./list.js";
import { arrayRowSource } from "./list-diff.js";
import type { ListSelection } from "./list-selection.js";
import { anchorProps, usePopoverLayer } from "./menu.js";
import type { TextSelection } from "./protocol.js";
import {
  Pressable,
  type PressableProps,
  type SingleLineTextInputProps,
  Text,
  TextInput,
  View,
} from "./renderer.js";
import type { AnchorToken, HostProps } from "./shadow-tree.js";
import { type StyleInput, StyleSheet, type ViewStyle } from "./style.js";

/** An editable text field with an optional list of suggestions in a native popup. */
export interface ComboBoxProps<Item>
  extends Pick<AccessibilityProps, "accessibilityLabel"> {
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
   * one. An uncontrolled field then shows `itemText(item)` with all of it selected; a
   * controlled one sets `value` here. The popup closes in the same commit.
   */
  onSelect?: (item: Item, index: number) => void;
  /** Enter with no highlighted item: the field's text. */
  onSubmit?: (text: string) => void;
  /** Called when native moves the highlight (keys, pointer, typing clears it). */
  onHighlightChange?: (item: Item | undefined) => void;
  /**
   * Inline completion as AppKit's `completes`: typing at the end of the field appends
   * the rest of the first item whose `itemText` starts with the typed text (case
   * sensitive), selected, and highlights that item. A function returns the completed
   * text instead. Never on deletion or during composition. Defaults to false.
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
  /** The field box. Its right and bottom margins are reserved for the popup anchor. */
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

const newToken = (): AnchorToken => ({ target: null });

// Measured on NSComboBox (CB-0): the popup's fill, text and 5 pt padding, the
// field's bezel. The highlight is the native selection fill (system accent).
const styles = StyleSheet.create({
  // The anchor box is the measured popup frame: 10 pt left of the field, 8 pt
  // wider, 1 pt above its bottom. The field overflows it through negative margins.
  anchor: { marginLeft: -10, paddingLeft: 10, marginRight: 2, marginBottom: 1 },
  field: {
    flexDirection: "row",
    alignItems: "center",
    height: 22,
    borderRadius: 6,
    borderWidth: 1,
    borderColor: "#c6c6c8",
    backgroundColor: "#ffffff",
    paddingLeft: 6,
  },
  darkField: { borderColor: "#555558", backgroundColor: "#303033" },
  overflow: { marginRight: -2, marginBottom: -1 },
  input: {
    flex: 1,
    minWidth: 0,
    height: 20,
    borderWidth: 0,
    backgroundColor: "transparent",
    color: "#222222",
    fontSize: 13,
  },
  ink: { color: "#222222", fontSize: 13 },
  darkInk: { color: "#e6e6e6" },
  white: { color: "#ffffff" },
  button: {
    width: 18,
    height: 20,
    alignItems: "center",
    justifyContent: "center",
  },
  popup: { padding: 5, borderRadius: 13, backgroundColor: "#e6e7e6" },
  darkPopup: { backgroundColor: "#555555" },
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
      rows * extent < 2 ** 24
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
  const [tokens] = useState(() => ({
    field: newToken(),
    list: newToken(),
    button: newToken(),
  }));
  // The field's selection as JS last saw or requested it, for completion's
  // insertion test; native creates the field with a caret at the end.
  const caret = useRef<TextSelection>({
    anchor: text.length,
    head: text.length,
  });
  const dark = useColorScheme() === "dark";
  const ink = [styles.ink, dark && styles.darkInk];
  const open = openProp ?? popup.open;
  // An uncontrolled popup closes when the app filters every item away.
  if (openProp === undefined && popup.open && !items.length) {
    setPopup({ open: false, serial: popup.serial + 1 });
    setHighlight(NONE);
  }
  const shown = open && focused && items.length > 0;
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
          index = items.findIndex((item) => itemText(item).startsWith(next));
          full = index < 0 ? undefined : itemText(items[index] as Item);
        } else index = items.findIndex((item) => itemText(item) === full);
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
    onSubmit: () => onSubmit?.(text),
    onKeyDown({ key, modifiers }) {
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
      popup: declaration,
      onSelectionChange(next) {
        // Typing clears the native highlight; a completion's outlives that.
        if (!next.size && keys) return;
        setIntent(null);
        setHighlight(next);
        const [selected] = next.keys();
        onHighlightChange?.(
          items[items.findIndex((item, at) => keyOf(item, at) === selected)],
        );
      },
      onRowAction({ item, index }) {
        onSelect?.(item, index);
        const committed = itemText(item);
        if (!controlled) setLocalText(committed);
        request({
          text: committed,
          selection: { anchor: 0, head: committed.length },
        });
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

  return createElement(
    View,
    anchorProps(
      {
        style: styles.anchor,
        ...(hidden === undefined ? {} : { hidden }),
      },
      tokens.field,
    ),
    createElement(
      View,
      {
        style: [styles.field, dark && styles.darkField, style, styles.overflow],
      },
      createElement(TextInput, input),
      showButton === false
        ? null
        : createElement(
            Pressable,
            anchorProps<PressableProps>(
              {
                accessibilityRole: "button",
                accessibilityLabel: "Show suggestions",
                focusable: false,
                onPress: () => setOpen(!shown),
                style: styles.button,
              },
              tokens.button,
            ),
            createElement(
              Text,
              { accessibilityElementsHidden: true, style: ink },
              "⌄",
            ),
          ),
    ),
    // Keyed by the close count, so each open after a close is a new layer.
    createElement(Fragment, { key: popup.serial }, layer),
  );
}
