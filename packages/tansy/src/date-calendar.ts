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
import type { KeyEvent, Locale } from "./protocol.js";
import type { AnchorToken, HostProps } from "./shadow-tree.js";
import { type StyleInput, StyleSheet, type ViewStyle } from "./style.js";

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
  /** The calendar box, after its 138.5 × 148 default. */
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

/**
 * Box fill, box border, ink, dim ink, accent, unemphasized selection fill, the
 * secondary grey of the weekday row and header controls, and the weekday hairline.
 */
type Palette = readonly [
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
];

// The accent is A7's rendered system accent and the ink ComboBox's text (CB-0); the
// dim ink is a tertiary grey. The rest is measured from NSDatePicker (CUA-2): box
// fill and border (N8), selected-day grey (N9), the 127 / 159 of the weekday row,
// arrows and today dot, and the hairline under the weekday row (N6).
const LIGHT: Palette = [
  "#ffffff",
  "#e8e8e8",
  "#222222",
  "#a6a6a6",
  "#2962d9",
  "#dcdcdc",
  "#7f7f7f",
  "#e6e6e6",
];
const DARK: Palette = [
  "#292929",
  "#383838",
  "#e6e6e6",
  "#6e6e6e",
  "#2458ca",
  "#464646",
  "#9f9f9f",
  "#3d3d3d",
];

