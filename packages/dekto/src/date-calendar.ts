import {
  createElement,
  Fragment,
  type ReactNode,
  useContext,
  useEffect,
  useState,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { useColorScheme } from "./appearance.js";
import { AppKitColor } from "./appkit-palette.js";
import {
  civilFromDays,
  daysFromCivil,
  daysToISO,
  FIRST_DAY,
  isoToDays,
  LAST_DAY,
} from "./date-iso.js";
import { createEnvironmentStore } from "./environment.js";
import { useLocale } from "./locale.js";
import { RootPortalContext } from "./modal.js";
import { POPOVER_SHADOW } from "./popup-shadow.js";
import type { KeyEvent, Locale } from "./protocol.js";
import { type HostProps, newAnchorToken } from "./shadow-tree.js";
import {
  type ColorPair,
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

/** Options of the inline month calendar. */
interface DateCalendarOptions
  extends Pick<AccessibilityProps, "accessibilityLabel"> {
  /** Called with each date the user picks as `"YYYY-MM-DD"`; never for the app's own. */
  onChange?: (value: string) => void;
  /** Earliest selectable date, `"YYYY-MM-DD"`; default 0001-01-01. */
  minimumDate?: string;
  /** Latest selectable date, `"YYYY-MM-DD"`; default 9999-12-31, at least minimumDate. */
  maximumDate?: string;
  /** Refuses picks and focus, and dims the calendar. */
  disabled?: boolean;
  /**
   * The calendar box, after its default: AppKit's 138.5 × 148 frame, which it draws
   * 0.5 pt inside on the left, top and right (a 137.5 × 147.5 box with those margins),
   * and in Dark 1 pt inside on every side (a 136.5 × 146 box with 1 pt margins). A
   * wider `width` shares the extra among the seven columns evenly; a narrower one
   * keeps them 18.5 pt apart and lets them overflow.
   */
  style?: StyleInput<ViewStyle>;
}

/**
 * Dates are ISO `"YYYY-MM-DD"` strings for years 0001..9999. The calendar shows the
 * month of its value; a controlled calendar shows `value` until the app changes it.
 * The header's arrows and today dot page the shown month only, until the next pick
 * or value shows the value's month again.
 */
export type DateCalendarProps = DateCalendarOptions &
  (
    | {
        /** Controlled date, clamped to [minimumDate, maximumDate]. */
        value: string;
        defaultValue?: never;
      }
    | {
        value?: never;
        /** Initial date only, clamped; later changes are ignored. Default: today. */
        defaultValue?: string;
      }
  );

/** What both the inline calendar and the field's overlay draw. */
interface CalendarSpec {
  /** The selected epoch day, already in [min, max]; its month is shown. */
  days: number;
  min: number;
  max: number;
  disabled: boolean;
  /** False in the overlay: focus never enters it (A9). */
  focusable: boolean;
  /** True in the overlay, whose box is a popover panel (POPUP-DARK). */
  overlay: boolean;
  /** A day the user picks by click or key; may equal `days`. */
  pick: (days: number) => void;
  label: string | undefined;
  style: StyleInput<ViewStyle> | undefined;
}

/**
 * Node identity of one swapped pair: the cell for `date` takes key `key` and the cell
 * for `key` takes key `date`. Keys stay unique, and the grid's look never depends on it.
 */
interface Swap {
  key: string;
  date: string;
}

// Measured from NSDatePicker (CUA-2) in each appearance, which native chooses between
// (HUE-1): box fill and border (N8, in the styles), the day ink 38 / 223 and the
// adjacent-month ink 189 / 94 (AppKit's label and tertiary label colours), whose
// 189 / 94 also stands for the bottom edge's 193 / 88, and the 127 / 159 of the weekday
// row, arrows and today dot. Today's digit is the accent in Light; in Dark NSDatePicker
// draws it lighter than the selection accent, 79 158 248 on the box's 41 (CUA-7).
const INK: ColorPair = { light: "#262626", dark: "#dfdfdf" };
const DIM: ColorPair = { light: "#bdbdbd", dark: "#5e5e5e" };
const SECONDARY: ColorPair = { light: "#7f7f7f", dark: "#9f9f9f" };
const TODAY: ColorPair = { light: "#2962d9", dark: "#4f9ef8" };
// The field's overlay is a popover panel. On it Dark draws what macOS 27.2's graphical
// NSDatePicker reads inside an NSPopover over the 30 window (POPUP-DARK): panel 55,
// hairline 82 and adjacent-month days 105, with Popover's rim. The selected fill (70
// there too) and every other ink are the inline calendar's, and Light is unchanged.
const PANEL_DIM: ColorPair = { light: "#bdbdbd", dark: "#696969" };

// Positions are NSDatePicker's (CUA-2 to CUA-4 captures, in points from its
// 138.5 × 148 frame): a 0.5 pt border drawn 0.5 pt inside the frame on the left, top
// and right and flush with its bottom, where the edge is heavier (in Dark 1 pt inside
// on every side, the content unmoved: CUA-4's 273 × 292 px box); title ink at x 4,
// arrows and dot 14.5 pt apart centred at x 100.5, 115 and 129.5 and y 10, weekday
// ink centred at y 28.75, the hairline at y 37, the first row of digits at y 43.5.
// Columns are 18.5 pt apart and rows 18; a selected day's fill is 19 × 16 with
// radius 3, at x 3.5 and y 38.5 for the first cell. Digits and weekday names end
// 2.25 pt left of the fill's right edge: their ink ends 3 pt inside it, less SF's
// 0.75 pt side bearing. That is AppKit's default frame, which a graphical NSDatePicker
// still draws exactly so on macOS 27.2 (CAL-WIDTH). The seven columns are sevenths of a
// 129.5 pt span, 7 × 18.5, that starts at the content's left edge and ends 3 pt before
// its right one: the default box gives exactly that span, and a wider box (an app's
// `width`) shares the extra among the columns evenly, the weekday row, the cells and
// their press tiles alike. A narrower box keeps the 129.5 pt and lets it overflow, as
// the fixed columns did.
const styles = StyleSheet.create({
  // The margins are the frame's undrawn 0.5 pt; content stays where it was.
  box: {
    width: 137.5,
    height: 147.5,
    marginTop: 0.5,
    marginHorizontal: 0.5,
    paddingHorizontal: 2,
    borderWidth: 0.5,
    borderColor: { light: "#e8e8e8", dark: "#383838" },
    backgroundColor: { light: "#ffffff", dark: "#292929" },
  },
  panelBox: {
    borderColor: { light: "#e8e8e8", dark: AppKitColor.POPUP_RIM_DARK },
    backgroundColor: { light: "#ffffff", dark: AppKitColor.POPUP_PANEL_DARK },
  },
  // Dark's box, 0.5 pt further in on the left, top and right and 1 pt at the bottom;
  // the padding and the header's margin keep every row and column where Light has it.
  darkBox: {
    width: 136.5,
    height: 146,
    marginTop: 1,
    marginHorizontal: 1,
    marginBottom: 1,
    paddingHorizontal: 1.5,
  },
  // Inside the bottom border, which paints over children: AppKit's 1 pt bottom.
  bottom: {
    position: "absolute",
    left: 0,
    right: 0,
    bottom: 0,
    height: 0.5,
    backgroundColor: DIM,
  },
  row: { flexDirection: "row", alignItems: "center" },
  header: {
    height: 21,
    paddingBottom: 2.5,
    marginRight: -1.25,
  },
  title: {
    flex: 1,
    minWidth: 0,
    fontSize: 13,
    fontWeight: "bold",
    color: INK,
  },
  button: { width: 14.5, textAlign: "center", color: SECONDARY },
  // The weekday row's columns: the 129.5 pt span, at least, as the grid's.
  weekdays: { height: 14.5, paddingRight: 3, minWidth: 132.5 },
  // One row of a column's width; a wider name is clipped rather than wrapped. The box
  // is shifted left so its end is the digits' and a name gets the full pitch. macOS
  // 27.2's names are heavier than regular, near medium, which the system font draws
  // as regular here; semibold is the nearest weight drawn (WEEKDAY-WEIGHT). Its widest
  // en and de names are 17.0 and 16.7 pt, inside the 18.5 pt column.
  label: {
    flex: 1,
    minWidth: 0,
    marginLeft: -1.25,
    marginRight: 1.25,
    fontSize: 11,
    fontWeight: "semibold",
    textAlign: "end",
    color: SECONDARY,
  },
  // Under the weekday row (N6).
  hairline: {
    height: 1,
    marginVertical: 0.5,
    backgroundColor: { light: "#e6e6e6", dark: "#3d3d3d" },
  },
  panelHairline: { backgroundColor: { light: "#e6e6e6", dark: "#525252" } },
  // The column span; cells are placed in sevenths of it.
  grid: { height: 108, marginRight: 3, minWidth: 129.5 },
  // AppKit's ring goes round the 138.5 × 148 frame in both appearances, and the box is not
  // that frame. So the grid is in a View that is: its margins reach from the content to the
  // frame's edges and its padding puts the grid back, so nothing else moves. Native finds it
  // as the parent of the focused day's group. It takes no press from the header under it.
  // In a box an app's padding makes too short it gives way as the grid in it did.
  frame: {
    flexGrow: 1,
    minHeight: 0,
    marginTop: -38.5,
    marginBottom: -0.5,
    marginHorizontal: -3,
    paddingTop: 38.5,
    paddingBottom: 0.5,
    paddingHorizontal: 3,
  },
  darkFrame: { marginBottom: -1.5, paddingBottom: 1.5 },
  // A cell is the selected fill: its column, from 0.5 pt into it to 1 pt into the next.
  cell: {
    position: "absolute",
    marginLeft: 0.5,
    marginRight: -1,
    height: 16,
    borderRadius: 3,
  },
  // The selected day: grey (N9), and while the grid holds the focus the selection colour,
  // which is what A7 and CUA-2 read as #2962d9 and #2458ca off a P3 display.
  selected: { backgroundColor: { light: "#dcdcdc", dark: "#464646" } },
  emphasized: { backgroundColor: "selection" },
  emphasizedDigits: { color: "#ffffff" },
  dimmed: { opacity: 0.5 },
});

// The cell's digits also take its presses on a column-wide tile (18.5 × 18 at the
// default width), from the fill's left edge and 2 pt above it to the fill's bottom:
// each row owns the whole 2 pt band above it and nothing below the last row picks a
// day, as AppKit's (C4-4).
// A 14 pt line 1 pt below the fill's top centres the digits where a 16 pt line at its
// top did (GPUI splits the leading evenly), and fits the tile; the right padding keeps
// the digits' end.
const DIGITS = {
  position: "absolute",
  left: 0,
  right: 0.5,
  top: -2,
  height: 18,
  paddingTop: 4,
  paddingRight: 1.75,
  fontSize: 11,
  lineHeight: 14,
  textAlign: "end",
} as const satisfies TextStyle;

/** `count` sevenths of the column span, as a percentage inset. */
const sevenths = (count: number) => `${(count * 100) / 7}%` as const;

/** Each ink's whole digit style, registered, so every day in it shares one. */
const digitStyles = StyleSheet.create({
  ink: { ...DIGITS, color: INK },
  dim: { ...DIGITS, color: DIM },
  panelDim: { ...DIGITS, color: PANEL_DIM },
  today: { ...DIGITS, color: TODAY },
});

/** `value` written with the locale's digits, zero-padded to `width`. */
function digits(locale: Locale, value: number, width = 1): string {
  return String(value)
    .padStart(width, "0")
    .replace(/\d/g, (digit) => locale.digits[Number(digit)] ?? digit);
}

/** 0 for Sunday; 1970-01-01, day 0, was a Thursday. */
const weekday = (days: number) => (((days + 4) % 7) + 7) % 7;

/**
 * `days` spelled by `long_date_pattern` (the v45 grammar), as native spells the
 * field's accessible value: quoted text, `''`, y, M/MM/MMMM, d/dd and E/EEEE.
 */
function longDate(locale: Locale, days: number): string {
  const { year, month, day } = civilFromDays(days);
  return locale.long_date_pattern.replace(
    /'((?:[^']|'')*)'|([A-Za-z])\2*/g,
    (token, quoted: string | undefined, letter: string | undefined) =>
      quoted !== undefined
        ? quoted.replace(/''/g, "'") || "'"
        : letter === "y"
          ? digits(locale, year)
          : letter === "M" && token.length > 2
            ? (locale.months[month - 1] ?? "")
            : letter === "M"
              ? digits(locale, month, token.length)
              : letter === "d"
                ? digits(locale, day, token.length)
                : (locale.weekdays[weekday(days)] ?? ""),
  );
}

