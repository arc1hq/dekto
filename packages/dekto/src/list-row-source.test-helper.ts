import type { RowReader, RowSource } from "./list-diff.js";

/** Test-only prefix index: retains section counts, never flattened row descriptors. */
export function sectionRowSource<T>(
  sections: readonly (readonly T[])[],
  keyOf: (item: T, index: number) => string,
) {
  const starts = [0];
  let count = 0;
  for (const section of sections) {
    count += section.length;
    starts.push(count);
  }
  const counters = { randomReads: 0, searches: 0, streamedReads: 0 };
  // Prefix positions and row positions below are established by source bounds.
  const startAt = (section: number): number => starts[section] as number;
  const sectionAt = (section: number): readonly T[] =>
    sections[section] as readonly T[];
  const read = (section: number, index: number): T =>
    sectionAt(section)[index - startAt(section)] as T;
  const locate = (index: number): number => {
    counters.searches++;
    let lower = 0;
    let upper = sections.length;
    while (lower < upper) {
      const middle = Math.floor((lower + upper) / 2);
      if (startAt(middle + 1) <= index) lower = middle + 1;
      else upper = middle;
    }
    return lower;
  };
  const itemAt = (index: number): T => {
    counters.randomReads++;
    return read(locate(index), index);
  };
  const source: RowSource<T> = {
    snapshot: sections,
    count,
    itemAt,
    keyAt: (index) => keyOf(itemAt(index), index),
    identityAt: itemAt,
    cursor(start): RowReader {
      let section: number | undefined;
      const streamedItem = (index: number): T => {
        if (section === undefined) section = locate(start);
        while (startAt(section + 1) <= index) section++;
        while (startAt(section) > index) section--;
        counters.streamedReads++;
        return read(section, index);
      };
      return {
        keyAt: (index) => keyOf(streamedItem(index), index),
        identityAt: streamedItem,
      };
    },
  };
  return { source, counters };
}
