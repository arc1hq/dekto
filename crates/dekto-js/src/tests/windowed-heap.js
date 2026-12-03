// A windowed List over `count` small items, or ("data" mode) the same items held in
// state with no List, so the difference between the two is the heap the List adds
// above the app's own data. Pressing the button logs "idle". The press is ordered
// after every request the test posted, and its discrete update makes React flush
// the pending passive work of earlier commits before rendering, so the log comes
// from a layout effect that runs after all of it. The test sets
// `globalThis.windowedHeap` first.
import { createElement as h, useLayoutEffect, useState } from "react";
import { List, Pressable, render, Text, View } from "./src/index.ts";

const { count, mode } = globalThis.windowedHeap;

function App() {
  const [data] = useState(() =>
    Array.from({ length: count }, (_, id) => ({ id })),
  );
  const [presses, setPresses] = useState(0);
  useLayoutEffect(() => {
    if (presses > 0) console.log("idle");
  }, [presses]);
  return h(
    View,
    null,
    h(Pressable, { onPress: () => setPresses((value) => value + 1) }),
    mode === "data"
      ? h(Text, null, `${data.length}`)
      : h(List, {
          windowed: true,
          data,
          keyExtractor: (item) => String(item.id),
          itemExtent: 40,
          style: { height: 800 },
          renderItem: ({ item }) =>
            h(View, { style: { height: 40 } }, h(Text, null, `Row ${item.id}`)),
        }),
  );
}

render(h(App));