const clamp = (days: number, min: number, max: number) =>
  Math.min(max, Math.max(min, days));

/** The epoch day of the local calendar day now, read with the local getters. */
function readToday(): number {
  const now = new Date();
  return daysFromCivil(now.getFullYear(), now.getMonth() + 1, now.getDate());
}

// Every delivery has a new revision. A republish for a time-zone change carries an
// equal locale, which useLocale ignores, so "today" listens to the revision instead.
const revision = /* @__PURE__ */ createEnvironmentStore<number>(
  (snapshot) => snapshot.revision,
  "DateCalendar listener failed",
);

/**
 * Today's epoch day, refreshed at the next local midnight and on each environment
 * delivery. One timer while mounted; a refresh that finds the same day renders nothing.
 */
function useToday(): number {
  const [today, setToday] = useState(readToday);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new day re-arms the timer for the next midnight.
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const arm = () => {
      clearTimeout(timer);
      const now = new Date();
      // A new day rerenders, and this effect then arms the next midnight.
      timer = setTimeout(
        () => setToday(readToday()),
        new Date(
          now.getFullYear(),
          now.getMonth(),
          now.getDate() + 1,
        ).getTime() - now.getTime(),
      );
    };
    arm();
    const unsubscribe = revision.subscribe(() => {
      setToday(readToday());
      arm();
    });
    return () => {
      unsubscribe();
      clearTimeout(timer);
    };
  }, [today]);
  return today;
}

