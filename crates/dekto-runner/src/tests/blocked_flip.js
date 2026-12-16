// The surfaces whose colours native turns itself: a Picker, whose list a press opens, and a
// Popover, a Menu and a Sheet, which the menu bar's "Open" opens over it. Its "Turn dark"
// asks for Dark and then stalls inside a console call that the Rust test holds, so nothing
// here runs while the window changes its appearance. "Close" is the commit that follows.
import { createElement as h, useState } from "react";
import {
  Appearance,
  Menu,
  Picker,
  Popover,
  render,
  Sheet,
  Text,
  useMenuBar,
  View,
} from "./src/index.ts";

function App() {
  const [open, setOpen] = useState(false);
  useMenuBar({
    menus: [
      {
        label: "Test",
        items: [
          { label: "Open", onSelect: () => setOpen(true) },
          { label: "Close", onSelect: () => setOpen(false) },
          {
            label: "Turn dark",
            onSelect: () => {
              Appearance.setColorScheme("dark");
              console.log("hold");
            },
          },
        ],
      },
    ],
  });
  return h(
    View,
    { style: { padding: 8 } },
    h(
      Picker,
      { accessibilityLabel: "Picker", selectedValue: "s" },
      h(Picker.Item, { label: "Small", value: "s" }),
      h(Picker.Item, { label: "Large", value: "l" }),
    ),
    h(
      Popover,
      {
        visible: open,
        accessibilityLabel: "Popover",
        anchor: { x: 300, y: 20 },
      },
      h(Text, null, "In the popover"),
    ),
    h(
      Menu,
      { visible: open, accessibilityLabel: "Menu", anchor: { x: 300, y: 200 } },
      h(Menu.Item, { title: "First" }),
      h(Menu.Separator),
      h(Menu.Item, { title: "Second" }),
    ),
    h(
      Sheet,
      { visible: open, accessibilityLabel: "Sheet" },
      h(Text, null, "In the sheet"),
    ),
  );
}

Appearance.addChangeListener(({ colorScheme }) =>
  console.log(`heard ${colorScheme}`),
);
render(h(App));
