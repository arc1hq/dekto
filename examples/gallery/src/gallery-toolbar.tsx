import {
  StyleSheet,
  Text,
  Toolbar,
  ToolbarItem,
  ToolbarSpacer,
  useColorScheme,
  useTitlebar,
} from "@dekto/core";
import { type ReactNode, useState } from "react";

/**
 * The window toolbar: first in the root column, so with `--titlebar transparent` it
 * fills the titlebar strip beside the traffic lights. Only plain Text and spacers sit
 * outside the items, so the title and counter drag the window like empty bar space.
 * The counter comes first among enabled items: its every press changes the bar.
 * The bar's bottom border is its hairline.
 */
export function GalleryToolbar(): ReactNode {
  const dark = useColorScheme() === "dark";
  // AppKit's window title ink while the window is not key (TL-5: 183 Light, 86 Dark),
  // which native applies to the title and counter with no commit.
  const inactive = { color: dark ? "#565656" : "#b7b7b7" };
  const [presses, setPresses] = useState(0);
  const [pinned, setPinned] = useState(false);
  const titlebar = useTitlebar();
  // Toolbar's own floor: the titlebar strip's height, or 40 pt in a standard window.
  const floor = titlebar.style === "transparent" ? titlebar.height : 40;
  return (
    <Toolbar
      accessibilityLabel="Gallery toolbar"
      style={{
        backgroundColor: dark ? "#2b2a27" : "#ebe6da",
        borderBottomWidth: StyleSheet.hairlineWidth,
        borderColor: dark ? "#45433d" : "#d8d2c4",
        // The floor is a border-box height: raised by the line, the content box keeps
        // the floor's height, so the items and the line sit where they did when a
        // 1 pt View followed the bar.
        minHeight: floor + StyleSheet.hairlineWidth,
      }}
    >
      {/* 15 pt bold: the window title size of a native unified toolbar (TL-0). */}
      <Text
        style={{
          fontSize: 15,
          fontWeight: "bold",
          color: dark ? "#f5f5f7" : "#1d1b16",
        }}
        inactiveStyle={inactive}
      >
        Gallery
      </Text>
      <Text
        style={{ fontSize: 12, color: dark ? "#a8a59c" : "#6b6556" }}
        inactiveStyle={inactive}
      >{`Toolbar presses: ${presses}`}</Text>
      {/* Flexible space before the items: a counter that grows moves no item. */}
      <ToolbarSpacer flexible />
      <ToolbarItem
        label="Count"
        accessibilityLabel="Count a toolbar press"
        onPress={() => setPresses((count) => count + 1)}
      />
      <ToolbarItem
        label="Pin"
        accessibilityLabel="Pin the gallery toolbar"
        selected={pinned}
        onPress={() => setPinned((value) => !value)}
      />
      <ToolbarItem
        label="Share"
        accessibilityLabel="Share gallery"
        disabled
        // Disabled drops the handler; if one ever ran, the throw reports it.
        onPress={() => {
          throw new Error("A disabled toolbar item was pressed");
        }}
      />
    </Toolbar>
  );
}