const EDGE: Record<string, number> = { up: -7, down: 7, left: -1, right: 1 };

/** Year × 12 + month − 1 of an epoch day: consecutive months differ by one. */
function monthOf(days: number): number {
  const { year, month } = civilFromDays(days);
  return year * 12 + month - 1;
}

/** The epoch day of `day` in month index `index`, the day clamped to its length. */
function dayIn(index: number, day: number): number {
  const year = Math.floor(index / 12);
  const month = (index % 12) + 1;
  // Day 0 of the next month is this month's last; month 13 is January (date-iso).
  return Math.min(
    daysFromCivil(year, month, day),
    daysFromCivil(year, month + 1, 0),
  );
}

function Calendar(spec: CalendarSpec): ReactNode {
  const { days, min, max, disabled, focusable, overlay } = spec;
  const locale = useLocale();
  // For the box's geometry alone, which native does not resolve: its colours turn at once.
  const dark = useColorScheme() === "dark";
  const today = useToday();
  const [swap, setSwap] = useState<Swap | null>(null);
  /** The key of the cell that shows `date`: the swapped pair trades keys. */
  const keyAt = (date: string) =>
    date === swap?.date ? swap.key : date === swap?.key ? swap.date : date;
  // The focused cell's key, whether an Enter is down whose press may follow, and the arrow
  // whose native press JS turns into a move from the value. Handlers write it; render
  // reads only the key, after a new value.
  const [focus] = useState(() => ({ key: "", enter: false, delta: 0 }));
  // The value last rendered, and the month the header paged to while it was the
  // value, or 0 (no real month: years start at 1). Any new value, and any pick,
  // shows the value's month again (R6), so a value that returns to `days` later
  // never revives a paged month. A new value the app sets while the grid holds
  // focus takes the focused node, so the ring follows the value and never stays on
  // a day its month shows grey (CAL-GREY). It rides the commit that shows the
  // value; a pick's pending swap, below, overrides it. The render that finds a new
  // value is redone before it commits, so its stale month is never shown.
  const [view, setView] = useState({ days, month: 0 });
  if (view.days !== days) {
    setView({ days, month: 0 });
    if (focus.key && keyAt(daysToISO(days)) !== focus.key)
      setSwap({ key: focus.key, date: daysToISO(days) });
  }
  const paged = view.month;
  // A JS move's swap waits for its day to become the value: an app that rejects the
  // pick, or accepts it later, never strands the focused node on an absent day.
  const [pending, setPending] = useState<Swap | null>(null);
  if (pending && daysToISO(days) === pending.date) {
    setSwap(pending.key === pending.date ? null : pending);
    setPending(null);
  }
  /**
   * A day JS picks, by click or key, while native focus is on the cell keyed `key`:
   * that node takes the day once the value is that day, so an app that rejects the
   * pick, or accepts it later, never strands the focused node on an absent day.
   * When the pick leaves the value's month, or the grid is paged, the value's month
   * shows at once with that node on the value: an app that refuses the day, or a
   * range that refuses the move (C4-6), leaves the ring there and never on another
   * month's grey day (CAL-GREY); an accepting app's new value wins in the same
   * commit through the pending swap.
   */
  const move = (key: string, next: number) => {
    next = clamp(next, min, max);
    const iso = daysToISO(days);
    if (next !== days) {
      setPending({ key, date: daysToISO(next) });
      spec.pick(next);
    }
    if (paged || monthOf(next) - monthOf(days)) {
      setView({ days, month: 0 });
      setSwap(key === iso ? null : { key, date: iso });
    }
  };
  const shown = paged || monthOf(days);
  const first = dayIn(shown, 1);
  const { year, month } = civilFromDays(first);
  const start = first - ((weekday(first) - locale.first_weekday + 8) % 7);
  // Native's Tab and Shift+Tab enter the grid on its `selected` day, the value. In a
  // month paged away from it they enter on the shown month's first day in range,
  // never on a grey day of an adjacent month (CAL-GREY), through the grid's declared
  // entry cell (v52), so `selected` stays on the value.
  const entry =
    focusable && shown - monthOf(days)
      ? clamp(first, min, max) - start
      : undefined;
  // AppKit shows "Nov 2026"; spoken labels keep the full month name.
  const yearText = digits(locale, year);
  const title = `${locale.months_standalone_abbreviated[month - 1] ?? ""} ${yearText}`;
  const spoken = `${locale.months_standalone[month - 1] ?? ""} ${yearText}`;
  /**
   * A header button: shows a month back or ahead, or today's month for 0, if it has
   * a day in range. The value stays. A focused cell's node moves to the shown month's
   * day with the value's day number (clamped to the month and range), so focus, and
   * native emphasis, stay in the grid; paging back to the value's month puts it on
   * the value again.
   */
  const header = (label: string, delta: number, glyph: string) =>
    createElement(
      "Text",
      {
        accessibilityRole: "button",
        accessibilityLabel: label,
        ...(!disabled && {
          onPress() {
            const target = delta ? shown + delta : monthOf(readToday());
            if (target < monthOf(min) || target > monthOf(max)) return;
            setView({ days, month: target });
            const date = daysToISO(
              clamp(dayIn(target, civilFromDays(days).day), min, max),
            );
            if (focus.key)
              setSwap(date === focus.key ? null : { key: focus.key, date });
          },
        }),
        // SF's ◀ ▶ at 10 pt are 6.25 pt (AppKit 6 × 7) and its ● at 9 pt is AppKit's
        // 7 pt dot.
        style: [styles.button, { fontSize: delta ? 10 : 9 }],
      },
      glyph,
    );
  // A short name longer than three code units, or wide (CJK "周日"), cannot fit the
  // 18.5 pt column, so the row takes the very short names ("日"); the clip is the
  // last resort for a name still too wide.
  const weekdays = locale.weekdays_standalone_short.some(
    (name) => name.length > 3 || (name > "\u1100" && name.length > 1),
  )
    ? locale.weekdays_very_short
    : locale.weekdays_standalone_short;
  const cells: ReactNode[] = [];
  for (let index = 0; index < 42; index++) {
    const day = start + index;
    const iso = daysToISO(day);
    const key = keyAt(iso);
    const enabled = !disabled && day >= min && day <= max;
    const selected = day === days;
    const civil = civilFromDays(day);
    const props: HostProps = {
      accessibilityRole: "button",
      accessibilityLabel: longDate(locale, day),
      accessibilityState: selected
        ? { selected: true, disabled: !enabled }
        : { disabled: !enabled },
      focusable: enabled && focusable,
      style: [
        styles.cell,
        {
          left: sevenths(index % 7),
          right: sevenths(6 - (index % 7)),
          top: Math.floor(index / 7) * 18,
        },
        // Unemphasized: AppKit's grey with the ink it would have anyway.
        selected && styles.selected,
      ],
    };
    const text: HostProps = {
      accessibilityElementsHidden: true,
      style:
        digitStyles[
          !enabled || civil.month !== month
            ? overlay
              ? "panelDim"
              : "dim"
            : day === today
              ? "today"
              : "ink"
        ],
    };
    // Accent and white only while the grid holds focus in the key window; native
    // applies both on focus and activation changes with no JS (protocol v49): the
    // cell owns its digits' overlay too.
    if (selected) {
      props.selectedStyle = styles.emphasized;
      text.selectedStyle = styles.emphasizedDigits;
    }
    if (enabled) {
      // A click presses the digits: their tile covers the cell, all but 0.5 pt at the end
      // of the last column (C4-4).
      const press = () => {
        if (focus.delta) move(key, days + focus.delta);
        // While paged, or for another month's day, the pick is a move; a day of
        // the value's month is a plain pick, which keeps an edge page's swap.
        else if (paged || monthOf(day) - monthOf(days)) move(key, day);
        else spec.pick(day);
        focus.delta = 0;
      };
      text.onPress = press;
      // Native presses the cell itself for keys and assistive technology. A11 gives Return
      // no meaning, so its press is ignored. That press goes to a default button where
      // there is one (HUE-1), so the record also ends with the key and with the focus.
      props.onPress = () => {
        if (focus.enter && focus.key === key) focus.enter = false;
        else press();
      };
      props.onKeyUp = () => {
        focus.enter = false;
      };
      props.onFocus = () => {
        focus.key = key;
      };
      props.onBlur = () => {
        if (focus.key === key) focus.key = "";
        focus.enter = false;
      };
      props.onKeyDown = ({ key: name, modifiers, repeat }: KeyEvent) => {
        focus.enter = name === "enter" && !repeat;
        // Native ignores modified arrows in a grid, and so does JS.
        const delta =
          modifiers.control ||
          modifiers.alt ||
          modifiers.platform ||
          modifiers.function
            ? 0
            : (EDGE[name] ?? 0);
        const target = index + delta;
        const inside = target >= 0 && target < 42;
        // After header paging the first arrow acts from the value, as AppKit's
        // does (C3-8). Native has already moved focus and will press the new cell
        // whenever the next day that way is in range (its clamp walks the days in
        // between); that press moves from the value instead, so the node native
        // focused takes the value's new day. Otherwise native stays put, as it
        // does for a target past the grid's edge, where AppKit pages (A10), so JS
        // moves now.
        focus.delta =
          paged && inside && clamp(day + delta, min, max) !== day ? delta : 0;
        if (delta && !focus.delta && (paged || !inside))
          move(key, (paged ? days : day) + delta);
      };
    }
    cells.push(
      createElement(
        "View",
        { ...props, key },
        createElement("Text", text, digits(locale, civil.day)),
      ),
    );
  }
  return createElement(
    "View",
    {
      style: [
        styles.box,
        overlay && styles.panelBox,
        dark && styles.darkBox,
        disabled && styles.dimmed,
        spec.style,
      ],
    },
    createElement(
      "View",
      { style: [styles.row, styles.header, dark && { marginTop: -0.5 }] },
      createElement(
        "Text",
        {
          accessibilityRole: "header",
          accessibilityLabel: spoken,
          numberOfLines: 1,
          style: styles.title,
        },
        title,
      ),
      header("Previous month", -1, "◀"),
      header("Today", 0, "●"),
      header("Next month", 1, "▶"),
    ),
    createElement(
      "View",
      {
        accessibilityElementsHidden: true,
        style: [styles.row, styles.weekdays],
      },
      Array.from({ length: 7 }, (_, column) =>
        createElement(
          "Text",
          {
            key: column,
            numberOfLines: 1,
            ellipsizeMode: "clip",
            style: styles.label,
          },
          weekdays[(locale.first_weekday - 1 + column) % 7],
        ),
      ),
    ),
    createElement("View", {
      style: [styles.hairline, overlay && styles.panelHairline],
    }),
    createElement(
      "View",
      { focusRing: true, style: [styles.frame, dark && styles.darkFrame] },
      createElement(
        "View",
        {
          focusGroup: {
            orientation: "both",
            columns: 7,
            wrap: false,
            activation: "automatic",
          },
          focusEntry: entry,
          accessibilityRole: "grid",
          accessibilityLabel: spec.label ?? spoken,
          style: styles.grid,
        },
        cells,
      ),
    ),
    createElement("View", {
      style: styles.bottom,
    }),
  );
}

