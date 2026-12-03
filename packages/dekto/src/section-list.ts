import {
  type ComponentType,
  createElement,
  Fragment,
  type ReactNode,
  type Ref,
  useMemo,
} from "react";
import type { AccessibilityProps } from "./accessibility.js";
import {
  IndexedList,
  type ListProps,
  type ListSizing,
  type ScrollLocation,
  type SectionListHandle,
} from "./list.js";
import type { RowReader, RowSource } from "./list-diff.js";
import type { ListRowMetadata } from "./protocol.js";

/** An immutable keyed section; item keys need only be unique within this section. */
export interface Section<T> {
  readonly key: string;
  readonly data: readonly T[];
  readonly renderItem?: (info: SectionListRenderItemInfo<T>) => ReactNode;
  readonly keyExtractor?: (item: T, index: number) => string;
  readonly ItemSeparatorComponent?: ComponentType<ItemSeparatorProps<T>>;
}

/** Item callbacks use the item's index within its section. */
export interface SectionItemInfo<T> {
  item: T;
  index: number;
  section: Section<T>;
}

/** What `renderItem` receives; `selected` mirrors native, at most one commit late. */
export interface SectionListRenderItemInfo<T> extends SectionItemInfo<T> {
  readonly selected: boolean;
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
  | "onReorder"
  | "getReorderAnnouncement"
  | "ref"
  | "data"
  | "renderItem"
  | "getItemAccessibility"
  | "onRowAction"
  | "stickyHeaderIndices"
  | "itemExtent"
  | "estimatedItemExtent"
> &
  ListSizing & {
    ref?: Ref<SectionListHandle>;
    sections: readonly Section<T>[];
    /**
     * With `selectionMode`, item keys are selection keys and must be unique across
     * all sections, not only within one; header, footer and separator rows are never
     * selected.
     */
    renderItem: (info: SectionListRenderItemInfo<T>) => ReactNode;
    /** As `List.onRowAction`, with the item's section and index in it. */
    onRowAction?: (info: SectionItemInfo<T>) => void;
    renderSectionHeader?: (info: { section: Section<T> }) => ReactNode;
    renderSectionFooter?: (info: { section: Section<T> }) => ReactNode;
    ItemSeparatorComponent?: ComponentType<ItemSeparatorProps<T>>;
    SectionSeparatorComponent?: ComponentType<SectionSeparatorProps<T>>;
    /** Defaults to true. Headers remain boundaries when this is false. */
    stickySectionHeadersEnabled?: boolean;
    getItemAccessibility?: (info: SectionItemInfo<T>) => AccessibilityProps;
  };

type RowKind = "leading" | "header" | "item" | "footer" | "trailing";
interface SectionRow<T> {
  section: Section<T>;
  /** The owning section's position in `sections`. */
  owner: number;
  kind: RowKind;
  index: number;
}

// Length prefixes make arbitrary user keys (including delimiters) unambiguous.
function part(key: string): string {
  return `${key.length}:${key}`;
}

/**
 * Private O(sections) index. It retains one section reference and one number per
 * section, and no per-section object, scope string or metadata: at 10k sections
 * those made up most of the JS heap a SectionList added. No item data or
 * descriptors are flattened.
 */
export interface SectionIndex<T> {
  readonly sections: readonly Section<T>[];
  readonly count: number;
  readonly header: boolean;
  readonly footer: boolean;
  readonly separator: boolean;
  /** First row of the section at `owner`; requires owner < sections.length. */
  start(owner: number): number;
  /** One past the last row of the section at `owner`; same requirement. */
  end(owner: number): number;
  /** The section owning `index`, skipping zero-row sections; requires index < count. */
  locate(index: number): number;
  /** The kind of the row `offset` rows after the first item of `section`. */
  kind(section: Section<T>, offset: number): RowKind;
  /** Requires owner < sections.length and start(owner) <= index < end(owner). */
  row(owner: number, index: number): SectionRow<T>;
}

/** Builds the index in O(sections); throws on duplicate keys in development. */
export function sectionIndex<T>(
  declared: readonly Section<T>[],
  header: boolean,
  footer: boolean,
  separator: boolean,
): SectionIndex<T> {
  // A shallow copy (one reference per section) keeps the previous index, which the
  // next render diffs against, independent of the caller's array. It does not make
  // in-place edits supported: SectionList memoizes on the array reference, so a
  // changed array that keeps its reference is never re-read.
  const sections = declared.slice();
  // ends[owner] is one past the section's last row. Float64 holds every row
  // count exactly; a typed array costs 8 bytes per section instead of an object.
  const ends = new Float64Array(sections.length);
  const keys =
    process.env.NODE_ENV !== "production" ? new Set<string>() : undefined;
  const leading = (separator ? 1 : 0) + (header ? 1 : 0);
  const decorations = leading + (footer ? 1 : 0) + (separator ? 1 : 0);
  let count = 0;
  for (let owner = 0; owner < sections.length; owner++) {
    const section = sections[owner] as Section<T>;
    if (keys?.has(section.key))
      throw new Error(
        `SectionList received duplicate section key: ${section.key}`,
      );
    keys?.add(section.key);
    count += decorations + section.data.length;
    ends[owner] = count;
  }
  // Callers pass owners below sections.length (= ends.length), so the reads exist.
  const end = (owner: number) => ends[owner] as number;
  const start = (owner: number) =>
    owner === 0 ? 0 : (ends[owner - 1] as number);
  const kind = (section: Section<T>, offset: number): RowKind => {
    if (offset < 0) return header && offset === -1 ? "header" : "leading";
    if (offset < section.data.length) return "item";
    return footer && offset === section.data.length ? "footer" : "trailing";
  };
  // Binary search skips zero-row sections, including adjacent empty sections.
  const locate = (index: number): number => {
    let lower = 0;
    let upper = ends.length;
    while (lower < upper) {
      const middle = Math.floor((lower + upper) / 2);
      if (end(middle) <= index) lower = middle + 1;
      else upper = middle;
    }
    return lower;
  };
  return {
    sections,
    count,
    header,
    footer,
    separator,
    start,
    end,
    locate,
    kind,
    row: (owner, index) => {
      const section = sections[owner] as Section<T>;
      const offset = index - start(owner) - leading;
      return { section, owner, kind: kind(section, offset), index: offset };
    },
  };
}

/**
 * The sparse row metadata native receives, built once per index with stickiness
 * already applied, so no second table is mapped from it. One entry per header and
 * decoration, in row order.
 */
export function sectionMetadata<T>(
  index: SectionIndex<T>,
  sticky: boolean,
): ListRowMetadata[] {
  const metadata: ListRowMetadata[] = [];
  const separator = index.separator ? 1 : 0;
  for (let owner = 0; owner < index.sections.length; owner++) {
    const start = index.start(owner);
    const end = index.end(owner);
    if (index.separator) metadata.push({ index: start, kind: "decoration" });
    if (index.header)
      metadata.push(
        sticky
          ? { index: start + separator, kind: "header", sticky: true }
          : { index: start + separator, kind: "header" },
      );
    if (index.footer)
      metadata.push({ index: end - separator - 1, kind: "decoration" });
    if (index.separator) metadata.push({ index: end - 1, kind: "decoration" });
  }
  return metadata;
}

/** The section of a reader's latest read and what reads of its rows share. */
interface Visit<T> {
  owner: number;
  section: Section<T>;
  /** Rows [start, end) belong to this section. */
  start: number;
  end: number;
  /** Row of the section's first item. */
  itemsStart: number;
  scope: string;
}

/** Private adapter with independent forward/reverse streaming readers. */
export function sectionSource<T>(
  index: SectionIndex<T>,
  keyExtractor: (item: T, index: number) => string,
): RowSource<SectionRow<T>> {
  const leading = (index.separator ? 1 : 0) + (index.header ? 1 : 0);
  // Each reader keeps only the section of its latest read, so a walk builds the
  // scope string and offsets once per section it crosses rather than once per row,
  // and nothing is retained per section.
  const reader = (
    sectionOf: (row: number, from: number | undefined) => number,
  ): RowReader => {
    let visit: Visit<T> | undefined;
    const enter = (row: number): Visit<T> => {
      if (visit !== undefined && row >= visit.start && row < visit.end)
        return visit;
      const owner = sectionOf(row, visit?.owner);
      // sectionOf returns an owner whose rows contain `row`, so it is in range.
      const section = index.sections[owner] as Section<T>;
      const start = index.start(owner);
      visit = {
        owner,
        section,
        start,
        end: index.end(owner),
        itemsStart: start + leading,
        scope: part(section.key),
      };
      return visit;
    };
    return {
      keyAt: (row) => {
        const { section, itemsStart, scope } = enter(row);
        const offset = row - itemsStart;
        const kind = index.kind(section, offset);
        return (
          scope +
          part(kind) +
          part(
            kind === "item"
              ? (section.keyExtractor ?? keyExtractor)(
                  section.data[offset] as T,
                  offset,
                )
              : "",
          )
        );
      },
      identityAt: (row) => {
        const { section, itemsStart } = enter(row);
        const offset = row - itemsStart;
        return index.kind(section, offset) === "item"
          ? section.data[offset]
          : section;
      },
      identityScopeAt: (row) => {
        const { section, itemsStart, scope } = enter(row);
        return scope + index.kind(section, row - itemsStart);
      },
    };
  };
  return {
    count: index.count,
    snapshot: {},
    itemAt: (row) => index.row(index.locate(row), row),
    ...reader((row) => index.locate(row)),
    cursor(start) {
      return reader((row, from) => {
        let owner = from ?? index.locate(start);
        while (index.end(owner) <= row) owner++;
        while (index.start(owner) > row || index.end(owner) <= row) owner--;
        return owner;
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
    () => sectionMetadata(index, sticky),
    [index, sticky],
  );
  // Selection keys are item keys; only item rows are ever asked.
  const selectionKeyAt = useMemo(
    () => (rows: RowSource<SectionRow<T>>, row: number) => {
      const { section, index: offset } = rows.itemAt(row);
      return (section.keyExtractor ?? props.keyExtractor)(
        section.data[offset] as T,
        offset,
      );
    },
    [props.keyExtractor],
  );
  const { onRowAction, ...listProps } = props;
  return createElement(IndexedList<SectionRow<T>>, {
    ...listProps,
    source,
    rowMetadata,
    selectionKeyAt,
    ...(onRowAction
      ? {
          onRowAction: ({ item: row }: { item: SectionRow<T> }) =>
            onRowAction(itemInfo(row)),
        }
      : {}),
    locationToIndex: (location) => sectionLocation(index, location),
    getItemAccessibility: (row) =>
      row.kind === "header"
        ? { accessibilityRole: "header" }
        : row.kind === "item"
          ? (props.getItemAccessibility?.(itemInfo(row)) ?? {})
          : {},
    renderItem: (info) => {
      const row = info.item;
      const section = row.section;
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
          (section.renderItem ?? props.renderItem)({
            ...itemInfo(row),
            get selected() {
              return info.selected;
            },
          }),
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
      return Separator
        ? createElement(Separator, {
            section,
            edge: row.kind,
            leadingSection:
              row.kind === "leading" ? index.sections[row.owner - 1] : section,
            trailingSection:
              row.kind === "trailing" ? index.sections[row.owner + 1] : section,
          })
        : null;
    },
  });
}

function itemInfo<T>(row: SectionRow<T>): SectionItemInfo<T> {
  return {
    item: row.section.data[row.index] as T,
    index: row.index,
    section: row.section,
  };
}

/** Resolves a validated section/data coordinate in O(1) after section indexing. */
export function sectionLocation<T>(
  index: SectionIndex<T>,
  { sectionIndex, itemIndex = 0 }: ScrollLocation,
): number {
  if (
    !Number.isSafeInteger(sectionIndex) ||
    sectionIndex < 0 ||
    !Number.isSafeInteger(itemIndex) ||
    itemIndex < 0
  )
    throw new TypeError(
      "sectionIndex and itemIndex must be non-negative safe integers",
    );
  const section = index.sections[sectionIndex];
  if (section === undefined) throw new RangeError("sectionIndex out of range");
  const start = index.start(sectionIndex);
  if (
    section.data.length === 0 &&
    itemIndex === 0 &&
    index.end(sectionIndex) > start
  )
    return start;
  if (itemIndex >= section.data.length)
    throw new RangeError("itemIndex out of range");
  return start + Number(index.separator) + Number(index.header) + itemIndex;
}
