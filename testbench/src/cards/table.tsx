import {
  Button as NativeButton,
  type SortDescriptor,
  Table,
  type TableColumn,
  type TableHandle,
  TableText,
  Text,
} from "@dekto/core";
import { type ReactNode, useRef, useState } from "react";
import { accents, Card, useStyles } from "../kit.js";
import { hundredThousandRows } from "../rows.js";

// Only indices are retained for 100k files; display strings exist for mounted cells.
const TABLE_FILES = hundredThousandRows;
const FILE_KINDS = ["Document", "Image", "PDF", "Spreadsheet"] as const;
const FILE_EXTENSIONS = ["txt", "png", "pdf", "csv"] as const;
// The card gives the columns 367 points in a 1,280-point window. Each column starts at
// the width of its longest cell there (or of its sorted title), so nothing is cut short.
const TABLE_WIDTHS = { name: 110, size: 68, kind: 94, date: 95 };

function fileName(index: number): string {
  return `File ${String(index).padStart(5, "0")}.${FILE_EXTENSIONS[index % 4]}`;
}

function fileSize(index: number): number {
  return 1024 + ((index * 7919) % 10_000_000);
}

function fileSizeText(index: number): string {
  const kilobytes = Math.round(fileSize(index) / 1024);
  return kilobytes < 1000
    ? `${kilobytes} KB`
    : `${(kilobytes / 1024).toFixed(1)} MB`;
}

function fileDay(index: number): number {
  return (index * 37) % 3650;
}

function fileSortKey(index: number, column: string): number | string {
  switch (column) {
    // Zero-padded names have the same order as their indices.
    case "name":
      return index;
    case "size":
      return fileSize(index);
    case "kind":
      return FILE_KINDS[index % 4] ?? "";
    case "date":
      return fileDay(index);
    default:
      throw new Error(`Unknown file column: ${column}`);
  }
}

const FILE_COLUMNS: readonly TableColumn<number>[] = [
  {
    key: "name",
    title: "Name",
    width: TABLE_WIDTHS.name,
    minWidth: 60,
    align: "start",
    sortable: true,
    renderCell: ({ item }) => <TableText>{fileName(item)}</TableText>,
  },
  {
    key: "size",
    title: "Size",
    width: TABLE_WIDTHS.size,
    minWidth: 40,
    align: "end",
    sortable: true,
    renderCell: ({ item }) => <TableText>{fileSizeText(item)}</TableText>,
  },
  {
    key: "kind",
    title: "Kind",
    width: TABLE_WIDTHS.kind,
    minWidth: 50,
    sortable: true,
    renderCell: ({ item }) => (
      <TableText>{FILE_KINDS[item % 4] ?? ""}</TableText>
    ),
  },
  {
    key: "date",
    title: "Modified",
    width: TABLE_WIDTHS.date,
    minWidth: 70,
    sortable: { ascending: false },
    renderCell: ({ item }) => (
      <TableText>
        {new Date(Date.UTC(2020, 0, 1 + fileDay(item)))
          .toISOString()
          .slice(0, 10)}
      </TableText>
    ),
  },
];

function widthReadout(widths: Readonly<Record<string, number>>): string {
  return FILE_COLUMNS.map(
    ({ key, title }) => `${title}: ${(widths[key] ?? 0).toFixed(0)}`,
  ).join(" / ");
}

export function TableSection(): ReactNode {
  const styles = useStyles();
  const table = useRef<TableHandle>(null);
  const [sorted, setSorted] = useState<{
    data: readonly number[];
    descriptors: readonly SortDescriptor[];
  }>({ data: TABLE_FILES, descriptors: [{ column: "name", ascending: true }] });
  const [widths, setWidths] =
    useState<Readonly<Record<string, number>>>(TABLE_WIDTHS);
  const [persistedWidths, setPersistedWidths] =
    useState<Readonly<Record<string, number>>>(TABLE_WIDTHS);
  const [selectedCount, setSelectedCount] = useState(0);
  const primary = sorted.descriptors[0];
  const sortTitle =
    primary?.column === "date"
      ? "Date"
      : FILE_COLUMNS.find(({ key }) => key === primary?.column)?.title;
  return (
    <Card number={40} title="Table" accent={accents.list}>
      <Text style={styles.caption}>
        100,000 files · drag column dividers to resize
      </Text>
      <Table
        ref={table}
        data={sorted.data}
        columns={FILE_COLUMNS}
        keyExtractor={String}
        sortDescriptors={sorted.descriptors}
        onSortDescriptorsChange={(descriptors) => {
          const descriptor = descriptors[0];
          if (!descriptor) throw new Error("Missing file sort descriptor");
          const data = TABLE_FILES.slice().sort((left, right) => {
            const leftKey = fileSortKey(left, descriptor.column);
            const rightKey = fileSortKey(right, descriptor.column);
            const comparison =
              leftKey < rightKey ? -1 : leftKey > rightKey ? 1 : 0;
            return comparison * (descriptor.ascending ? 1 : -1) || left - right;
          });
          setSorted({ data, descriptors });
        }}
        defaultColumnWidths={persistedWidths}
        onColumnWidthsChange={(snapshot, { active }) => {
          setWidths(snapshot);
          if (!active) setPersistedWidths(snapshot);
        }}
        selectionMode="multiple"
        onSelectionChange={(selection) => setSelectedCount(selection.size)}
        alternatingRowBackgrounds
        accessibilityLabel="100,000 files"
        style={{ height: 320 }}
      />
      <Text style={styles.caption}>{`${selectedCount} selected`}</Text>
      <Text
        style={styles.caption}
      >{`Sorted by ${sortTitle}, ${primary?.ascending ? "ascending" : "descending"}`}</Text>
      <Text style={styles.caption}>{`Widths · ${widthReadout(widths)}`}</Text>
      <Text
        style={styles.caption}
      >{`Saved · ${widthReadout(persistedWidths)}`}</Text>
      <NativeButton
        title="Reset widths"
        onPress={() => {
          // Not the last column, which takes the width the others leave.
          for (const key of ["name", "size", "kind"] as const)
            table.current?.setColumnWidth(key, TABLE_WIDTHS[key]);
        }}
      />
    </Card>
  );
}