/**
 * A month calendar (AppKit's clockAndCalendar, date only): Left/Right move a day and
 * Up/Down a week natively, picking as they move, while JS is busy too; moving onto
 * an adjacent month's day pages to it. Gregorian; names and digits from the locale.
 */
export function DateCalendar(props: DateCalendarProps): ReactNode {
  const { value, defaultValue, onChange, disabled = false } = props;
  const min =
    props.minimumDate === undefined
      ? FIRST_DAY
      : isoToDays(props.minimumDate, "DateCalendar");
  const max =
    props.maximumDate === undefined
      ? LAST_DAY
      : isoToDays(props.maximumDate, "DateCalendar");
  const initial =
    defaultValue === undefined
      ? readToday()
      : isoToDays(defaultValue, "DateCalendar");
  const [local, setLocal] = useState(initial);
  const days = clamp(
    value === undefined ? local : isoToDays(value, "DateCalendar"),
    min,
    max,
  );
  if (
    min > max ||
    typeof disabled !== "boolean" ||
    (value !== undefined && defaultValue !== undefined)
  )
    throw new TypeError(
      "DateCalendar needs minimumDate <= maximumDate, boolean disabled, and value or defaultValue",
    );
  return createElement(Calendar, {
    days,
    min,
    max,
    disabled,
    focusable: true,
    overlay: false,
    pick(next) {
      if (next === days) return;
      if (value === undefined) setLocal(next);
      onChange?.(daysToISO(next));
    },
    label: props.accessibilityLabel,
    style: props.style,
  });
}

