import {
  createElement,
  type ReactNode,
  useContext,
  useInsertionEffect,
  useState,
  useSyncExternalStore,
} from "react";
import { unknownValue } from "./accessibility.js";
import {
  closeWindowEnvironment,
  createWindowStore,
  openWindowEnvironment,
  WindowContext,
  type WindowEnvironment,
} from "./environment.js";
import {
  createWindowDeclarations,
  useWindowTitle,
  WindowDeclarationsContext,
} from "./menu-bar.js";
import { type RootPortal, RootPortalContext } from "./modal.js";
import {
  DEFAULT_TRANSPARENT_TITLEBAR,
  MAX_TRANSPARENT_TITLEBAR,
  MAX_WINDOW_ROOT,
  MAX_WINDOWS,
  MIN_TRANSPARENT_TITLEBAR,
  type Op,
  type WindowSpec,
} from "./protocol.js";
import { windowHost } from "./renderer.js";
import { nativeId, type RootNode } from "./shadow-tree.js";
import { MAX_LAYOUT_POINTS } from "./style.js";

export interface WindowProps {
  /**
   * The window's title, repaired as `useWindowTitle` repairs one: each control
   * character becomes a space and the text is cut to 1024 UTF-8 bytes.
   */
  title: string;
  /** Shows the edited dot in the close button. Defaults to false (null too). */
  edited?: boolean;
  /**
   * The content size the window opens with, in points: each finite, above 0 and at
   * most 2^24. Read when the window opens; a later change is ignored.
   */
  width: number;
  height: number;
  /**
   * The smallest content size the user can resize the window to, in points, each at
   * most the opening size on its axis. Absent, the system minimum. Fixed at open.
   */
  minWidth?: number;
  minHeight?: number;
  /** Whether the user can resize the window. Defaults to true (null too). Fixed at open. */
  resizable?: boolean;
  /**
   * The system titlebar (`"standard"`, the default), or content drawn beneath a
   * transparent bar of `height` points (28 to 96, default 52) that holds the window
   * controls. Fixed at open.
   */
  titlebar?: "standard" | { transparent: true; height?: number };
  /**
   * Called when the user asks to close the window: its close button, Cmd-W, or Close
   * in the Window menu. Unmount the `Window` to close it. Without a handler when the
   * window opens, its close button is disabled and Cmd-W does nothing in it.
   */
  onRequestClose?: () => void;
  children?: ReactNode;
}

type Host = NonNullable<ReturnType<typeof windowHost>>;
type Declarations = ReturnType<typeof createWindowDeclarations>;

/** One mounted `<Window>`; made at its first render, kept while it is mounted. */
interface Instance {
  readonly container: RootNode;
  readonly declarations: Declarations;
  readonly portal: RootPortal;
  /** What the hooks of its content read; `WindowContext` provides it. */
  readonly environment: WindowEnvironment;
  /** The latest committed props. */
  props: WindowProps;
  /** The spec the window opened with; set at the commit that opens it. */
  opened: WindowSpec | null;
  /** Development only: a fixed prop changed after open and that was reported. */
  warned: boolean;
}

/** The session's windows. Exists once a `<Window>` has rendered. */
interface Windows {
  readonly host: Host;
  /** The ID the next window root gets. */
  next: number;
  /** Windows open after the last commit, the main one not counted. */
  open: number;
  /**
   * Windows rendered to open since the last commit, in this task. A render that never
   * commits leaves them until the next commit or the end of the task, so a render that
   * is abandoned, or that yields, never counts against a later one.
   */
  readonly claims: Set<Instance>;
  /** Windows whose roots this commit named, in ID order. */
  opening: Instance[];
  /** This commit's `close_window` ops. */
  closes: Op[];
  /**
   * The open windows by when they last became key or opened, oldest first: a window's
   * container, or null for the main window, which is always there. The last is key.
   */
  readonly recent: (RootNode | null)[];
}

let current: Windows | undefined;

/** The `useIsKeyWindow` subscribers; each compares its window with the key one. */
const keyListeners = new Set<() => void>();

function notifyKey(): void {
  for (const listener of [...keyListeners]) listener();
}

/** Makes `root` the key window; false when it already was. */
function promote(windows: Windows, root: RootNode | null): boolean {
  const { recent } = windows;
  const index = recent.indexOf(root);
  if (index === recent.length - 1) return false;
  if (index >= 0) recent.splice(index, 1);
  recent.push(root);
  return true;
}

/** The handler of a `window_key` event posted on `root`'s window. */
const becameKey = (windows: Windows, root: RootNode | null) => () => {
  if (promote(windows, root)) notifyKey();
};

