import { createElement, useState } from "react";
import { Pressable, render, Text, View } from "./src/index.ts";

// Pressing the button renders the shape named by globalThis.shape.
const rows = (count) =>
  createElement(
    View,
    null,
    Array.from({ length: count }, (_, index) =>
      createElement(Text, { key: index }, `row ${index}`),
    ),
  );

function Heavy() {
  if (globalThis.shape === "elements") {
    // Exhausts the heap inside user render code.
    const elements = [];
    for (;;)
      elements.push(createElement(Text, { key: elements.length }, "row"));
  }
  if (globalThis.shape === "fibers")
    // Elements fit; the reconciler's fibers and host instances do not.
    return rows(globalThis.rowCount);
  if (globalThis.shape === "null") throw null;
  // QuickJS's own error type, built by JS, with the engine's out-of-memory message.
  if (globalThis.shape === "internal")
    throw new globalThis.InternalError("out of memory");
  throw new Error("ordinary render failure");
}

function App() {
  const [heavy, setHeavy] = useState(false);
  return createElement(
    View,
    null,
    createElement(Pressable, { onPress: () => setHeavy(true) }),
    heavy ? createElement(Heavy) : createElement(Text, null, "light"),
  );
}
render(createElement(App));
