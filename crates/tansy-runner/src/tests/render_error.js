// An app whose component throws while it renders an update (f10b). With
// `globalThis.boundary` set, an error boundary catches it and shows "caught"; without
// one, React has nothing to show and the error is uncaught. Either way the app logs
// "shown" once it has drawn its first frame and again after the boundary's.
import { Component, createElement as h, useEffect, useState } from "react";
import { render, Text, View } from "./src/index.ts";

function Thrower() {
  throw Error("broken row");
}

/** Renders "fine", then, from a task of its own, the component that throws. */
function Switch() {
  const [failing, setFailing] = useState(false);
  useEffect(() => {
    console.log("shown");
    setTimeout(() => setFailing(true));
  }, []);
  return h(View, null, failing ? h(Thrower) : h(Text, null, "fine"));
}

function Caught() {
  useEffect(() => console.log("shown"), []);
  return h(Text, null, "caught");
}

class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? h(Caught) : this.props.children;
  }
}

render(globalThis.boundary ? h(Boundary, null, h(Switch)) : h(Switch));
