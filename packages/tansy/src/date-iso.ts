/**
 * Civil dates in the proleptic Gregorian calendar, as the Stepper date mode stores
 * them: an epoch day counts days since 1970-01-01 and spans 0001-01-01..9999-12-31.
 * The day and civil conversion is integer arithmetic only (no `Date`), so it agrees
 * with native in every time zone.
 */

/** Epoch day of 0001-01-01, the first date the field accepts. */
export const FIRST_DAY = -719162;

/** Epoch day of 9999-12-31, the last date the field accepts. */
export const LAST_DAY = 2932896;

/** A Gregorian calendar date; month and day count from 1. */
export interface CivilDate {
  year: number;
  month: number;
  day: number;
}

// Both conversions shift the year to start on March 1, so the leap day ends it, and
// count in 400-year eras of 146,097 days. Day 0 of era 0 is 0000-03-01, 719,468
// days before 1970-01-01. Every input is at least year 1, so nothing is negative.

/** The epoch day of a civil date; the date must be real (see `isoToDays`). */
export function daysFromCivil(
  year: number,
  month: number,
  day: number,
): number {
  const shifted = month > 2 ? year : year - 1;
  const era = Math.floor(shifted / 400);
  const yearOfEra = shifted - era * 400;
  const dayOfYear =
    Math.floor((153 * (month > 2 ? month - 3 : month + 9) + 2) / 5) + day - 1;
  const dayOfEra =
    yearOfEra * 365 +
    Math.floor(yearOfEra / 4) -
    Math.floor(yearOfEra / 100) +
    dayOfYear;
  return era * 146097 + dayOfEra - 719468;
}

/** The civil date of an epoch day in [FIRST_DAY, LAST_DAY]. */
export function civilFromDays(days: number): CivilDate {
  const shifted = days + 719468;
  const era = Math.floor(shifted / 146097);
  const dayOfEra = shifted - era * 146097;
  const yearOfEra = Math.floor(
    (dayOfEra -
      Math.floor(dayOfEra / 1460) +
      Math.floor(dayOfEra / 36524) -
      Math.floor(dayOfEra / 146096)) /
      365,
  );
  const dayOfYear =
    dayOfEra -
    (yearOfEra * 365 + Math.floor(yearOfEra / 4) - Math.floor(yearOfEra / 100));
  const shiftedMonth = Math.floor((5 * dayOfYear + 2) / 153);
  const month = shiftedMonth < 10 ? shiftedMonth + 3 : shiftedMonth - 9;
  return {
    year: yearOfEra + era * 400 + (month > 2 ? 0 : 1),
    month,
    day: dayOfYear - Math.floor((153 * shiftedMonth + 2) / 5) + 1,
  };
}

const pad = (value: number, width: number) =>
  String(value).padStart(width, "0");

const MESSAGE = "dates must be real YYYY-MM-DD days in 0001..9999";

/**
 * The epoch day of a strict ISO `"YYYY-MM-DD"` string: four year digits from 0001,
 * two month and day digits, and a day that exists in that month. Throws TypeError
 * for anything else, naming `component`.
 */
export function isoToDays(iso: unknown, component: string): number {
  const match = typeof iso === "string" && /^(\d{4})-(\d\d)-(\d\d)$/.exec(iso);
  const days = match
    ? daysFromCivil(Number(match[1]), Number(match[2]), Number(match[3]))
    : NaN;
  // Out-of-range months and days convert to a neighbouring real date, and year 0000
  // falls before FIRST_DAY, so only a real date in range formats back to `iso`.
  if (!(days >= FIRST_DAY) || daysToISO(days) !== iso)
    throw new TypeError(`${component} ${MESSAGE}`);
  return days;
}

/** The ISO `"YYYY-MM-DD"` string of an epoch day in [FIRST_DAY, LAST_DAY]. */
export function daysToISO(days: number): string {
  const { year, month, day } = civilFromDays(days);
  return `${pad(year, 4)}-${pad(month, 2)}-${pad(day, 2)}`;
}

/**
 * The ISO date of `date`'s local calendar day, read with the local getters, so the
 * result is the day the user sees in their time zone. Throws TypeError for an
 * invalid Date or one outside years 0001..9999.
 */
export function dateToISO(date: Date): string {
  const year = date.getFullYear();
  if (!(year >= 1 && year <= 9999)) throw new TypeError(`dateToISO ${MESSAGE}`);
  return `${pad(year, 4)}-${pad(date.getMonth() + 1, 2)}-${pad(date.getDate(), 2)}`;
}

/**
 * The first local instant of an ISO date: local midnight, or the first instant
 * after it when a clock change skips midnight. Years below 100 are literal (0099
 * is year 99, not 1999). Throws TypeError for an invalid ISO date.
 */
export function isoToDate(iso: string): Date {
  const { year, month, day } = civilFromDays(isoToDays(iso, "isoToDate"));
  const date = new Date(2000, 0, 1);
  date.setFullYear(year, month - 1, day);
  return date;
}
