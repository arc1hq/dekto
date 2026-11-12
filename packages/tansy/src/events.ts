import {
  ContinuousEventPriority,
  DefaultEventPriority,
  DiscreteEventPriority,
} from "react-reconciler/constants.js";

/** Passed to `onContextMenu`: the request point in window logical points. */
export interface ContextMenuRequestEvent {
  nativeEvent: { pageX: number; pageY: number };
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
    console.error("Tansy event handler failed", error);
  } finally {
    priority.current = previous;
  }
}
