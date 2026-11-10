// The M1 acceptance app: a scroll view of rows with a hover background and a Pressable
// with hover and pressed backgrounds. Right after mounting, JS stalls inside a console
// call that the Rust test holds until it has driven the window; nothing here runs while
// the window scrolls, hovers and presses.
import { createElement as h, useEffect, useState } from "react";
import {
  List,
  Pressable,
  render,
  ScrollView,
  StyleSheet,
  Text,
  View,
} from "./src/index.ts";

const ROWS = 200;

const styles = StyleSheet.create({
  list: { height: 200 },
  row: { height: 20, paddingHorizontal: 8, backgroundColor: "#f8f9fa" },
  rowHover: { backgroundColor: "#ffd666" },
  button: { width: 160, height: 40, backgroundColor: "#3b5bdb" },
  buttonHover: { backgroundColor: "#4c6ef5" },
  buttonPressed: { backgroundColor: "#d6336c" },
  label: { color: "#ffffff", fontSize: 14 },
});

function App() {
  const [presses, setPresses] = useState(0);
  useEffect(() => {
    // The test blocks the JS thread inside this call: a stall it controls.
    console.log("stall");
  }, []);
  return h(
    View,
    null,
    h(
      ScrollView,
      { style: styles.list },
      Array.from({ length: ROWS }, (_, index) =>
        h(
          View,
          {
            key: index,
            style: styles.row,
            hoverStyle: styles.rowHover,
            focusable: index === 0,
            focusStyle: { backgroundColor: "#66cc99" },
            pressedStyle: styles.buttonPressed,
            onFocus: () => console.log("row:focus"),
            onBlur: () => console.log("row:blur"),
            onKeyDown: (event) => console.log(`row:down:${event.key}`),
            onKeyUp: (event) => console.log(`row:up:${event.key}`),
            onPress: () => console.log("row:press"),
          },
          h(Text, null, `Row ${index}`),
        ),
      ),
    ),
    h(
      Pressable,
      {
        style: styles.button,
        hoverStyle: styles.buttonHover,
        pressedStyle: styles.buttonPressed,
        onFocus: () => console.log("button:focus"),
        onBlur: () => console.log("button:blur"),
        onKeyDown: (event) => console.log(`button:down:${event.key}`),
        onKeyUp: (event) => console.log(`button:up:${event.key}`),
        onPress: () => {
          console.log("button:press");
          setPresses((value) => value + 1);
        },
      },
      h(Text, { style: styles.label }, `presses ${presses}`),
    ),
    h(List, {
      data: Array.from({ length: 500 }, (_, index) => index),
      keyExtractor: (item) => String(item),
      itemExtent: 20,
      style: { height: 120 },
      renderItem: ({ item }) => h(Text, null, `Native row ${item}`),
    }),
  );
}

render(h(App));
