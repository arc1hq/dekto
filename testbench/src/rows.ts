// Cards 13, 23, 34 and 40 share one stable 100,000-number source: each copy cost
// about 2.2 MB of heap, and windowed lists only render the rows native asks for.
export const hundredThousandRows = Array.from(
  { length: 100_000 },
  (_, index) => index,
);

/** The key of a numbered section-list item, shared by cards 17 and 23. */
export function sectionKey(item: number): string {
  return String(item);
}
