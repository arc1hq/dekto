import {
  Children,
  createElement,
  Fragment,
  isValidElement,
  type ReactNode,
  useMemo,
  useRef,
  useState,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { useColorScheme } from "./appearance.js";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import {
  Pressable,
  type PressableProps,
  ScrollView,
  Text,
  View,
} from "./components.js";
import { checkChildTypes, validateItemValue } from "./compound-children.js";
import type { FocusTargetProps } from "./focus-props.js";
import { AnchoredMenu, anchorProps, Menu, useAnchorToken } from "./menu.js";
import type { Chevron, Color, ColorValue, SystemColor } from "./protocol.js";
import {
  normalizeStyle,
  plainColor,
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
  extends Pick<FocusTargetProps, "ref">,
    Pick<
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
  /**
   * Text style shared by item titles and the trigger's value; its colour wins, and the
   * trigger's chevrons take it too, so a Picker on the app's own surface reads in
   * either appearance. The chevrons follow a `ColorPair` with the next render. They
   * draw one plain colour, so a `SystemColor` is refused as the colour here.
   */
  itemStyle?: StyleInput<TextStyle>;
  /** The open list's highlighted-item fill; see `Menu`'s `highlightColor`. */
  highlightColor?: string;
  /**
   * Applied directly to the trigger Pressable, which is also the menu anchor, over the
   * default face, which follows the window's appearance; its colours win while enabled.
   * A disabled Picker draws AppKit's disabled face, whatever this style's colours.
   */
  style?: StyleInput<ViewStyle>;
}

function PickerItem(_props: PickerItemProps): ReactNode {
  throw new TypeError("Picker.Item must be rendered inside a Picker");
}

/** A Picker's validated items, kept for as long as its `children` reference. */
interface ParsedItems {
  items: PickerItemProps[];
  /** Folded labels for closed type-select, built on the first key, not per parse. */
  folded?: { labels: string[]; maxPrefixLength: number };
  /** Zero-based item index by string value. */
  strings: Map<string, number>;
  /** Zero-based item index by number value, keyed by `String(value)`. */
  numbers: Map<string, number>;
}

// QuickJS-NG hashes a number Map key from its float64 bits so that small integers
// share a few buckets, which makes integer keys quadratic (1,000 inserts take 2 ms,
// string keys 0.09 ms). A number's string form is unique per number and, like Map's
// SameValueZero, maps -0 and 0 to one key.
function indexOf(parsed: ParsedItems, value: string | number) {
  return typeof value === "string"
    ? parsed.strings.get(value)
    : parsed.numbers.get(String(value));
}

const emptyItems = (): ParsedItems => ({
  items: [],
  strings: new Map(),
  numbers: new Map(),
});

function addItem(parsed: ParsedItems, child: unknown): void {
  if (child === null || child === undefined || typeof child === "boolean")
    return;
  if (!isValidElement<PickerItemProps>(child) || child.type !== PickerItem)
    throw new TypeError("Picker children must be Picker.Item elements");
  const item = child.props;
  if (typeof item.label !== "string")
    throw new TypeError("Picker.Item label must be a string");
  validateItemValue(item.value, "Picker");
  if (indexOf(parsed, item.value) !== undefined)
    throw new TypeError("Picker.Item values must be unique");
  const key = String(item.value);
  (typeof item.value === "string" ? parsed.strings : parsed.numbers).set(
    key,
    parsed.items.length,
  );
  parsed.items.push(item);
}

// Native menu matching folds Unicode scalars independently (including sigma). Folding
// waits for the first key so a re-render with fresh children pays nothing for it.
function foldedLabels(parsed: ParsedItems) {
  if (parsed.folded) return parsed.folded;
  const labels: string[] = [];
  let maxPrefixLength = 0;
  for (const item of parsed.items) {
    let folded = "";
    for (const character of item.label) folded += character.toLowerCase();
    labels.push(folded);
    maxPrefixLength = Math.max(maxPrefixLength, folded.length);
  }
  parsed.folded = { labels, maxPrefixLength };
  return parsed.folded;
}

// Children.forEach costs several times the item checks themselves in QuickJS, so
// arrays, elements and primitives, which it visits the same way in the same order,
// are walked directly. False means some other object (a portal, lazy, iterable or
// plain object) was found, which only React's own visitor handles.
function addDirect(parsed: ParsedItems, child: unknown): boolean {
  if (Array.isArray(child)) {
    for (const nested of child) if (!addDirect(parsed, nested)) return false;
    return true;
  }
  if (typeof child === "object" && child !== null && !isValidElement(child))
    return false;
  addItem(parsed, child);
  return true;
}

function parseItems(children: ReactNode): ParsedItems {
  checkChildTypes(children, "Picker children must be Picker.Item elements");
  const direct = emptyItems();
  if (addDirect(direct, children)) return direct;
  // Starts over, so every item before the exotic child is checked by React's
  // visitor too and the outcome is exactly the visitor's.
  const visited = emptyItems();
  try {
    Children.forEach(children, (child) => addItem(visited, child));
  } catch (error) {
    if (error instanceof TypeError) throw error;
    // React rejects object children before invoking the visitor.
    throw new TypeError("Picker children must be Picker.Item elements");
  }
  return visited;
}

// NSColor.labelColor under aqua: black at 216/255.
const LABEL_LIGHT = "#000000d8";

const styles = StyleSheet.create({
  trigger: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    height: 24,
    paddingHorizontal: 8,
    borderRadius: 5,
    borderWidth: 1,
    borderColor: "transparent",
    backgroundColor: AppKitColor.CONTROL_FILL_LIGHT,
    cursor: "pointer",
    minWidth: 100,
  },
  // NSPopUpButton's face, measured offscreen (PICKER-DARK, look-5): black (aqua) or white
  // (darkAqua) at 20/255 with no stroke, 235 on white and 47 on the 30 window, where
  // desk-5 read 236 and 47 on screen. Its frame is 24 pt tall at sizeToFit, as the
  // trigger is. The 1 pt border keeps its width for the focus ring and is clear
  // otherwise, and the shader blends the border over the face, so the face fills it.
  darkTrigger: { backgroundColor: AppKitColor.CONTROL_FILL_DARK },
  // NSPopUpButton keeps its value at the left and right-aligns its chevrons, whose ink
  // ends 10 pt from the face's right edge at every width (look-6's probe). The content
  // fills the trigger and spreads the two apart, at least 8 pt. The chevron View is its
  // ink box, so the 1 pt border, the 8 pt padding and a 1 pt margin end it 10 pt from
  // the edge; the margin is on the chevron so an app's padding still replaces the
  // trigger's.
  content: {
    flexDirection: "row",
    flexGrow: 1,
    alignItems: "center",
    justifyContent: "space-between",
    gap: 8,
  },
  chevron: { marginRight: 1 },
  // NSColor.controlAccentColor is the same in both appearances.
  focus: { borderColor: AppKitColor.ACCENT },
  // A disabled NSPopUpButton (look-4's headless probe): the same face as a disabled push
  // button and no stroke, so the border is transparent and the face fills it. Only the
  // value and chevron fade: Light's opaque black at 67/255 over that face lands on 181,
  // as desk-2 read AppKit's disabled title; Dark's labelColor at the shared opacity is
  // disabledControlTextColor, 92 over the face, as AppKit's.
  disabled: {
    backgroundColor: AppKitColor.DISABLED_FACE,
    borderColor: "transparent",
    cursor: "default",
  },
  fadedContent: { opacity: 67 / 255 },
  darkFadedContent: { opacity: AppKitOpacity.DISABLED },
  // NSColor.labelColor (look-6's headless probe: black at 216/255 under aqua, white at
  // 216/255 under darkAqua): 36 on the 235 Light face and 223 on the 47 Dark one,
  // AppKit's inks. Explicit colours, so the face, text and chevron flip in one batch. A
  // disabled Light trigger keeps opaque black, which its 67/255 fade lands on 181.
  value: { color: LABEL_LIGHT },
  disabledValue: { color: "#000000" },
  darkValue: { color: AppKitColor.LABEL_DARK },
  // NSColor.secondaryLabelColor: black at 127/255 is #808080 on white; white at
  // 140/255 in Dark.
  placeholder: { color: "#808080" },
  darkPlaceholder: { color: "#ffffff8c" },
});

