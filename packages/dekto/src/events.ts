import {
  ContinuousEventPriority,
  DefaultEventPriority,
  DiscreteEventPriority,
} from "react-reconciler/constants.js";

/** Passed to `onContextMenu`: the request point in window logical points. */
export interface ContextMenuRequestEvent {
  nativeEvent: { pageX: number; pageY: number };
}

/**
 * Passed to `onLayout`: the element's border box in points, relative to the border box of
 * its parent, as React Native's.
 */
export interface LayoutEvent {
  nativeEvent: {
    layout: { x: number; y: number; width: number; height: number };
  };
}

/** The layout callback of the elements native reports frames for. */
export interface LayoutProps {
  /**
   * Receives this element's frame after native laid it out: once when it is first laid
   * out, then each time the frame changed, newest value only. Scrolling a parent does not
   * change it. The answer is always at least one drawn frame late, so size elements with
   * `style` and use this for decisions, such as a number of columns.
   */
  onLayout?: (event: LayoutEvent) => void;
}

/** Opaque file capability, valid only in the native session that issued it. */
export type DroppedFileHandle = number & {
  readonly __droppedFile: unique symbol;
};

/** Metadata disclosed by native; paths require the packager grant. */
export interface DroppedFile {
  readonly name: string;
  readonly handle: DroppedFileHandle;
  readonly path: string | null;
}

/** A completed file drop in window logical points; total includes capped files. */
export interface FileDropEvent {
  readonly files: readonly DroppedFile[];
  readonly total: number;
  readonly x: number;
  readonly y: number;
}

const priorities = {
  discrete: DiscreteEventPriority,
  continuous: ContinuousEventPriority,
  default: DefaultEventPriority,
};
/** Only discrete input forces a synchronous commit; other input uses root batching. */
export function dispatchAtPriority(
  kind: keyof typeof priorities,
  priority: { current: number },
  handler: () => void,
  flush: (callback: () => void) => void,
): void {
  const previous = priority.current;
  priority.current = priorities[kind];
  try {
    if (kind === "discrete") flush(handler);
    else handler();
  } catch (error) {
    console.error("Dekto event handler failed", error);
  } finally {
    priority.current = previous;
  }
}