function sessionWindows(host: Host): Windows {
  if (current?.host === host) return current;
  const windows: Windows = {
    host,
    next: Math.max(...globalThis.__dekto.startup.roots) + 1,
    open: 0,
    claims: new Set(),
    opening: [],
    closes: [],
    recent: [null],
  };
  // A startup root's declarations route only menu selections; `window_key` on one
  // makes the main window key again.
  for (const declarations of host.declarations.values()) {
    const route = declarations.route;
    declarations.route = (event) =>
      event.kind === "window_key" ? becameKey(windows, null) : route(event);
  }
  // A batch opens its windows first, since every other op may name their roots, and
  // closes them last, after React has emptied them: one batch opens and fills a window,
  // or empties and closes one. With no window opening or closing it is the ops.
  host.emitter.enclose = (ops) => {
    windows.claims.clear();
    if (!windows.opening.length && !windows.closes.length) return ops;
    const opens: Op[] = windows.opening.map((instance) => {
      if (!instance.opened)
        throw new Error(
          "Dekto internal invariant: a window root was named but not opened",
        );
      return {
        op: "open_window",
        root: nativeId(instance.container),
        window: instance.opened,
      };
    });
    const batch = opens.concat(ops, windows.closes);
    // Native orders each window it opens to the front, so the last one becomes key; native
    // counts it key from its open too and posts no `window_key` for it. The hooks follow
    // at once, after the commit.
    for (const instance of windows.opening)
      promote(windows, instance.container);
    if (windows.opening.length) queueMicrotask(notifyKey);
    windows.opening = [];
    windows.closes = [];
    return batch;
  };
  current = windows;
  return windows;
}

/** A size prop as the wire takes it, or a RangeError naming it. */
function extent(name: string, value: unknown): number {
  if (typeof value !== "number" || !(value > 0) || value > MAX_LAYOUT_POINTS)
    throw new RangeError(
      `Window ${name} must be a number above 0 and at most ${MAX_LAYOUT_POINTS} points`,
    );
  return value;
}

/** A minimum size prop: absent (null too) or at most the opening size on its axis. */
function minimum(name: string, value: unknown, size: number) {
  if (value === undefined || value === null) return undefined;
  const points = extent(name, value);
  if (points > size)
    throw new RangeError(`Window ${name} is above the size it opens with`);
  return points;
}

/** The `open_window` spec `props` declare; throws what native would refuse. */
function windowSpec(props: WindowProps): WindowSpec {
  const width = extent("width", props.width);
  const height = extent("height", props.height);
  const minWidth = minimum("minWidth", props.minWidth, width);
  const minHeight = minimum("minHeight", props.minHeight, height);
  const resizable = props.resizable ?? true;
  if (typeof resizable !== "boolean")
    throw new TypeError("resizable must be a boolean");
  const close = props.onRequestClose ?? undefined;
  if (close !== undefined && typeof close !== "function")
    throw new TypeError("onRequestClose must be a function");
  const titlebar = props.titlebar ?? "standard";
  const spec: WindowSpec = { width, height };
  if (minWidth !== undefined) spec.min_width = minWidth;
  if (minHeight !== undefined) spec.min_height = minHeight;
  if (!resizable) spec.resizable = false;
  if (!close) spec.closable = false;
  if (titlebar !== "standard") {
    if (typeof titlebar !== "object" || titlebar.transparent !== true)
      throw unknownValue("titlebar", titlebar);
    const bar = titlebar.height ?? DEFAULT_TRANSPARENT_TITLEBAR;
    if (
      typeof bar !== "number" ||
      !(bar >= MIN_TRANSPARENT_TITLEBAR && bar <= MAX_TRANSPARENT_TITLEBAR)
    )
      throw new RangeError(
        `Window titlebar height must be ${MIN_TRANSPARENT_TITLEBAR} to ${MAX_TRANSPARENT_TITLEBAR} points`,
      );
    spec.titlebar = { transparent: { height: bar } };
  }
  return spec;
}

/** Declares the `<Window>`'s title on its own root, as `useWindowTitle` there would. */
function WindowTitle(props: { title: string; edited?: boolean }): null {
  useWindowTitle(
    props.title,
    props.edited === undefined ? {} : { edited: props.edited },
  );
  return null;
}

/**
 * Opens a native window while it is mounted and renders `children` into it, inside the
 * app's one React root: state, context and stores reach it as they reach any child.
 * Opening it and filling it is one commit, as closing it and emptying it is. The window
 * has its own Modal, Sheet, Popover and Menu layers and its own title; `useMenuBar`
 * inside it declares the app's one menu bar. The size props, `resizable`, `titlebar` and
 * whether `onRequestClose` is set are read when it opens. At render it throws a
 * RangeError for a size, minimum or titlebar height native refuses, for a window beyond
 * the 15 an app may have open besides the main one (closing one in the same commit does
 * not make room: a batch opens before it closes), and once the session has opened 65,535
 * windows; a TypeError for a `resizable` or `edited` that is not a boolean, a `titlebar`
 * of another shape, or an `onRequestClose` that is not a function.
 */
