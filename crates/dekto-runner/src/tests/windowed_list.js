// The List C acceptance app: a windowed List over many logical rows, three buttons
// above it and one below. "hold" and "edit" block the JS thread inside a console call that the Rust
// test controls; "edit" then prepends rows, so its commit lands before JS reads any
// range request queued during the hold. "probe" logs a marker the test waits for, so
// it can tell which batches JS sent before that marker. "select" gives the list its next
// selection mode, and may block JS once that is committed. The test sets
// `globalThis.windowedTest` before this bundle runs.
import { createElement as h, useEffect, useRef, useState } from "react";
import { List, Pressable, render, Text, View } from "./src/index.ts";

const config = globalThis.windowedTest;
const PREPENDED = 5;
const MODES = [undefined, "multiple", "single"];

const styles = {
  button: { width: 160, height: 40, backgroundColor: "#3b5bdb" },
  list: { height: 200, backgroundColor: "#ffffff" },
  row: { height: config.rowHeight, backgroundColor: "#f8f9fa" },
  rowHover: { backgroundColor: "#ffd666" },
  rowFocus: { backgroundColor: "#66cc99" },
};

function Row({ index }) {
  return h(
    View,
    {
      style: styles.row,
      hoverStyle: styles.rowHover,
      focusable: true,
      focusStyle: styles.rowFocus,
      onFocus: () => console.log(`focus:${index}`),
      onBlur: () => console.log(`blur:${index}`),
      onKeyDown: (event) => console.log(`down:${index}:${event.key}`),
      onKeyUp: (event) => console.log(`up:${index}:${event.key}`),
    },
    h(Text, null, `${index}`),
  );
}

function App() {
  const listRef = useRef(null);
  const [data, setData] = useState(() =>
    Array.from({ length: config.count }, (_, id) => ({ id })),
  );
  const [selects, setSelects] = useState(0);
  useEffect(() => {
    if (config.stall === "mount") console.log("stall");
  }, []);
  useEffect(() => {
    if (config.stall === "select" && selects > 0) console.log("stall");
  }, [selects]);
  const extent = config.measured
    ? { estimatedItemExtent: 20 }
    : { itemExtent: config.rowHeight };
  return h(
    View,
    null,
    h(Pressable, {
      style: styles.button,
      onPress: () => {
        if (config.scrollTarget !== undefined) {
          listRef.current.scrollToIndex({ index: config.scrollTarget });
        } else {
          console.log("stall");
        }
      },
    }),
    h(Pressable, {
      style: styles.button,
      onPress: () => {
        console.log("stall");
        setData((rows) => [
          ...Array.from({ length: PREPENDED }, (_, offset) => ({
            id: -1 - offset,
          })),
          ...rows,
        ]);
      },
    }),
    h(Pressable, {
      style: styles.button,
      onPress: () => console.log("probe"),
    }),
    h(List, {
      ref: listRef,
      windowed: true,
      initialNumToRender: config.initial,
      stickToEnd: config.stickToEnd,
      selectionMode: MODES[selects % MODES.length],
      data,
      keyExtractor: (item) => String(item.id),
      style: styles.list,
      ...extent,
      renderItem: ({ index }) => h(Row, { index }),
    }),
    h(Pressable, {
      style: styles.button,
      onPress: () => setSelects((count) => count + 1),
    }),
  );
}

render(h(App));
