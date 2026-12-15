import { createElement, type ReactNode, useState } from "react";
import { AppKitColor, AppKitOpacity } from "./appkit-palette.js";
import { Pressable, type PressableProps, Text, View } from "./components.js";
import {
  type StyleInput,
  StyleSheet,
  type TextStyle,
  type ViewStyle,
} from "./style.js";

/** A disclosure header and content that stays mounted while collapsed. */
export interface DisclosureGroupProps {
  /** Visible header; text is wrapped in Text, other nodes render as supplied. */
  title: ReactNode;
  /** Controlled expansion. Cannot be combined with defaultExpanded. */
  expanded?: boolean;
  /** Initial uncontrolled expansion; defaults to false. */
  defaultExpanded?: boolean;
  /** Called with the requested expansion after activation. */
  onExpandedChange?: (expanded: boolean) => void;
  /** Removes header activation and focus and dims the header. */
  disabled?: boolean;
  /** Always mounted, including before the first expansion. */
  children?: ReactNode;
  /** Style of the outer group. */
  style?: StyleInput<ViewStyle>;
  /** Style of the pressable header, after its defaults. */
  headerStyle?: StyleInput<ViewStyle>;
  /** Style of the content wrapper, after its defaults. */
  contentStyle?: StyleInput<ViewStyle>;
  /**
   * Style of the ▸/▾ mark Text. Unset, it sends no style and follows the system
   * label colour, like an unstyled title; an app that draws its own light surface in
   * Dark (or dark in Light) sets a colour here as it does on its title.
   */
  markStyle?: StyleInput<TextStyle>;
  /** Header name; otherwise native derives it from the title's text. */
  accessibilityLabel?: string;
}

const styles = StyleSheet.create({
  header: {
    flexDirection: "row",
    alignItems: "center",
    gap: 6,
    padding: 4,
    borderWidth: 2,
    borderColor: "transparent",
    borderRadius: 4,
    cursor: "pointer",
  },
  disabled: { opacity: AppKitOpacity.DISABLED, cursor: "default" },
  content: { paddingLeft: 24 },
});

/**
 * One native button toggles a retained content View. Pointer, Enter, Space and
 * assistive activation share Pressable's press path; no JS key handler is needed.
 */
export function DisclosureGroup(props: DisclosureGroupProps): ReactNode {
  if (props.expanded !== undefined && props.defaultExpanded !== undefined)
    throw new TypeError(
      "DisclosureGroup cannot combine expanded and defaultExpanded",
    );
  for (const name of ["expanded", "defaultExpanded", "disabled"] as const)
    if (props[name] !== undefined && typeof props[name] !== "boolean")
      throw new TypeError(`DisclosureGroup ${name} must be boolean`);
  const [localExpanded, setLocalExpanded] = useState(
    props.defaultExpanded ?? false,
  );
  const expanded = props.expanded ?? localExpanded;
  const disabled = props.disabled === true;
  const header: PressableProps = {
    accessibilityRole: "button",
    accessibilityState: { expanded, disabled },
    focusable: !disabled && "keyboard",
    style: [styles.header, props.headerStyle, disabled && styles.disabled],
  };
  if (props.accessibilityLabel !== undefined)
    header.accessibilityLabel = props.accessibilityLabel;
  if (!disabled) {
    header.focusStyle = { borderColor: AppKitColor.ACCENT };
    header.onPress = () => {
      if (props.expanded === undefined) setLocalExpanded(!expanded);
      props.onExpandedChange?.(!expanded);
    };
  }
  return createElement(
    View,
    { style: props.style },
    createElement(
      Pressable,
      header,
      createElement(
        Text,
        { accessibilityElementsHidden: true, style: props.markStyle },
        expanded ? "▾" : "▸",
      ),
      typeof props.title === "string"
        ? createElement(Text, null, props.title)
        : props.title,
    ),
    createElement(
      View,
      { hidden: !expanded, style: [styles.content, props.contentStyle] },
      props.children,
    ),
  );
}
