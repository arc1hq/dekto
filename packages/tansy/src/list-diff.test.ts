import { afterEach, expect, test, vi } from "vitest";
import {
  diff,
  type ListSplice,
  type ListWindow,
  mapWindow,
} from "./list-diff.js";
import { MAX_REQUEST_ROWS } from "./protocol.js";

interface Row {
  key: number;
}

const keyOf = (row: Row): string => String(row.key);
const rows = (...keys: number[]): Row[] => keys.map((key) => ({ key }));

// Test arrays are dense; the bounds are established by each loop or generator.
function indexed<T>(items: readonly T[], index: number): T {
  return items[index] as T;
}

/** Exhaustively choose an LIS, breaking ties by smallest tails from right to left. */
function bruteKept(previous: readonly Row[], next: readonly Row[]): number[] {
  let start = 0;
  let previousEnd = previous.length;
  let nextEnd = next.length;
  while (
    start < previousEnd &&
    start < nextEnd &&
    previous[start] === next[start]
  )
    start++;
  while (
    previousEnd > start &&
    nextEnd > start &&
    previous[previousEnd - 1] === next[nextEnd - 1]
  ) {
    previousEnd--;
    nextEnd--;
  }
  while (
    start < previousEnd &&
    start < nextEnd &&
    indexed(previous, start).key === indexed(next, start).key
  )
    start++;
  while (
    previousEnd > start &&
    nextEnd > start &&
    indexed(previous, previousEnd - 1).key === indexed(next, nextEnd - 1).key
  ) {
    previousEnd--;
    nextEnd--;
  }
  const candidates = next
    .slice(start, nextEnd)
    .map((row) => previous.findIndex((old) => old.key === row.key))
    .filter((index) => index >= start && index < previousEnd);
  let best: number[] = [];
  for (let mask = 0; mask < 2 ** candidates.length; mask++) {
    const selected = candidates.filter(
      (_, index) => (mask & (1 << index)) !== 0,
    );
    if (
      selected.some(
        (value, index) => index > 0 && value <= indexed(selected, index - 1),
      )
    )
      continue;
    const difference = [...selected]
      .reverse()
      .findIndex((value, index) => value !== best[best.length - 1 - index]);
    if (
      selected.length > best.length ||
      (selected.length === best.length &&
        difference >= 0 &&
        indexed(selected, selected.length - 1 - difference) <
          indexed(best, best.length - 1 - difference))
    )
      best = selected;
  }
  return [
    ...previous.slice(0, start),
    ...best.map((index) => indexed(previous, index)),
    ...previous.slice(previousEnd),
  ].map((row) => row.key);
}

function verify(previous: readonly Row[], next: readonly Row[]): void {
  const splices = diff(previous, next, keyOf);
  expect(splices.length).toBeLessThanOrEqual(256);
  const applied = previous.map((row) => ({ key: row.key, kept: true }));
  let lastEnd = 0;
  for (const splice of splices) {
    expect(
      Number.isInteger(splice.at) &&
        Number.isInteger(splice.remove) &&
        Number.isInteger(splice.insert),
    ).toBe(true);
    expect(splice.at).toBeGreaterThanOrEqual(lastEnd);
    expect(splice.remove).toBeGreaterThanOrEqual(0);
    expect(splice.insert).toBeGreaterThanOrEqual(0);
    expect(splice.remove + splice.insert).toBeGreaterThan(0);
    expect(splice.at + splice.remove).toBeLessThanOrEqual(applied.length);
    applied.splice(
      splice.at,
      splice.remove,
      ...next
        .slice(splice.at, splice.at + splice.insert)
        .map((row) => ({ key: row.key, kept: false })),
    );
    lastEnd = splice.at + splice.insert;
  }
  expect(applied.map((row) => row.key)).toEqual(next.map((row) => row.key));
  expect(applied.filter((row) => row.kept).map((row) => row.key)).toEqual(
    bruteKept(previous, next),
  );
}

function randomSource(seed: number): (limit: number) => number {
  let state = seed;
  return (limit) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state % limit;
  };
}

afterEach(() => vi.unstubAllEnvs());

for (const environment of ["development", "production"]) {
  test(`seeded edit streams match exhaustive LIS and protocol constraints in ${environment}`, () => {
    vi.stubEnv("NODE_ENV", environment);
    const random = randomSource(0xc901);
    for (let stream = 0; stream < 30; stream++) {
      let previous = rows(0, 1, 2, 3, 4);
      let freshKey = 5;
      for (let step = 0; step < 80; step++) {
        const next = [...previous];
        const operation = random(5);
        const position = random(next.length + 1);
        if (operation === 0 && next.length < 10)
          next.splice(position, 0, { key: freshKey++ });
        else if (operation === 1) next.splice(position, 1);
        else if (operation === 2 && next.length > 0) {
          const moved = next.splice(random(next.length), 1);
          next.splice(random(next.length + 1), 0, ...moved);
        } else if (operation === 3 && position < next.length)
          next[position] = { key: freshKey++ };
        else
          for (let index = 0; index < next.length; index++)
            next[index] = { ...indexed(next, index) };
        verify(previous, next);
        previous = next;
      }
    }
  });
}

