import { type createEmitter, owesInputRequest } from "./op-emitter.js";
import type { Event } from "./protocol.js";
import type { ElementNode, SplitPaneState } from "./shadow-tree.js";
import type { ToolbarItemHandle } from "./toolbar.js";

/**
 * The handler `event` runs on `instance`, or undefined when it runs none. Snapshot
 * events (`change_text`, `value_change`) update the instance's native state here, slider
 * gestures update `emitter.sliding` and focus events `emitter.focused`, whether or not a
 * handler results; the caller dispatches the handler at the event's priority.
 */
export function handlerFor(
  event: Exclude<Event, { kind: "menu_select" }>,
  instance: ElementNode,
  emitter: Pick<
    ReturnType<typeof createEmitter>,
    "live" | "sliding" | "focused"
  >,
): (() => void) | undefined {
  const props = instance.props;
  let handler: (() => void) | undefined;
  switch (event.kind) {
    case "image_load_start":
    case "image_load":
    case "image_error":
      if (instance.type !== "Image" || instance.request !== event.request)
        return undefined;
      if (event.kind === "image_load_start") handler = props.onLoadStart;
      else if (event.kind === "image_load" && props.onLoad) {
        const callback = props.onLoad;
        handler = () => callback({ width: event.width, height: event.height });
      } else if (event.kind === "image_error" && props.onError) {
        const callback = props.onError;
        handler = () => callback({ code: event.code });
      }
      break;
    case "value_change": {
      if (instance.type !== "Slider" && instance.type !== "Stepper") break;
      instance.native = { value: event.value, revision: event.revision };
      const callback = event.sync ? undefined : props.onValueChange;
      const reconcile = owesInputRequest(instance)
        ? props.reconcileInput
        : undefined;
      if (callback || reconcile)
        handler = () => {
          try {
            callback?.(event.value);
          } finally {
            reconcile?.();
          }
        };
      break;
    }
    case "slide_start": {
      if (
        instance.type !== "Slider" ||
        emitter.sliding.has(instance) ||
        !(props.onSlidingStart || props.onSlidingComplete)
      )
        break;
      emitter.sliding.set(instance, props.onSlidingComplete ?? (() => {}));
      const value = instance.native.value;
      const callback = props.onSlidingStart;
      if (callback) handler = () => callback(value);
      break;
    }
    case "slide_end": {
      if (instance.type !== "Slider") break;
      const started = emitter.sliding.get(instance);
      const complete = started && (props.onSlidingComplete ?? started);
      emitter.sliding.delete(instance);
      const value = instance.native.value;
      if (complete) handler = () => complete(value);
      break;
    }
    case "list_range": {
      const callback = props.onListRange;
      if (instance.type !== "View" || !callback) break;
      // Only the window fields: node, kind and priority are not part of a request.
      const request = {
        revision: event.revision,
        start: event.start,
        end: event.end,
        focus: event.focus,
        drag: event.drag,
      };
      handler = () => callback(request);
      break;
    }
    case "selection_change": {
      const callback = props.onListSelectionChange;
      if (instance.type !== "View" || !callback) break;
      const snapshot = {
        revision: event.revision,
        rows_revision: event.rows_revision,
        ranges: event.ranges,
        anchor: event.anchor,
        cursor: event.cursor,
        sync: event.sync,
      };
      handler = () => callback(snapshot);
      break;
    }
    case "split_change": {
      if (instance.type !== "View" || !props.split) break;
      // Null prototype: pane ids are application strings such as "__proto__".
      const panes: Record<string, SplitPaneState> = Object.create(null);
      const collapses: (() => void)[] = [];
      // Observed state updates for every pane before any callback runs.
      for (const entry of event.panes) {
        const pane = emitter.live.get(entry.node);
        // Only panes this split owns now; a moved or foreign node is skipped.
        if (pane?.type !== "View" || pane.parent !== instance) continue;
        const handle = pane.props.splitPaneHandle;
        if (!handle) continue;
        panes[handle.id] = { size: entry.size, collapsed: entry.collapsed };
        if (handle.collapsed === entry.collapsed) continue;
        handle.collapsed = entry.collapsed;
        const callback = pane.props.onSplitPaneCollapsedChange;
        if (callback) collapses.push(() => callback(entry.collapsed));
      }
      const callback = props.onSplitChange;
      if (callback || collapses.length)
        handler = () => {
          let failure: { error: unknown } | undefined;
          // One failing callback must not starve the others of this snapshot.
          for (const collapse of collapses)
            try {
              collapse();
            } catch (error) {
              failure ??= { error };
            }
          try {
            callback?.(panes, { active: event.active });
          } catch (error) {
            failure ??= { error };
          }
          if (failure) throw failure.error;
        };
      break;
    }
    case "row_action": {
      const row = emitter.live.get(event.row);
      const callback = props.onListRowAction;
      // As for reorder: only a wrapper of this list at its committed index.
      if (
        instance.type === "View" &&
        callback &&
        row?.type === "View" &&
        row.parent === instance &&
        row.props.rowIndex === event.index
      )
        handler = () => callback(event.index);
      break;
    }
    case "disclosure": {
      const callback = props.onListDisclosure;
      if (instance.type !== "View" || !callback) break;
      // Only the intent fields: node, kind and priority are routing.
      const intent = {
        rows_revision: event.rows_revision,
        index: event.index,
        action: event.action,
        recursive: event.recursive,
        input: event.input,
      };
      handler = () => callback(intent);
      break;
    }
    case "drop_files": {
      const callback = props.onFileDrop;
      if (instance.type === "View" && callback)
        handler = () =>
          callback({
            x: event.x,
            y: event.y,
            total: event.total,
            files: event.files.map((file) => ({
              ...file,
              handle: file.handle as import("./events.js").DroppedFileHandle,
            })),
          });
      break;
    }
    case "reorder": {
      const row = emitter.live.get(event.row);
      const callback = props.onReorder;
      if (
        instance.type === "View" &&
        callback &&
        row?.type === "View" &&
        row.parent === instance &&
        row.props.reorderIndex === event.from
      )
        handler = () =>
          callback({ from: event.from, to: event.to, input: event.input });
      break;
    }
    case "press":
      handler = props.onPress;
      break;
    case "toolbar_overflow": {
      const callback = props.onToolbarOverflow;
      if (instance.type !== "View" || !callback) break;
      const items: ToolbarItemHandle[] = [];
      // Only items that are still this button's siblings; a moved, destroyed or
      // foreign node is skipped, as split_change skips foreign panes.
      for (const node of event.items) {
        const item = emitter.live.get(node);
        if (item?.type !== "View" || item.parent !== instance.parent) continue;
        const handle = item.props.toolbarItemHandle;
        if (handle) items.push(handle);
      }
      if (items.length) handler = () => callback(items);
      break;
    }
    case "context_menu": {
      const callback = props.onContextMenu;
      if (callback)
        handler = () =>
          callback({ nativeEvent: { pageX: event.x, pageY: event.y } });
      break;
    }
    case "layout_change": {
      const callback = props.onLayout;
      if (callback)
        handler = () =>
          callback({
            nativeEvent: {
              layout: {
                x: event.x,
                y: event.y,
                width: event.width,
                height: event.height,
              },
            },
          });
      break;
    }
    case "at_end_change": {
      const callback = props.onAtEndChange;
      if (callback) handler = () => callback(event.at_end);
      break;
    }
    case "change_text": {
      if (instance.type !== "TextInput") break;
      instance.native = {
        text: event.text,
        revision: event.revision,
        selection: event.selection,
        composing: event.composing !== null,
      };
      // A sync snapshot only answers a request; it is never a user edit.
      const callback = event.sync ? undefined : props.onChangeText;
      const reconcile = owesInputRequest(instance)
        ? props.reconcileInput
        : undefined;
      if (!callback && !reconcile) break;
      handler = () => {
        try {
          callback?.(event.text, {
            revision: event.revision,
            selection: event.selection,
            composing: event.composing,
          });
        } finally {
          // Joins the handler's own updates: one commit, one batch.
          reconcile?.();
        }
      };
      break;
    }
    case "submit":
      if (instance.type === "TextInput") handler = props.onSubmit;
      break;
    case "request_close":
      handler = props.onRequestClose;
      break;
    case "show":
      handler = props.onShow;
      break;
    case "dismiss":
      handler = props.onDismiss;
      break;
    case "focus":
      emitter.focused.add(instance);
      handler = props.onFocus;
      break;
    case "blur":
      emitter.focused.delete(instance);
      handler = props.onBlur;
      break;
    case "key_down": {
      const callback = props.onKeyDown;
      if (callback)
        handler = () =>
          callback({
            key: event.key,
            modifiers: event.modifiers,
            repeat: event.repeat,
          });
      break;
    }
    case "key_up": {
      const callback = props.onKeyUp;
      if (callback)
        handler = () =>
          callback({ key: event.key, modifiers: event.modifiers });
      break;
    }
  }
  return handler;
}
