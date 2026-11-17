import { createElement, type ReactNode, useReducer, useState } from "react";
import type { AccessibilityProps } from "./accessibility.js";
import {
  dateToISO,
  daysToISO,
  FIRST_DAY,
  isoToDays,
  LAST_DAY,
} from "./date-iso.js";
import type { FocusProps } from "./focus-props.js";
import type { StyleInput, TextStyle } from "./style.js";

/** Options of the native date field. */
interface DatePickerOptions extends FocusProps<TextStyle>, AccessibilityProps {
  /** Called with each native change as `"YYYY-MM-DD"`; never for the app's own value. */
  onChange?: (value: string) => void;
  /** Earliest selectable date, `"YYYY-MM-DD"`; default 0001-01-01. */
  minimumDate?: string;
  /** Latest selectable date, `"YYYY-MM-DD"`; default 9999-12-31, at least minimumDate. */
  maximumDate?: string;
  /**
   * `"stepper"` (the default) draws the field with arrows, as AppKit's
   * textFieldAndStepper; `"field"` draws the field alone. Fixed at mount.
   */
  display?: "stepper" | "field";
  /** Only `"date"`: a calendar day with no time. */
  mode?: "date";
  /** Refuses native input and focus, and declares the disabled state. */
  disabled?: boolean;
  /** With no width or height the native field keeps its own size. */
  style?: StyleInput<TextStyle>;
  hoverStyle?: StyleInput<TextStyle>;
  pressedStyle?: StyleInput<TextStyle>;
  hidden?: boolean;
}

/**
 * Dates are ISO `"YYYY-MM-DD"` strings for years 0001..9999. Whether `value` is
 * present is fixed at mount; remount with a new key to change it. A controlled
 * picker reconciles native edits to `value`; accept one by updating it in onChange.
 */
export type DatePickerProps = DatePickerOptions &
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

/** A fresh object ensures ignored native changes still cause a React commit. */
const renew = (_: object) => ({});

/**
 * A native date field: segment editing, typing, arrows and their keys keep working
 * while JS is busy. Gregorian only; set accessibilityLabel to name it.
 */
export function DatePicker(props: DatePickerProps): ReactNode {
  const [, reconcileInput] = useReducer(renew, {});
  const {
    value,
    defaultValue,
    onChange,
    minimumDate,
    maximumDate,
    display = "stepper",
    mode = "date",
    disabled = false,
    ...common
  } = props;
  // An uncontrolled picker without defaultValue opens on the local day it mounts.
  const [mounted] = useState(() => ({
    display,
    today: dateToISO(new Date()),
  }));
  const min =
    minimumDate === undefined
      ? FIRST_DAY
      : isoToDays(minimumDate, "DatePicker");
  const max =
    maximumDate === undefined ? LAST_DAY : isoToDays(maximumDate, "DatePicker");
  if (defaultValue !== undefined) isoToDays(defaultValue, "DatePicker");
  const days = isoToDays(
    value === undefined ? (defaultValue ?? mounted.today) : value,
    "DatePicker",
  );
  if (
    min > max ||
    mode !== "date" ||
    (display !== "stepper" && display !== "field") ||
    display !== mounted.display ||
    typeof disabled !== "boolean"
  )
    throw new TypeError(
      'DatePicker needs minimumDate <= maximumDate, mode "date", boolean disabled and a fixed display "stepper" or "field"',
    );
  return createElement("Stepper", {
    ...common,
    reconcileInput,
    focusable: !disabled && (props.focusable ?? true),
    ...(onChange && {
      onValueChange: (next: number) => onChange(daysToISO(next)),
    }),
    stepper: {
      date: { arrows: display === "stepper" },
      min,
      max,
      // Always one of the two: an absent value would start native at 1970-01-01.
      ...(value === undefined ? { default_value: days } : { value: days }),
      disabled,
      value_change: Boolean(onChange),
    },
  });
}
