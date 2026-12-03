import { createElement, type ReactNode, useContext, useRef } from "react";
import { useColorScheme } from "./appearance.js";
import { AppKitColor } from "./appkit-palette.js";
import { type ModalProps, RootPortalContext, useLayerStatus } from "./modal.js";
import type { HostProps } from "./shadow-tree.js";
import type { StyleInput, ViewStyle } from "./style.js";

/** A content-sized dialog panel whose placement and motion belong to native. */
export interface SheetProps
  extends Omit<ModalProps, "transparent" | "animationType"> {
  /** Panel style, merged over the appearance-aware defaults. */
  style?: StyleInput<ViewStyle>;
  /** Called when the user requests closing with Escape or Command-period. */
  onRequestClose?: () => void;
}

/** Opens a root-portalled panel; closing retains it until native reports dismissal. */
export function Sheet(props: SheetProps): ReactNode {
  const portal = useContext(RootPortalContext);
  if (!portal)
    throw new Error("Sheet must be rendered inside a Dekto createRoot tree");
  const scheme = useColorScheme();
  const visible = props.visible ?? true;
  const status = useLayerStatus(visible, props.onDismiss);
  const warned = useRef(false);
  if (process.env.NODE_ENV !== "production" && !warned.current) {
    const ignored = (style: StyleInput<ViewStyle>): boolean => {
      if (!style) return false;
      if (Array.isArray(style)) return style.some(ignored);
      return Object.keys(style).some((key) =>
        // Flex-item fields only: the panel's own container fields lay out its children.
        /^(position|inset|top|left|right|bottom|flex|flexGrow|flexShrink|flexBasis)$|^margin/.test(
          key,
        ),
      );
    };
    if (ignored(props.style)) {
      warned.current = true;
      console.warn(
        "Sheet: native ignores position, inset, margin and flex-item style fields",
      );
    }
  }
  if (!status.mounted) return null;
  const host: HostProps = {
    layer: { sheet: { open: visible } },
    accessibilityRole: props.accessibilityRole ?? "dialog",
    style: [
      // desk-1 measured an AppKit sheet on screen in Dark (macOS 26.5, 2x): its panel
      // is 30 over a 30 window, the Dark window colour, and Light is 255. desk-2 read a
      // 1 pt rim at 75 inside the Dark panel's edge (a 1 px line of 2 outside it is not
      // drawn); no Light capture shows one. The Dark padding gives up that point, so
      // content sits 20 in from the edge in both appearances.
      scheme === "dark"
        ? {
            backgroundColor: AppKitColor.BACKGROUND_DARK,
            borderWidth: 1,
            borderColor: "#4b4b4b",
            borderRadius: 26,
            padding: 19,
            flexDirection: "column",
          }
        : {
            backgroundColor: "#ffffff",
            borderRadius: 26,
            padding: 20,
            flexDirection: "column",
          },
      props.style,
    ],
    onDismiss: status.onDismiss,
  };
  if (props.accessibilityLabel !== undefined)
    host.accessibilityLabel = props.accessibilityLabel;
  if (props["aria-label"] !== undefined)
    host["aria-label"] = props["aria-label"];
  if (props.onRequestClose) host.onRequestClose = props.onRequestClose;
  if (props.onShow) host.onShow = props.onShow;
  return portal(createElement("Layer", host, props.children));
}