// Positions are NSDatePicker's (CUA-2 captures, in points from the box's outer
// edge): title ink at x 4, arrows and dot 14.5 pt apart centred at x 100.5, 115 and
// 129.5 and y 10, weekday ink centred at y 28.75, the hairline at y 36.5, the first
// row of digits at y 43. Digits and weekday names end 2.25 pt left of the column's
// right edge: their ink ends 3 pt inside the selected fill, less SF's 0.75 pt side
// bearing.
const styles = StyleSheet.create({
  box: {
    width: 138.5,
    height: 148,
    paddingHorizontal: 5.25,
    borderWidth: 1,
  },
  row: { flexDirection: "row", alignItems: "center" },
  header: {
    height: 21,
    paddingBottom: 2.5,
    marginLeft: -3.25,
    marginRight: -4.5,
  },
  title: {
    flex: 1,
    minWidth: 0,
    fontSize: 13,
    fontWeight: "bold",
  },
  button: { width: 14.5, textAlign: "center" },
  // One row of up to 18 pt; a wider name is clipped rather than wrapped. The box is
  // shifted left by the right inset so a name gets the column's full 18 pt.
  label: {
    width: 18,
    marginLeft: -2.25,
    marginRight: 2.25,
    fontSize: 11,
    textAlign: "end",
  },
  hairline: { height: 1, marginHorizontal: -3.25, marginBottom: 1 },
  grid: { height: 108 },
  // A reserved transparent border becomes Button's pale blue focus ring (A7).
  cell: {
    position: "absolute",
    width: 18,
    height: 18,
    borderWidth: 1,
    borderColor: "transparent",
    borderRadius: 4,
    paddingRight: 1.25,
    fontSize: 11,
    lineHeight: 16,
    textAlign: "end",
  },
  ring: { borderColor: "#99caff" },
  today: { fontWeight: "bold" },
  dimmed: { opacity: 0.5 },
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
  const { days, min, max, disabled, focusable } = spec;
  const locale = useLocale();
  const [box, border, ink, dim, accent, grey, secondary, hairline] =
    useColorScheme() === "dark" ? DARK : LIGHT;
  const today = useToday();
  // The month the header paged to, valid only while the value is still `days`:
  // any new value, and any pick, shows the value's month again (R6). A stale one is
  // dropped, so a value that returns to `days` later never revives it.
  const [view, setView] = useState<{ days: number; month: number } | null>(
    null,
  );
  if (view && view.days !== days) setView(null);
  const [swap, setSwap] = useState<Swap | null>(null);
  // A JS move's swap waits for its day to become the value: an app that rejects the
  // pick, or accepts it later, never strands the focused node on an absent day.
  const [pending, setPending] = useState<Swap | null>(null);
  if (pending && daysToISO(days) === pending.date) {
    setSwap(pending.key === pending.date ? null : pending);
    setPending(null);
  }
  // Read only in handlers: the focused cell's key and whether its last key was Enter.
  const [focus] = useState(() => ({ key: "", enter: false }));
  const pick = (next: number) => {
    setView(null);
    spec.pick(next);
  };
  /** A day JS moves to while native focus stays put: that cell takes the new day. */
  const move = (key: string, next: number) => {
    next = clamp(next, min, max);
    if (next === days) return;
    const date = daysToISO(next);
    if (key) setPending({ key, date });
    pick(next);
  };
  const shown = view && view.days === days ? view.month : monthOf(days);
  const first = dayIn(shown, 1);
  const { year, month } = civilFromDays(first);
  const start = first - ((weekday(first) - locale.first_weekday + 8) % 7);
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
        style: [styles.button, { color: secondary, fontSize: delta ? 10 : 9 }],
      },
      glyph,
    );
  // A short name longer than three code units, or wide (CJK "周日"), cannot fit the
  // 18 pt column, so the row takes the very short names ("日"); the clip is the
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
    const key =
      iso === swap?.date ? swap.key : iso === swap?.key ? swap.date : iso;
    const enabled = !disabled && day >= min && day <= max;
    const selected = day === days;
    const civil = civilFromDays(day);
    const props: HostProps = {
      accessibilityRole: "button",
      accessibilityLabel: longDate(locale, day),
      accessibilityState: selected
        ? { selected, disabled: !enabled }
        : { disabled: !enabled },
      focusable: enabled && focusable,
      focusStyle: styles.ring,
      style: [
        styles.cell,
        {
          left: (index % 7) * 18,
          top: Math.floor(index / 7) * 18,
          color:
            !enabled || civil.month !== month
              ? dim
              : day === today
                ? accent
                : ink,
        },
        day === today && styles.today,
        // Unemphasized: AppKit's grey with the ink it would have anyway.
        selected && { backgroundColor: grey },
      ],
    };
    // Accent and white only while the grid holds focus in the key window; native
    // applies it on focus and activation changes with no JS (protocol v49).
    if (selected)
      props.selectedStyle = { backgroundColor: accent, color: "#ffffff" };
    if (enabled) {
      props.onPress = () => {
        // Native presses the focused cell on Return; A11 gives Return no meaning.
        if (focus.enter && focus.key === key) focus.enter = false;
        else pick(day);
      };
      props.onFocus = () => {
        focus.key = key;
      };
      props.onBlur = () => {
        if (focus.key === key) focus.key = "";
      };
      props.onKeyDown = ({ key: name, modifiers, repeat }: KeyEvent) => {
        focus.enter = name === "enter" && !repeat;
        const delta = EDGE[name] ?? 0;
        const target = index + delta;
        // Native consumes an arrow past the grid's edge without a move; AppKit
        // pages there, so JS does, clamped to the range like A10.
        if (
          delta &&
          (target < 0 || target > 41) &&
          !(
            modifiers.control ||
            modifiers.alt ||
            modifiers.platform ||
            modifiers.function
          )
        )
          move(key, day + delta);
      };
    }
    cells.push(
      createElement("Text", { ...props, key }, digits(locale, civil.day)),
    );
  }
  return createElement(
    "View",
    {
      style: [
        styles.box,
        { backgroundColor: box, borderColor: border },
        disabled && styles.dimmed,
        spec.style,
      ],
    },
    createElement(
      "View",
      { style: [styles.row, styles.header] },
      createElement(
        "Text",
        {
          accessibilityRole: "header",
          accessibilityLabel: spoken,
          numberOfLines: 1,
          style: [styles.title, { color: ink }],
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
        style: [styles.row, { height: 14.5 }],
      },
      Array.from({ length: 7 }, (_, column) =>
        createElement(
          "Text",
          {
            key: column,
            numberOfLines: 1,
            ellipsizeMode: "clip",
            style: [styles.label, { color: secondary }],
          },
          weekdays[(locale.first_weekday - 1 + column) % 7],
        ),
      ),
    ),
    createElement("View", {
      style: [styles.hairline, { backgroundColor: hairline }],
    }),
    createElement(
      "View",
      {
        focusGroup: {
          orientation: "both",
          columns: 7,
          wrap: false,
          activation: "automatic",
        },
        accessibilityRole: "grid",
        accessibilityLabel: spec.label ?? spoken,
        style: styles.grid,
      },
      cells,
    ),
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

const newToken = (): AnchorToken => ({ target: null });

/**
 * Internal: DatePicker's field with `calendarOverlay`. Native holds a controlled
 * Stepper so a day click can request its value; an uncontrolled picker keeps the
 * date in state. The anchor View takes the field's primary press, since a Stepper
 * posts none. Opening is Return or a press; a day click keeps it open; Escape, blur
 * and native light dismiss close it. Each close counts a serial that keys the layer,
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
  const [token] = useState(newToken);
  const portal = useContext(RootPortalContext);
  if (!portal)
    throw new Error(
      "DatePicker must be rendered inside a Tansy createRoot tree",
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
        if (key === "enter") setOpen(true);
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
              // The overlay stays open after a day click, as AppKit's does (R5).
              pick(next) {
                if (next !== days) set(next);
              },
              label: undefined,
              style: undefined,
            }),
          ),
        ),
    ),
  );
}
