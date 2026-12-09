import {
  createContext,
  createElement,
  type ReactNode,
  useContext,
  useInsertionEffect,
  useState,
} from "react";
import { unknownValue } from "./accessibility.js";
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

/**
 * The root container of the `<Window>` a component renders in, or null in the main
 * window. Per-window hooks read it.
 */
export const WindowContext = /* @__PURE__ */ createContext<RootNode | null>(
  null,
);

type Host = NonNullable<ReturnType<typeof windowHost>>;
type Declarations = ReturnType<typeof createWindowDeclarations>;

/** One mounted `<Window>`; made at its first render, kept while it is mounted. */
interface Instance {
  readonly container: RootNode;
  readonly declarations: Declarations;
  readonly portal: RootPortal;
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
}

let current: Windows | undefined;

function sessionWindows(host: Host): Windows {
  if (current?.host === host) return current;
  const windows: Windows = {
    host,
    next: Math.max(...globalThis.__dekto.startup.roots) + 1,
    open: 0,
    claims: new Set(),
    opening: [],
    closes: [],
  };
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
    const instance: Instance = {
      container,
      // The menu bar is the app's: a menu declared in a window goes to the main root.
      declarations: {
        ...own,
        menu: parent.menu,
        route: (event) =>
          event.kind === "request_close"
            ? (instance.props.onRequestClose ?? undefined)
            : undefined,
      },
      portal: (children) => host.portal(children, container),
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
      windows.closes.push({ op: "close_window", root });
    };
  }, [instance, host, windows]);
  return host.portal(
    createElement(
      WindowContext.Provider,
      { value: instance.container },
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
