import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import {
  civilFromDays,
  dateToISO,
  daysFromCivil,
  daysToISO,
  FIRST_DAY,
  isoToDate,
  isoToDays,
  LAST_DAY,
} from "./date-iso.js";

interface Conversion {
  epoch: number;
  year: number;
  month: number;
  day: number;
}

/** The shared v46 fixture; Rust runs all of it, this file the day arithmetic. */
const fixture: {
  conversion: Conversion[];
  arithmetic: { value: number; result: number; min: number; max: number }[];
  typing: { value: number; result: number; min: number; max: number }[];
} = JSON.parse(
  readFileSync(
    new URL("../../../fixtures/protocol/stepper-date.json", import.meta.url),
    "utf8",
  ),
);

const iso = ({ year, month, day }: Omit<Conversion, "epoch">) =>
  `${String(year).padStart(4, "0")}-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`;

test("the shared fixture's civil conversions hold both ways and through ISO", () => {
  expect(fixture.conversion.length).toBeGreaterThan(0);
  for (const { epoch, ...civil } of fixture.conversion) {
    expect(civilFromDays(epoch)).toEqual(civil);
    expect(daysFromCivil(civil.year, civil.month, civil.day)).toBe(epoch);
    expect(daysToISO(epoch)).toBe(iso(civil));
    expect(isoToDays(iso(civil), "Test")).toBe(epoch);
  }
  // The fixture's ends are the field's range.
  expect(fixture.conversion.map(({ epoch }) => epoch)).toEqual(
    expect.arrayContaining([FIRST_DAY, LAST_DAY]),
  );
});

test("every epoch day in the fixture's stepping and typing cases round-trips", () => {
  const cases = [...fixture.arithmetic, ...fixture.typing];
  expect(fixture.arithmetic.length).toBeGreaterThan(0);
  expect(fixture.typing.length).toBeGreaterThan(0);
  for (const { value, result, min, max } of cases)
    for (const days of [value, result, min, max]) {
      expect(days).toBeGreaterThanOrEqual(FIRST_DAY);
      expect(days).toBeLessThanOrEqual(LAST_DAY);
      expect(isoToDays(daysToISO(days), "Test")).toBe(days);
    }
});

test("conversion matches a naive day counter over the whole range", () => {
  // One step per day from 0001-01-01: each date follows the previous one.
  let expected = { year: 1, month: 1, day: 1 };
  const leap = (year: number) =>
    year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
  const lengths = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
  for (let days = FIRST_DAY; days <= LAST_DAY; days++) {
    const civil = civilFromDays(days);
    if (
      civil.year !== expected.year ||
      civil.month !== expected.month ||
      civil.day !== expected.day ||
      daysFromCivil(civil.year, civil.month, civil.day) !== days
    )
      expect({ days, civil }).toEqual({ days, civil: expected });
    const length =
      expected.month === 2 && leap(expected.year)
        ? 29
        : (lengths[expected.month - 1] ?? 0);
    expected =
      expected.day < length
        ? { ...expected, day: expected.day + 1 }
        : expected.month < 12
          ? { year: expected.year, month: expected.month + 1, day: 1 }
          : { year: expected.year + 1, month: 1, day: 1 };
  }
  expect(expected).toEqual({ year: 10000, month: 1, day: 1 });
});

test("strict ISO parsing accepts real dates in 0001..9999 and nothing else", () => {
  for (const [text, days] of [
    ["0001-01-01", FIRST_DAY],
    ["9999-12-31", LAST_DAY],
    ["1970-01-01", 0],
    ["2000-02-29", 11016],
    ["2024-02-29", daysFromCivil(2024, 2, 29)],
    ["0004-02-29", daysFromCivil(4, 2, 29)],
    ["0099-12-31", daysFromCivil(99, 12, 31)],
  ] as const)
    expect(isoToDays(text, "Test")).toBe(days);
  for (const rejected of [
    "0000-01-01",
    "0000-12-31",
    "10000-01-01",
    "-0001-01-01",
    "+2026-01-01",
    "2026-02-29",
    "2100-02-29",
    "1900-02-29",
    "2026-04-31",
    "2026-13-01",
    "2026-00-10",
    "2026-01-00",
    "2026-01-32",
    "9999-12-32",
    "2026-1-01",
    "2026-01-1",
    "26-01-01",
    "2026/01/01",
    "2026-01-01T00:00",
    " 2026-01-01",
    "2026-01-01\n",
    "２０２６-01-01",
    "",
    "2026-01-01Z",
  ])
    expect(() => isoToDays(rejected, "Test"), rejected).toThrow(
      new TypeError("Test dates must be real YYYY-MM-DD days in 0001..9999"),
    );
  for (const rejected of [
    20261117,
    null,
    undefined,
    new Date(),
    { toString: () => "2026-01-01" },
    ["2026-01-01"],
  ])
    expect(() => isoToDays(rejected, "Test")).toThrow(TypeError);
});

