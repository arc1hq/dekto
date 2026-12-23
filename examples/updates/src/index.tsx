import { render } from "@dekto/core";
import { App } from "./app.js";

// The first release: the demo builds it as package 1, the package the runner embeds.
render(
  <App
    release={{ heading: "Updates: the first release", accent: "#4169e1" }}
  />,
);
