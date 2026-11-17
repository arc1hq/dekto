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
  /** A new day: `cell` for a day cell (click or key), false for the header. */
  pick: (days: number, cell: boolean) => void;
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

/** Box fill, box border, ink, dim ink, accent and unemphasized selection fill. */
type Palette = readonly [string, string, string, string, string, string];

// The accent is A7's rendered system accent; the box, its border and the ink are
// ComboBox's measured field bezel and text (CB-0); the dim ink is a tertiary grey.
// The grey selection fill is AppKit's unemphasized selected day (CUA-2 N9).
const LIGHT: Palette = [
  "#ffffff",
  "#c6c6c8",
  "#222222",
  "#a6a6a6",
  "#2962d9",
  "#dcdcdc",
];
const DARK: Palette = [
  "#303033",
  "#555558",
  "#e6e6e6",
  "#6e6e6e",
  "#2458ca",
  "#464646",
];

const styles = StyleSheet.create({
  box: {
    width: 138.5,
    height: 148,
    paddingHorizontal: 5.25,
    borderWidth: 1,
    borderRadius: 6,
  },
  row: { flexDirection: "row", alignItems: "center", height: 22 },
  title: { flex: 1, fontSize: 13, fontWeight: "semibold" },
  button: { width: 14, textAlign: "center" },
  label: { width: 18, fontSize: 11, textAlign: "center" },
  grid: { height: 108 },
  // A reserved transparent border becomes Button's pale blue focus ring (A7).
  cell: {
    position: "absolute",
    width: 18,
    height: 18,
    borderWidth: 1,
    borderColor: "transparent",
    borderRadius: 4,
    fontSize: 11,
    lineHeight: 16,
    textAlign: "center",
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

function Calendar(spec: CalendarSpec): ReactNode {
  const { days, min, max, disabled, focusable, pick } = spec;
  const locale = useLocale();
  const [box, border, ink, dim, accent, grey] =
    useColorScheme() === "dark" ? DARK : LIGHT;
  const today = useToday();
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
  /** A day JS moves to while native focus stays put: that cell takes the new day. */
  const move = (key: string, next: number, cell: boolean) => {
    next = clamp(next, min, max);
    if (next === days) return;
    const date = daysToISO(next);
    if (key) setPending({ key, date });
    pick(next, cell);
  };
  const { year, month, day: date } = civilFromDays(days);
  const first = daysFromCivil(year, month, 1);
  const start = first - ((weekday(first) - locale.first_weekday + 8) % 7);
  // AppKit shows "Nov 2026"; spoken labels keep the full month name.
  const yearText = digits(locale, year);
  const title = `${locale.months_standalone_abbreviated[month - 1] ?? ""} ${yearText}`;
  const spoken = `${locale.months_standalone[month - 1] ?? ""} ${yearText}`;
  /** A header button: a month back or ahead (the day clamped), or today for 0. */
  const header = (label: string, delta: number, glyph: string) =>
    createElement(
      "Text",
      {
        accessibilityRole: "button",
        accessibilityLabel: label,
        ...(!disabled && {
          onPress() {
            // Months 0 and 13 are December before and January after (date-iso).
            const target = daysFromCivil(year, month + delta, 1);
            move(
              focus.key,
              delta
                ? target -
                    1 +
                    Math.min(
                      date,
                      daysFromCivil(year, month + delta + 1, 1) - target,
                    )
                : readToday(),
              false,
            );
          },
        }),
        style: [styles.button, { color: delta ? ink : dim }],
      },
      glyph,
    );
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
        else pick(day, true);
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
          move(key, day + delta, true);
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
      { style: styles.row },
      createElement(
        "Text",
        {
          accessibilityRole: "header",
          accessibilityLabel: spoken,
          style: [styles.title, { color: ink }],
        },
        title,
      ),
      header("Previous month", -1, "‹"),
      header("Today", 0, "●"),
      header("Next month", 1, "›"),
    ),
    createElement(
      "View",
      {
        accessibilityElementsHidden: true,
        style: [styles.row, { height: 18 }],
      },
      Array.from({ length: 7 }, (_, column) =>
        createElement(
          "Text",
          { key: column, style: [styles.label, { color: dim }] },
          locale.weekdays_standalone_short[
            (locale.first_weekday - 1 + column) % 7
          ],
        ),
      ),
    ),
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
 * posts none. Opening is Return or a press; Escape, blur, a day click and native
 * light dismiss close it. Each close counts a serial that keys the layer, because
 * native never shows a dismissed popover again.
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
              pick(next, cell) {
                if (next !== days) set(next);
                if (cell) setOpen(false);
              },
              label: undefined,
              style: undefined,
            }),
          ),
        ),
    ),
  );
}
