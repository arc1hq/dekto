import { createElement } from "react";
import { Text, View, render } from "./src/index.ts";

// The first render mounts globalThis.rowCount rows, more than the heap holds.
render(
  createElement(
    View,
    null,
    Array.from({ length: globalThis.rowCount }, (_, index) =>
      createElement(Text, { key: index }, `row ${index}`),
    ),
  ),
);