// NSPopUpButton's up-and-down pair in the value's ink.
const LIGHT_CHEVRON = {
  direction: "up_down",
  color: [0, 0, 0, 216],
} as const satisfies Chevron;
const DISABLED_LIGHT_CHEVRON = {
  direction: "up_down",
  color: [0, 0, 0, 255],
} as const satisfies Chevron;
const DARK_CHEVRON = {
  direction: "up_down",
  color: [255, 255, 255, 216],
} as const satisfies Chevron;

/** The member of a declared colour that one appearance draws. */
function colorMember(
  color: Exclude<ColorValue, SystemColor>,
  dark: boolean,
): Color {
  if (color.length === 4) return color;
  const [red, green, blue, alpha, ...darkMember] = color;
  return dark ? darkMember : [red, green, blue, alpha];
}

/** A controlled, single-choice Picker; opening and navigation reuse Menu's native layer. */
export function Picker(props: PickerProps): ReactNode {
  const [open, setOpen] = useState(false);
  const token = useAnchorToken();
  const typing = useRef({
    prefix: "",
    lastKey: 0,
    consumedSpace: false,
    suppressPress: false,
  });
  if (props.selectedValue !== undefined)
    validateItemValue(props.selectedValue, "Picker");
  // A render that throws caches nothing, so bad children throw on every render.
  const parsed = useMemo(() => parseItems(props.children), [props.children]);
  const { items } = parsed;
  const selected =
    props.selectedValue === undefined
      ? -1
      : (indexOf(parsed, props.selectedValue) ?? -1);
  const text = items[selected]?.label ?? props.placeholder ?? "";
  const label = props["aria-label"] ?? props.accessibilityLabel;
  const enabled = props.enabled !== false;
  const dark = useColorScheme() === "dark";
  // An app's value colour, never the placeholder's, also draws the chevrons: the
  // default chevron ink is chosen for the default face only. `style` is a ViewStyle
  // and has no colour, so `itemStyle` is the one source.
  const appColor = normalizeStyle(props.itemStyle, "Text").color;
  // A chevron takes one colour, so a pair's member is chosen here, not natively. No
  // script knows what a name draws, and chevrons in another ink would be a silent miss
  // (HUE-1).
  if (typeof appColor === "string")
    throw new TypeError("Picker itemStyle.color: unsupported system colour");
  const appInk = appColor && colorMember(appColor, dark);
  // Checked while the list is closed too, under this component's name.
  plainColor(props.highlightColor, "Picker", "highlightColor");
  // A closed pop-up button: the label names it, the value is the shown text, and its
  // content is hidden below so the published node is childless.
  const trigger: PressableProps = {
    style: [
      styles.trigger,
      dark && styles.darkTrigger,
      props.style,
      !enabled && styles.disabled,
    ],
    focusable: enabled && "keyboard",
    accessibilityRole: "combobox",
    // Cut to the wire's limit by the declaration; the visible text is never cut.
    accessibilityValue: { text },
    accessibilityState: { disabled: !enabled, expanded: open },
  };
  if (props.ref !== undefined) trigger.ref = props.ref;
  if (label !== undefined) trigger.accessibilityLabel = label;
  if (props.accessibilityHint !== undefined)
    trigger.accessibilityHint = props.accessibilityHint;
  if (enabled) {
    const resetTyping = () => {
      typing.current.prefix = "";
      typing.current.consumedSpace = false;
      typing.current.suppressPress = false;
    };
    trigger.onPress = () => {
      if (typing.current.suppressPress) {
        typing.current.suppressPress = false;
        return;
      }
      resetTyping();
      setOpen(true);
    };
    trigger.onBlur = resetTyping;
    trigger.onKeyUp = ({ key }) => {
      if (key === "space") {
        // Native posts key-up immediately before its Space release press.
        typing.current.suppressPress = typing.current.consumedSpace;
        typing.current.consumedSpace = false;
      }
    };
    trigger.onKeyDown = ({ key, modifiers, repeat }) => {
      if (open) return;
      if (key === "up" || key === "down") {
        resetTyping();
        setOpen(true);
        return;
      }
      if (
        modifiers.control ||
        modifiers.alt ||
        modifiers.platform ||
        modifiers.function
      )
        return;
      const character = key === "space" ? " " : key;
      const code = character.codePointAt(0) ?? 0;
      if (
        character.length !== (code > 0xffff ? 2 : 1) ||
        code < 32 ||
        (code >= 127 && code <= 159) ||
        (code >= 0xd800 && code <= 0xdfff)
      )
        return;
      const state = typing.current;
      const now = performance.now();
      if (now - state.lastKey > 1000) state.prefix = "";
      if (character === " ") {
        if (!repeat) state.consumedSpace = state.prefix !== "";
        if (!state.consumedSpace) return;
      }
      const folded = character.toLowerCase();
      const { labels, maxPrefixLength } = foldedLabels(parsed);
      if (state.prefix === folded) state.prefix = "";
      // One extra unit records an unmatched overflow until expiry without allowing
      // a held key to grow the buffer indefinitely. No item-sized work on render.
      state.prefix = (state.prefix + folded).slice(0, maxPrefixLength + 1);
      state.lastKey = now;
      const prefix = state.prefix;
      const first =
        prefix.length > ((prefix.codePointAt(0) ?? 0) > 0xffff ? 2 : 1)
          ? selected
          : selected + 1;
      for (let offset = 0; offset < items.length; offset++) {
        const index = (Math.max(0, first) + offset) % items.length;
        const item = items[index];
        if (item?.enabled === false || !labels[index]?.startsWith(prefix))
          continue;
        if (item && index !== selected)
          props.onValueChange?.(item.value, index);
        return;
      }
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
          style: [
            styles.content,
            !enabled && (dark ? styles.darkFadedContent : styles.fadedContent),
          ],
        },
        createElement(
          Text,
          {
            style: [
              dark
                ? styles.darkValue
                : enabled
                  ? styles.value
                  : styles.disabledValue,
              props.itemStyle,
              selected < 0 &&
                (dark ? styles.darkPlaceholder : styles.placeholder),
            ],
          },
          text,
        ),
        createElement("View", {
          style: styles.chevron,
          chevron:
            appInk === undefined
              ? dark
                ? DARK_CHEVRON
                : enabled
                  ? LIGHT_CHEVRON
                  : DISABLED_LIGHT_CHEVRON
              : { direction: "up_down", color: appInk },
        }),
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
        ...(props.highlightColor === undefined
          ? {}
          : { highlightColor: props.highlightColor }),
        onRequestClose: () => setOpen(false),
      },
      // AnchoredMenu renders nothing while closed, so rows are built only when open.
      open &&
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