test("identity prefix and suffix never extract keys, including unchanged and empty arrays", () => {
  const previous = rows(1, 2, 3);
  const key = vi.fn(keyOf);
  expect(diff(previous, [...previous], key)).toEqual([]);
  expect(diff([], [], key)).toEqual([]);
  expect(key).not.toHaveBeenCalled();
  expect(diff(previous, [{ key: 4 }, ...previous], key)).toEqual([
    { at: 0, remove: 0, insert: 1 },
  ]);
  expect(key.mock.calls.every(([row]) => row.key === 4)).toBe(true);
});

test("recreated equal-key objects emit no splice and key extraction receives source indices", () => {
  const previous = Object.freeze(rows(1, 2, 3, 4));
  const next = Object.freeze(rows(1, 2, 3, 4));
  expect(
    diff(previous, next, (row, index) => {
      expect(row.key).toBe(index + 1);
      return keyOf(row);
    }),
  ).toEqual([]);
  expect(diff(previous, rows(1, 4), keyOf)).toEqual([
    { at: 1, remove: 2, insert: 0 },
  ]);
});

test("moves remove and insert while LIS rows retain identity", () => {
  expect(diff(rows(1, 2, 3, 4), rows(2, 3, 1, 4), keyOf)).toEqual([
    { at: 0, remove: 1, insert: 0 },
    { at: 2, remove: 0, insert: 1 },
  ]);
  verify(rows(0, 1, 2, 3, 4, 5), rows(0, 3, 2, 1, 6, 5));
  verify([], rows(1, 2));
  verify(rows(1, 2), []);
});

test("8192 middle rows still use LIS; 8193 uses a coarse middle preserving edges", () => {
  const edge = rows(-1, -2);
  const previous = [
    indexed(edge, 0),
    ...Array.from({ length: 4096 }, (_, key) => ({ key })),
    indexed(edge, 1),
  ];
  const next = [
    indexed(edge, 0),
    ...rows(4095),
    ...previous.slice(2, -2),
    ...rows(0),
    indexed(edge, 1),
  ];
  expect(diff(previous, next, keyOf)).toHaveLength(2);
  next.splice(2, 0, { key: 5000 });
  expect(diff(previous, next, keyOf)).toEqual([
    { at: 1, remove: 4096, insert: 4097 },
  ]);
});

test("256 hunks stay exact; 257 collapse to one middle hunk", () => {
  const previous = Array.from({ length: 515 }, (_, key) => ({ key }));
  const next = previous.map((row, index) =>
    index % 2 === 1 ? { key: 1000 + index } : row,
  );
  expect(
    diff(previous, next.slice(0, 513).concat(previous.slice(513)), keyOf),
  ).toHaveLength(256);
  expect(diff(previous, next, keyOf)).toEqual([
    { at: 1, remove: 513, insert: 513 },
  ]);
});

test("development rejects duplicates on either middle, including equal-key extensions and coarse middles", () => {
  vi.stubEnv("NODE_ENV", "development");
  for (const { previous, next } of [
    { previous: rows(1, 1), next: rows(2, 3) },
    { previous: rows(2, 3), next: rows(1, 1) },
    { previous: rows(1, 1), next: rows(1, 1) },
    { previous: [], next: Array.from({ length: 8193 }, () => ({ key: 1 })) },
  ]) {
    expect(() => diff(previous, next, keyOf)).toThrow(
      "List keyExtractor returned duplicate key: 1",
    );
  }
});

test("production omits the development duplicate check", () => {
  vi.stubEnv("NODE_ENV", "production");
  expect(() => diff([], rows(1, 1), keyOf)).not.toThrow();
});

test("100k-row prepend uses a linear number of item reads and constant key extractions", () => {
  const count = 100_000;
  const previous = Array.from({ length: count }, (_, key) => ({ key }));
  let reads = 0;
  const counted = (items: Row[]): Row[] =>
    new Proxy(items, {
      get(target, property, receiver) {
        if (typeof property === "string" && /^\d+$/.test(property)) reads++;
        return Reflect.get(target, property, receiver);
      },
    });
  const key = vi.fn(keyOf);
  expect(
    diff(counted(previous), counted([{ key: -1 }, ...previous]), key),
  ).toEqual([{ at: 0, remove: 0, insert: 1 }]);
  expect(reads).toBeLessThanOrEqual(2 * count + 10);
  expect(key.mock.calls.length).toBeLessThanOrEqual(2);
});

const window: ListWindow = { start: 10, end: 20, focus: 25 };