export function Window(props: WindowProps): ReactNode {
  const host = windowHost();
  const parent = useContext(WindowDeclarationsContext);
  if (!host || !parent)
    throw new Error("Window must be rendered inside a Dekto createRoot tree");
  const windows = sessionWindows(host);
  const spec = windowSpec(props);
  const [instance] = useState((): Instance => {
    const container: RootNode = {
      type: "Root",
      id: null,
      first: null,
      last: null,
      // The commit that first names the root (a child's append, a declaration, or the
      // open itself) gives it the next ID; IDs increase in the order commits name them.
      identify() {
        windows.opening.push(instance);
        return windows.next++;
      },
    };
    const own = createWindowDeclarations(container, host.allocateMenuToken);
    const bar = spec.titlebar;
    // Fixed at open, like the spec they come from.
    const environment: WindowEnvironment = {
      container,
      width: spec.width,
      height: spec.height,
      titlebar:
        bar === undefined || bar === "standard"
          ? { style: "standard", height: 0, leading: 0 }
          : {
              style: "transparent",
              height: bar.transparent.height,
              leading: 0,
            },
      store: (select, report) => createWindowStore(environment, select, report),
    };
    const instance: Instance = {
      container,
      // The menu bar and status items are the app's: declared in a window, they go to
      // the main root.
      declarations: {
        ...own,
        menu: parent.menu,
        extend: parent.extend,
        route: (event) =>
          event.kind === "request_close"
            ? (instance.props.onRequestClose ?? undefined)
            : event.kind === "window_key"
              ? becameKey(windows, container)
              : undefined,
      },
      portal: (children) => host.portal(children, container),
      environment,
      props,
      opened: null,
      warned: false,
    };
    return instance;
  });
  if (!instance.opened && !windows.claims.has(instance)) {
    const opening = windows.claims.size + 1;
    if (windows.open + opening >= MAX_WINDOWS)
      throw new RangeError(
        `Dekto opens at most ${MAX_WINDOWS - 1} windows besides the main one`,
      );
    if (windows.next + opening - 1 > MAX_WINDOW_ROOT)
      throw new RangeError("Window identity space exhausted; restart runtime");
    if (!windows.claims.size)
      queueMicrotask(() => {
        windows.claims.clear();
      });
    windows.claims.add(instance);
  }
  // Declared before the open below, so the open reads this commit's spec.
  useInsertionEffect(() => {
    instance.props = props;
    if (!instance.opened) {
      instance.opened = spec;
      return;
    }
    if (
      process.env.NODE_ENV !== "production" &&
      !instance.warned &&
      JSON.stringify(spec) !== JSON.stringify(instance.opened)
    ) {
      instance.warned = true;
      console.warn(
        "Window: width, height, minWidth, minHeight, resizable, titlebar and whether onRequestClose is set are read when the window opens; this change is ignored",
      );
    }
  });
  useInsertionEffect(() => {
    // Its children were appended first, and that named the root; a window with no
    // children is named here.
    const root = nativeId(instance.container);
    windows.open++;
    host.declarations.set(root, instance.declarations);
    openWindowEnvironment(root);
    if (
      process.env.NODE_ENV !== "production" &&
      instance.opened?.closable === false
    )
      console.warn(
        "Window: without onRequestClose its close button is disabled and Cmd-W does nothing in it",
      );
    return () => {
      // Before React removes its children: the root takes no more declarations, and
      // its close goes after their removal, last in the batch.
      windows.open--;
      host.declarations.delete(root);
      closeWindowEnvironment(root);
      // When the key window closes, the one key before it is key again, as native makes
      // it; native posts `window_key` if another becomes key instead.
      const { recent } = windows;
      const index = recent.indexOf(instance.container);
      if (index >= 0) {
        recent.splice(index, 1);
        if (index === recent.length) queueMicrotask(notifyKey);
      }
      windows.closes.push({ op: "close_window", root });
    };
  }, [instance, host, windows]);
  return host.portal(
    createElement(
      WindowContext.Provider,
      { value: instance.environment },
      createElement(
        WindowDeclarationsContext.Provider,
        { value: instance.declarations },
        createElement(
          RootPortalContext.Provider,
          { value: instance.portal },
          createElement(WindowTitle, {
            title: props.title,
            ...(props.edited === undefined ? {} : { edited: props.edited }),
          }),
          props.children,
        ),
      ),
    ),
    instance.container,
  );
}

function subscribeKey(listener: () => void): () => void {
  keyListeners.add(listener);
  return () => {
    keyListeners.delete(listener);
  };
}

/**
 * True while the window the calling component renders in (its `<Window>`, or the main
 * window outside any) is the one of the app's windows that last became key. The main
 * window is key until another opens; a window is key from the render that opens it,
 * because native makes it key, and after that whenever native reports it became key.
 * When the key window closes, the window key before it is key again until native
 * reports otherwise. Activating another app changes nothing. Rerenders only when the
 * answer changes.
 */
export function useIsKeyWindow(): boolean {
  const container = useContext(WindowContext)?.container ?? null;
  const isKey = () =>
    container?.id === null ||
    (current ? current.recent.at(-1) === container : container === null);
  return useSyncExternalStore(subscribeKey, isKey, isKey);
}
