import {
  type SortDescriptor,
  StyleSheet,
  Table,
  type TableColumn,
  TableText,
} from "@dekto/core";
import { type ReactNode, useState } from "react";
import { Example, Page } from "../kit.js";

const styles = StyleSheet.create({
  table: { height: 178 },
  quiet: { color: "secondaryLabel" },
});

interface Document {
  readonly name: string;
  readonly kind: string;
  readonly bytes: number;
  readonly modified: string;
}

const DOCUMENTS: readonly Document[] = [
  {
    name: "Budget 2026",
    kind: "Spreadsheet",
    bytes: 48_200,
    modified: "2026-06-02",
  },
  {
    name: "Cover letter",
    kind: "Document",
    bytes: 21_900,
    modified: "2026-05-28",
  },
  {
    name: "Garden plan",
    kind: "Drawing",
    bytes: 312_000,
    modified: "2026-06-11",
  },
  { name: "Holiday route", kind: "Map", bytes: 9_400, modified: "2026-04-19" },
  { name: "Recipes", kind: "Document", bytes: 76_800, modified: "2026-06-09" },
  { name: "Tax return", kind: "PDF", bytes: 1_204_000, modified: "2026-03-30" },
];

const size = (bytes: number) =>
  bytes < 1_000_000
    ? `${Math.round(bytes / 1000)} KB`
    : `${(bytes / 1_000_000).toFixed(1)} MB`;

const COLUMNS: readonly TableColumn<Document>[] = [
  {
    key: "name",
    title: "Name",
    width: 180,
    sortable: true,
    renderCell: ({ item }) => <TableText>{item.name}</TableText>,
  },
  {
    key: "kind",
    title: "Kind",
    width: 110,
    sortable: true,
    renderCell: ({ item }) => (
      <TableText style={styles.quiet}>{item.kind}</TableText>
    ),
  },
  {
    key: "bytes",
    title: "Size",
    width: 80,
    align: "end",
    sortable: true,
    renderCell: ({ item }) => <TableText>{size(item.bytes)}</TableText>,
  },
  {
    key: "modified",
    title: "Date Modified",
    sortable: { ascending: false },
    renderCell: ({ item }) => <TableText>{item.modified}</TableText>,
  },
];

/** What a column sorts by. */
function sortKey(document: Document, column: string): string | number {
  if (column === "kind") return document.kind;
  if (column === "bytes") return document.bytes;
  if (column === "modified") return document.modified;
  return document.name;
}

function sorted(order: SortDescriptor | undefined): readonly Document[] {
  if (order === undefined) return DOCUMENTS;
  return [...DOCUMENTS].sort((a, b) => {
    const [left, right] = [sortKey(a, order.column), sortKey(b, order.column)];
    const compared = left < right ? -1 : left > right ? 1 : 0;
    return order.ascending ? compared : -compared;
  });
}

function Documents(): ReactNode {
  const [order, setOrder] = useState<readonly SortDescriptor[]>([
    { column: "modified", ascending: false },
  ]);
  return (
    <Table
      style={styles.table}
      accessibilityLabel="Documents"
      data={sorted(order[0])}
      keyExtractor={(document) => document.name}
      columns={COLUMNS}
      selectionMode="multiple"
      alternatingRowBackgrounds
      sortDescriptors={order}
      onSortDescriptorsChange={setOrder}
    />
  );
}

export function Tables(): ReactNode {
  return (
    <Page
      title="Tables"
      summary="A table lines its rows up in columns. People sort it by a column’s header and widen a column by dragging its edge."
    >
      <Example title="Documents, newest first">
        <Documents />
      </Example>
    </Page>
  );
}
