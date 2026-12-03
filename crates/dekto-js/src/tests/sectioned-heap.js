// The data baseline retains the identical section objects and item arrays. No
// flattened array is retained by the app in either mode.
import { createElement as h, useState } from "react";
import { Pressable, render, SectionList, Text, View } from "./src/index.ts";

const { count, sections, mode, measured } = globalThis.sectionedHeap;

function App() {
  const [data] = useState(() =>
    Array.from({ length: sections }, (_, section) => ({
      key: String(section),
      data: Array.from({ length: count / sections }, (_, index) => ({
        id: section * (count / sections) + index,
      })),
    })),
  );
  // Match the existing List heap app: a live event keeps React's root/fiber
  // graph reachable even when the data-only branch has no List callback.
  const [, setPresses] = useState(0);
  return h(
    View,
    null,
    h(Pressable, { onPress: () => setPresses((value) => value + 1) }),
    mode === "data"
      ? h(Text, null, `${data.length}`)
      : h(SectionList, {
          windowed: true,
          sections: data,
          keyExtractor: (item) => String(item.id),
          ...(measured ? { estimatedItemExtent: 40 } : { itemExtent: 40 }),
          stickySectionHeadersEnabled: true,
          style: { height: 800 },
          renderSectionHeader: ({ section }) => h(Text, null, section.key),
          renderItem: ({ item }) =>
            h(View, { style: { height: 40 } }, h(Text, null, `Row ${item.id}`)),
        }),
  );
}

render(h(App));
