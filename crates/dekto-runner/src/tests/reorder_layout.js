// Lists beside other boxes, in containers a child too many would show in.
// `globalThis.reorders` says whether the lists take `onReorder`.
import { createElement as h } from "react";
import { List, render, Table, View } from "./src/index.ts";

const box = { width: 20, height: 20, flexShrink: 0 };

function Rows({ style }) {
  return h(List, {
    data: ["a", "b", "c"],
    keyExtractor: (item) => item,
    itemExtent: 20,
    renderItem: () => h(View, { style: box }),
    ...(globalThis.reorders ? { onReorder: () => {} } : {}),
    style,
  });
}

const rows = h(Rows, { style: { width: 60, height: 40 } });
const beside = h(View, { style: box });

/** The list between two boxes, so a child after it moves the second. */
const around = (style) => h(View, { style }, beside, rows, beside);

render(
  h(
    View,
    { style: { alignItems: "flex-start" } },
    around({ flexDirection: "row", gap: 12 }),
    around({ gap: 12 }),
    around({
      flexDirection: "row",
      width: 300,
      justifyContent: "space-between",
    }),
    // Shrinks to its content: the list is its last child, and its gap is the last one.
    h(View, { style: { gap: 12, padding: 3 } }, beside, rows),
    h(
      View,
      { style: { flexDirection: "row", width: 200, gap: 12 } },
      h(Rows, { style: { flexGrow: 1, height: 40 } }),
    ),
    h(Table, {
      accessibilityLabel: "Lists",
      style: { width: 300, height: 120 },
      data: ["only"],
      keyExtractor: (item) => item,
      itemExtent: 60,
      columns: ["first", "second"].map((key) => ({
        key,
        title: key,
        renderCell: () => around({ flexDirection: "row", gap: 12 }),
      })),
    }),
  ),
);