/** Internal: what DatePicker hands its overlay field. */
export interface CalendarFieldSpec {
  /** The Stepper's host props as DatePicker declares them without the overlay. */
  host: HostProps;
  /** The epoch day of `value`, or of the initial date when uncontrolled. */
  days: number;
  onChange: ((value: string) => void) | undefined;
}

/**
 * Internal: DatePicker's field with `calendarOverlay`. Native holds a controlled
 * Stepper so a day click can request its value; an uncontrolled picker keeps the
 * date in state. The anchor View takes the field's primary press, since a Stepper
 * posts none. Return toggles it and a press opens it; a day click keeps it open;
 * Escape, blur and native light dismiss close it. Each close counts a serial that keys the layer,
 * because native never shows a dismissed popover again.
 */
export function CalendarField(spec: CalendarFieldSpec): ReactNode {
  const { host, onChange } = spec;
  // DatePicker always declares the range and exactly one of value and default_value.
  const {
    default_value: _,
    min = FIRST_DAY,
    max = LAST_DAY,
    ...stepper
  } = host.stepper ?? {};
  const controlled = stepper.value !== undefined;
  const [local, setLocal] = useState(spec.days);
  const [popup, setPopup] = useState({ open: false, serial: 0 });
  const [token] = useState(newAnchorToken);
  const portal = useContext(RootPortalContext);
  if (!portal)
    throw new Error(
      "DatePicker must be rendered inside a Dekto createRoot tree",
    );
  const days = clamp(controlled ? spec.days : local, min, max);
  const set = (next: number) => {
    if (!controlled) setLocal(next);
    onChange?.(daysToISO(next));
  };
  const setOpen = (open: boolean) => {
    if (open !== popup.open)
      setPopup({ open, serial: popup.serial + (open ? 0 : 1) });
  };
  const field: HostProps = {
    ...host,
    onValueChange: set,
    onKeyDown(event) {
      const { key, modifiers, repeat } = event;
      if (!repeat && !Object.values(modifiers).includes(true)) {
        // Return toggles, as AppKit's does, after a day click too (C3-6).
        if (key === "enter") setOpen(!popup.open);
        if (key === "escape") setOpen(false);
      }
      host.onKeyDown?.(event);
    },
    onBlur() {
      setOpen(false);
      host.onBlur?.();
    },
    stepper: { ...stepper, min, max, value: days, value_change: true },
  };
  return createElement(
    Fragment,
    null,
    createElement(
      "View",
      {
        anchor: token,
        accessibilityRole: "none",
        onPress: () => setOpen(!stepper.disabled),
      },
      createElement("Stepper", field),
    ),
    createElement(
      Fragment,
      { key: popup.serial },
      popup.open &&
        portal(
          createElement(
            "PopoverLayer",
            {
              layer: {
                popover: {
                  anchor: token,
                  side: "bottom",
                  align: "start",
                  offset: 2,
                  match_width: false,
                  navigation: "none",
                },
              },
              onRequestClose: () => setOpen(false),
            },
            createElement(Calendar, {
              days,
              min,
              max,
              disabled: false,
              focusable: false,
              overlay: true,
              // The overlay stays open after a day click, as AppKit's does (R5).
              pick(next) {
                if (next !== days) set(next);
              },
              label: undefined,
              // The layer has no box of its own, so the calendar's box casts the
              // shadow every other non-menu popover layer has.
              style: POPOVER_SHADOW,
            }),
          ),
        ),
    ),
  );
}