test.each<{ name: string; splices: ListSplice[]; expected: ListWindow }>([
  {
    name: "prepend",
    splices: [{ at: 0, remove: 0, insert: 3 }],
    expected: { start: 13, end: 23, focus: 28 },
  },
  {
    name: "remove above",
    splices: [{ at: 2, remove: 4, insert: 0 }],
    expected: { start: 6, end: 16, focus: 21 },
  },
  {
    name: "remove focus",
    splices: [{ at: 25, remove: 1, insert: 0 }],
    expected: { start: 10, end: 20, focus: null },
  },
  {
    name: "insert inside",
    splices: [{ at: 15, remove: 0, insert: 2 }],
    expected: { start: 10, end: 22, focus: 27 },
  },
  {
    name: "insert at start",
    splices: [{ at: 10, remove: 0, insert: 2 }],
    expected: { start: 12, end: 22, focus: 27 },
  },
  {
    name: "insert at end",
    splices: [{ at: 20, remove: 0, insert: 2 }],
    expected: { start: 10, end: 20, focus: 27 },
  },
  {
    name: "remove across start",
    splices: [{ at: 5, remove: 10, insert: 2 }],
    expected: { start: 7, end: 12, focus: 17 },
  },
  {
    name: "remove across end",
    splices: [{ at: 15, remove: 10, insert: 2 }],
    expected: { start: 10, end: 15, focus: 17 },
  },
  {
    name: "replace whole window",
    splices: [{ at: 0, remove: 30, insert: 5 }],
    expected: { start: 5, end: 5, focus: null },
  },
  {
    name: "multiple final-coordinate edits",
    splices: [
      { at: 0, remove: 0, insert: 3 },
      { at: 15, remove: 2, insert: 0 },
      { at: 26, remove: 1, insert: 1 },
    ],
    expected: { start: 13, end: 21, focus: null },
  },
])("maps $name", ({ splices, expected }) => {
  expect(mapWindow(Object.freeze(window), Object.freeze(splices))).toEqual(
    expected,
  );
});

test("empty windows remain empty, null focus stays null, and no edits copy the window", () => {
  expect(
    mapWindow({ start: 2, end: 2, focus: null }, [
      { at: 2, remove: 0, insert: 3 },
    ]),
  ).toEqual({ start: 5, end: 5, focus: null });
  expect(mapWindow(window, [])).toEqual(window);
  expect(mapWindow(window, [])).not.toBe(window);
  expect(
    mapWindow({ ...window, focus: 15 }, [{ at: 15, remove: 1, insert: 1 }])
      .focus,
  ).toBeNull();
});

test("window mapping follows diff's kept rows and treats a moved focus as removed", () => {
  const splices = diff(rows(1, 2, 3, 4), rows(2, 3, 1, 4), keyOf);
  expect(mapWindow({ start: 0, end: 4, focus: 0 }, splices)).toEqual({
    start: 0,
    end: 4,
    focus: null,
  });
  expect(mapWindow({ start: 1, end: 3, focus: 1 }, splices)).toEqual({
    start: 0,
    end: 2,
    focus: 0,
  });
});

test("an insertion strictly inside a window grows it to the request cap at most", () => {
  expect(
    mapWindow({ start: 100, end: 150, focus: null }, [
      { at: 120, remove: 0, insert: 100_000 },
    ]),
  ).toEqual({ start: 100, end: 100 + MAX_REQUEST_ROWS, focus: null });
  // The focus keeps following its row; past the trimmed end it is a separate pin.
  expect(
    mapWindow({ start: 100, end: 150, focus: 140 }, [
      { at: 120, remove: 0, insert: 100_000 },
    ]),
  ).toEqual({ start: 100, end: 100 + MAX_REQUEST_ROWS, focus: 100_140 });
});

test("growth up to the request cap maps exactly as without a bound", () => {
  const small = { start: 10, end: 20, focus: null };
  const fits = MAX_REQUEST_ROWS - 10;
  expect(mapWindow(small, [{ at: 15, remove: 0, insert: fits }])).toEqual({
    start: 10,
    end: 20 + fits,
    focus: null,
  });
  expect(mapWindow(small, [{ at: 15, remove: 0, insert: fits + 1 }])).toEqual({
    start: 10,
    end: 10 + MAX_REQUEST_ROWS,
    focus: null,
  });
});

test("a window already longer than the request cap keeps its own length as the bound", () => {
  const long = { start: 0, end: 2 * MAX_REQUEST_ROWS, focus: null };
  expect(mapWindow(long, [{ at: 5, remove: 0, insert: 50_000 }])).toEqual(long);
  // Shrinking still maps exactly; the bound never lengthens a window.
  expect(mapWindow(long, [{ at: 5, remove: 100, insert: 0 }])).toEqual({
    start: 0,
    end: 2 * MAX_REQUEST_ROWS - 100,
    focus: null,
  });
});

test("a coarse 10 to 1M replacement sharing one key maps to a bounded window", () => {
  const before = Array.from({ length: 10 }, (_, index) => `k${index}`);
  const after = Array.from({ length: 1_000_000 }, (_, index) =>
    index === 0 ? "k0" : `n${index}`,
  );
  const splices = diff(before, after, (key) => key);
  expect(splices).toEqual([{ at: 1, remove: 9, insert: 999_999 }]);
  expect(mapWindow({ start: 0, end: 10, focus: null }, splices)).toEqual({
    start: 0,
    end: MAX_REQUEST_ROWS,
    focus: null,
  });
});
