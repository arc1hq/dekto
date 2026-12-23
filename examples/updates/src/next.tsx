import { render } from "@dekto/core";
import { App } from "./app.js";

// The next release: the demo publishes it as package 2, which the update source offers.
render(
  <App
    release={{
      heading: "Updates: the next release",
      accent: "#2e8b57",
      news: "New in this release: a green accent and this line.",
    }}
  />,
);
