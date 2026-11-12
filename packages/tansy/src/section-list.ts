import {
  type ComponentType,
  createElement,
  Fragment,
  type ReactNode,
  useMemo,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import { IndexedList, type ListProps, type ListSizing } from "./list.js";
import type { RowReader, RowSource } from "./list-diff.js";
import type { ListRowMetadata } from "./protocol.js";

/** An immutable keyed section; item keys need only be unique within this section. */
export interface Section<T> {
  readonly key: string;
  readonly data: readonly T[];
  readonly renderItem?: (info: SectionItemInfo<T>) => ReactNode;
  readonly keyExtractor?: (item: T, index: number) => string;
  readonly ItemSeparatorComponent?: ComponentType<ItemSeparatorProps<T>>;
}

/** Item callbacks use the item's index within its section. */
export interface SectionItemInfo<T> {
  item: T;
  index: number;
  section: Section<T>;
}

/** Separators between items receive their two neighbours and owning section. */
export interface ItemSeparatorProps<T> {
  leadingItem: T;
  trailingItem: T;
  section: Section<T>;
}

/** Each section has leading and trailing decorations, including the outer edges. */
export interface SectionSeparatorProps<T> {
  section: Section<T>;
  edge: "leading" | "trailing";
  leadingSection: Section<T> | undefined;
  trailingSection: Section<T> | undefined;
}

/**
 * Sectioned list with native scrolling. Fixed itemExtent applies to every logical
 * row, including decorations; prefer estimatedItemExtent for mixed row heights.
 */
export type SectionListProps<T> = Omit<
  ListProps<T>,
  | "data"
  | "renderItem"
  | "getItemAccessibility"
  | "stickyHeaderIndices"
  | "itemExtent"
  | "estimatedItemExtent"
> &
  ListSizing & {
    sections: readonly Section<T>[];
    renderItem: (info: SectionItemInfo<T>) => ReactNode;
    renderSectionHeader?: (info: { section: Section<T> }) => ReactNode;
    renderSectionFooter?: (info: { section: Section<T> }) => ReactNode;
    ItemSeparatorComponent?: ComponentType<ItemSeparatorProps<T>>;
    SectionSeparatorComponent?: ComponentType<SectionSeparatorProps<T>>;
    /** Defaults to true. Headers remain boundaries when this is false. */
    stickySectionHeadersEnabled?: boolean;
    getItemAccessibility?: (info: SectionItemInfo<T>) => AccessibilityProps;
  };

type RowKind = "leading" | "header" | "item" | "footer" | "trailing";
interface SectionEntry<T> {
  section: Section<T>;
  start: number;
  end: number;
  itemsStart: number;
  scope: string;
  header: boolean;
  footer: boolean;
}
interface SectionRow<T> {
  entry: SectionEntry<T>;
  kind: RowKind;
  index: number;
}

function rowKind<T>(entry: SectionEntry<T>, position: number): RowKind {
  const local = position - entry.itemsStart;
  if (local < 0)
    return entry.header && position === entry.itemsStart - 1
      ? "header"
      : "leading";
  if (local < entry.section.data.length) return "item";
  return entry.footer && local === entry.section.data.length
    ? "footer"
    : "trailing";
}

// Length prefixes make arbitrary user keys (including delimiters) unambiguous.
function part(key: string): string {
  return `${key.length}:${key}`;
}

/** Private O(sections) index; no item data or descriptors are flattened. */
export function sectionIndex<T>(
  sections: readonly Section<T>[],
  header: boolean,
  footer: boolean,
  separator: boolean,
) {
  const entries: SectionEntry<T>[] = [];
  const metadata: ListRowMetadata[] = [];
  const keys =
    process.env.NODE_ENV !== "production" ? new Set<string>() : undefined;
  let count = 0;
  for (const section of sections) {
    if (keys?.has(section.key))
      throw new Error(
        `SectionList received duplicate section key: ${section.key}`,
      );
    keys?.add(section.key);
    const start = count;
    const decoration = () =>
      metadata.push({ index: count++, kind: "decoration" });
    if (separator) decoration();
    if (header) metadata.push({ index: count++, kind: "header" });
    const itemsStart = count;
    count += section.data.length;
    if (footer) decoration();
    if (separator) decoration();
    entries.push({
      section,
      start,
      end: count,
      itemsStart,
      header,
      footer,
      scope: part(section.key),
    });
  }
  // Binary search skips zero-row sections, including adjacent empty sections.
  const locate = (index: number): number => {
    let lower = 0;
    let upper = entries.length;
    while (lower < upper) {
      const middle = Math.floor((lower + upper) / 2);
      if ((entries[middle] as SectionEntry<T>).end <= index) lower = middle + 1;
      else upper = middle;
    }
    return lower;
  };
  const row = (entryIndex: number, index: number): SectionRow<T> => {
    // Source callers establish bounds; zero-row entries are skipped by locate/cursors.
    const entry = entries[entryIndex] as SectionEntry<T>;
    return {
      entry,
      kind: rowKind(entry, index),
      index: index - entry.itemsStart,
    };
  };
  return { count, metadata, locate, row, entries };
}

/** Private adapter with independent forward/reverse streaming readers. */
export function sectionSource<T>(
  index: ReturnType<typeof sectionIndex<T>>,
  keyExtractor: (item: T, index: number) => string,
): RowSource<SectionRow<T>> {
  const reader = (
    entryAt: (position: number) => SectionEntry<T>,
  ): RowReader => {
    return {
      keyAt: (position) => {
        const entry = entryAt(position);
        const kind = rowKind(entry, position);
        return (
          entry.scope +
          part(kind) +
          part(
            kind === "item"
              ? (entry.section.keyExtractor ?? keyExtractor)(
                  entry.section.data[position - entry.itemsStart] as T,
                  position - entry.itemsStart,
                )
              : "",
          )
        );
      },
      identityAt: (position) => {
        const entry = entryAt(position);
        return rowKind(entry, position) === "item"
          ? entry.section.data[position - entry.itemsStart]
          : entry.section;
      },
      identityScopeAt: (position) => {
        const entry = entryAt(position);
        return entry.scope + rowKind(entry, position);
      },
    };
  };
  const entryAt = (position: number) =>
    index.entries[index.locate(position)] as SectionEntry<T>;
  return {
    count: index.count,
    snapshot: {},
    itemAt: (position) => index.row(index.locate(position), position),
    ...reader(entryAt),
    cursor(start) {
      let entryIndex: number | undefined;
      return reader((position) => {
        entryIndex ??= index.locate(start);
        while ((index.entries[entryIndex] as SectionEntry<T>).end <= position)
          entryIndex++;
        while (
          (index.entries[entryIndex] as SectionEntry<T>).start > position ||
          (index.entries[entryIndex] as SectionEntry<T>).end <= position
        )
          entryIndex--;
        return index.entries[entryIndex] as SectionEntry<T>;
      });
    },
  };
}

/** Declares immutable sections, sparse metadata and a bounded optional reservoir. */
export function SectionList<T>(props: SectionListProps<T>): ReactNode {
  const hasHeader = props.renderSectionHeader !== undefined;
  const hasFooter = props.renderSectionFooter !== undefined;
  const hasSeparator = props.SectionSeparatorComponent !== undefined;
  const index = useMemo(
    () => sectionIndex(props.sections, hasHeader, hasFooter, hasSeparator),
    [props.sections, hasHeader, hasFooter, hasSeparator],
  );
  const source = useMemo(
    () => sectionSource(index, props.keyExtractor),
    [index, props.keyExtractor],
  );
  const sticky = props.stickySectionHeadersEnabled !== false;
  const rowMetadata = useMemo(
    () =>
      index.metadata.map((entry) =>
        entry.kind === "header" && sticky
          ? { ...entry, sticky: true as const }
          : entry,
      ),
    [index, sticky],
  );
  return createElement(IndexedList<SectionRow<T>>, {
    ...props,
    source,
    rowMetadata,
    getItemAccessibility: (row) =>
      row.kind === "header"
        ? { accessibilityRole: "header" }
        : row.kind === "item"
          ? (props.getItemAccessibility?.(itemInfo(row)) ?? {})
          : {},
    renderItem: ({ item: row }) => {
      const section = row.entry.section;
      if (row.kind === "header")
        return props.renderSectionHeader?.({ section });
      if (row.kind === "footer")
        return props.renderSectionFooter?.({ section });
      if (row.kind === "item") {
        const Separator =
          section.ItemSeparatorComponent ?? props.ItemSeparatorComponent;
        return createElement(
          Fragment,
          null,
          (section.renderItem ?? props.renderItem)(itemInfo(row)),
          Separator && row.index + 1 < section.data.length
            ? createElement(Separator, {
                key: "separator",
                section,
                leadingItem: section.data[row.index] as T,
                trailingItem: section.data[row.index + 1] as T,
              })
            : null,
        );
      }
      const Separator = props.SectionSeparatorComponent;
      const sectionPosition = index.locate(row.entry.start);
      return Separator
        ? createElement(Separator, {
            section,
            edge: row.kind,
            leadingSection:
              row.kind === "leading"
                ? props.sections[sectionPosition - 1]
                : section,
            trailingSection:
              row.kind === "trailing"
                ? props.sections[sectionPosition + 1]
                : section,
          })
        : null;
    },
  });
}

function itemInfo<T>(row: SectionRow<T>): SectionItemInfo<T> {
  return {
    item: row.entry.section.data[row.index] as T,
    index: row.index,
    section: row.entry.section,
  };
}