/** Runs `body` with the process (and so every realm's) local zone set to `zone`. */
function inZone(zone: string, body: () => void) {
  const previous = process.env.TZ;
  process.env.TZ = zone;
  try {
    body();
  } finally {
    if (previous === undefined) delete process.env.TZ;
    else process.env.TZ = previous;
  }
}

test("dateToISO and isoToDate round-trip at the ends and for literal years below 100", () => {
  for (const text of [
    "0001-01-01",
    "0099-01-01",
    "0099-12-31",
    "0100-03-01",
    "1969-12-31",
    "2026-11-17",
    "9999-12-31",
  ]) {
    const date = isoToDate(text);
    expect([date.getHours(), date.getMinutes(), date.getSeconds()]).toEqual([
      0, 0, 0,
    ]);
    expect(dateToISO(date)).toBe(text);
  }
  expect(isoToDate("0099-06-15").getFullYear()).toBe(99);
  const early = new Date(2000, 5, 15);
  early.setFullYear(99);
  expect(dateToISO(early)).toBe("0099-06-15");
  // Local getters: 23:30 local is still that day wherever the zone is.
  expect(dateToISO(new Date(2026, 10, 17, 23, 30))).toBe("2026-11-17");
  expect(() => isoToDate("2026-02-30")).toThrow(
    new TypeError("isoToDate dates must be real YYYY-MM-DD days in 0001..9999"),
  );
  for (const date of [
    new Date(Number.NaN),
    new Date(-62135596800000 - 86400000 * 2),
    new Date(253402300800000 + 86400000 * 2),
  ])
    expect(() => dateToISO(date)).toThrow(
      new TypeError(
        "dateToISO dates must be real YYYY-MM-DD days in 0001..9999",
      ),
    );
});

test("DST transition days are local calendar days, including a skipped midnight", () => {
  inZone("America/Los_Angeles", () => {
    // The zone really changed: the offset differs across each transition.
    expect(new Date(2026, 2, 7).getTimezoneOffset()).toBe(480);
    expect(new Date(2026, 2, 9).getTimezoneOffset()).toBe(420);
    const hour = 3_600_000;
    for (const [day, next, length] of [
      ["2026-03-08", "2026-03-09", 23 * hour],
      ["2026-11-01", "2026-11-02", 25 * hour],
    ] as const) {
      const start = isoToDate(day);
      expect(start.getHours()).toBe(0);
      expect(dateToISO(start)).toBe(day);
      expect(isoToDate(next).getTime() - start.getTime()).toBe(length);
      // The last instant of the day is still that day.
      expect(dateToISO(new Date(isoToDate(next).getTime() - 1))).toBe(day);
      // A UTC parse would land on the previous local day here.
      expect(dateToISO(new Date(day))).not.toBe(day);
    }
  });
  inZone("America/Sao_Paulo", () => {
    // 2018-11-04 00:00 did not exist there: clocks went from 23:59:59 to 01:00.
    expect(new Date(2018, 10, 3).getTimezoneOffset()).toBe(180);
    expect(new Date(2018, 10, 5).getTimezoneOffset()).toBe(120);
    const start = isoToDate("2018-11-04");
    expect([start.getDate(), start.getHours()]).toEqual([4, 1]);
    expect(dateToISO(start)).toBe("2018-11-04");
    expect(dateToISO(new Date(start.getTime() - 1))).toBe("2018-11-03");
  });
});
