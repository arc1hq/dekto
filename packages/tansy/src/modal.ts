import {
  createContext,
  createElement,
  type ReactNode,
  useContext,
  useLayoutEffect,
  useState,
} from "react";
import type { LayerAnimation } from "./protocol.js";
import type { HostProps } from "./shadow-tree.js";
import { StyleSheet } from "./style.js";

/**
 * Renders `children` into the window root that owns the current React tree, inside the
 * same React root, so a portal's creates and appends join the commit (and the one
 * batch) that mounted it.
 */
export type RootPortal = (children: ReactNode) => ReactNode;

/** Provided once per `createRoot` above the application; adds no host node. */
export const RootPortalContext = createContext<RootPortal | null>(null);

export interface ModalProps {
  children?: ReactNode;
  /**
   * Whether the modal is open. Closing keeps it mounted while native plays the exit
   * animation; it unmounts when native reports `dismiss`. Defaults to true.
   */
  visible?: boolean;
  /**
   * Draws the modal over the window with no background of its own, so a translucent
   * child can show the page beneath. Defaults to false: an opaque white background.
   */
  transparent?: boolean;
  /** Native appearance and disappearance animation. Defaults to `"none"`. */
  animationType?: LayerAnimation;
  /** Called when the user asks the topmost open modal to close (Escape). */
  onRequestClose?: () => void;
  /** Called once native reports that the modal finished appearing. */
  onShow?: () => void;
  /**
   * Called after a modal closed by `visible={false}` has finished disappearing and
   * has been removed. Not called when the `Modal` element itself unmounts.
   */
  onDismiss?: () => void;
  /** Accessible role of the modal. Defaults to `"dialog"`. */
  accessibilityRole?: "dialog" | "alertdialog";
  /** Accessible name of the modal, at most 4096 UTF-8 bytes. */
  accessibilityLabel?: string;
  /** Alias of `accessibilityLabel` that takes precedence over it. */
  "aria-label"?: string;
}

// React Native's default, and also the window's default background today: Tansy has
// no dark mode yet. A native window-colour fill comes with a future appearance feature.
const OPAQUE_LAYER_BACKGROUND = "#ffffff";

const layerStyles = StyleSheet.create({
  opaque: { backgroundColor: OPAQUE_LAYER_BACKGROUND },
});

/**
 * `mounted`: the layer exists (open or closing). `dismissed`: native reported the
 * exit finished, the commit removes the layer, and `onDismiss` is still owed.
 * `unmounted`: no layer.
 */
type Status = "mounted" | "dismissed" | "unmounted";

/** Shares the close-then-remove lifecycle of root dialog layers. @internal */
export function useLayerStatus(visible: boolean, onDismiss?: () => void) {
  const [status, setStatus] = useState<Status>(
    visible ? "mounted" : "unmounted",
  );
  // Render-phase adjustment (React's "state from props" pattern): opening needs no
  // extra commit, and a visible modal never lets a `dismiss` remove its layer.
  if (visible && status !== "mounted") setStatus("mounted");
  useLayoutEffect(() => {
    if (status !== "dismissed") return;
    // The removal batch was sent in this commit before layout effects run.
    setStatus("unmounted");
    onDismiss?.();
  }, [status, onDismiss]);
  return {
    mounted: status === "mounted" || visible,
    onDismiss: () => setStatus("dismissed"),
  };
}

/**
 * React Native's `Modal`: its children are drawn over the whole window, above every
 * ordinary view and above modals opened earlier, in a native layer attached to the
 * window root. Opening is one commit; closing patches the layer closed and removes it
 * when native reports that its exit finished.
 */
export function Modal(props: ModalProps): ReactNode {
  const portal = useContext(RootPortalContext);
  if (!portal)
    throw new Error("Modal must be rendered inside a Tansy createRoot tree");
  const visible = props.visible ?? true;
  const status = useLayerStatus(visible, props.onDismiss);
  if (!status.mounted) return null;
  const host: HostProps = {
    layer: {
      modal: { animation: props.animationType ?? "none", open: visible },
    },
    accessibilityRole: props.accessibilityRole ?? "dialog",
  };
  if (!props.transparent) host.style = layerStyles.opaque;
  if (props.accessibilityLabel !== undefined)
    host.accessibilityLabel = props.accessibilityLabel;
  if (props["aria-label"] !== undefined)
    host["aria-label"] = props["aria-label"];
  if (props.onRequestClose) host.onRequestClose = props.onRequestClose;
  if (props.onShow) host.onShow = props.onShow;
  // A `dismiss` that raced a reopen (or reaches an open layer) is undone by the
  // render-phase adjustment above before anything commits: no op, no onDismiss.
  host.onDismiss = status.onDismiss;
  return portal(createElement("Layer", host, props.children));
}
