import { createElement, useState } from "react";
import { List, Pressable, render, Text, View } from "./src/index.ts";

const rows = Array.from({ length: globalThis.rowCount }, (_, index) => index);
function App() {
  const [removed, setRemoved] = useState(false);
  const [semantics, setSemantics] = useState(false);
  return createElement(
    View,
    null,
    createElement(Pressable, { onPress: () => setRemoved(true) }),
    createElement(Pressable, { onPress: () => setSemantics(true) }),
    semantics
      ? createElement(Text, null, "Semantics")
      : createElement(List, {
          data: removed ? rows.slice(1) : rows,
          getItemAccessibility: globalThis.wrapperLabels
            ? (item, index) => ({
                accessibilityLabel: `Wrapper row ${item} index ${index}`,
              })
            : undefined,
          itemExtent: 36,
          overscan: 0,
          keyExtractor: String,
          renderItem: ({ item }) =>
            globalThis.decorated
              ? createElement(
                  View,
                  {
                    hidden: item === 3,
                    accessibilityElementsHidden: item === 4,
                    accessibilityLabel: `Declared row ${item}`,
                    focusable: item % 2 === 0,
                    onPress: () => {},
                    onFocus: () => {},
                    onBlur: () => {},
                    focusStyle: { backgroundColor: "#ffaaaa" },
                    style: { height: 36, justifyContent: "center" },
                  },
                  createElement(Text, null, `List text ${item}`),
                )
              : createElement(Text, null, item),
        }),
  );
}
render(createElement(App));
