import { createContext, useContext, useInsertionEffect, useState } from "react";
import type {
  MenuBar,
  MenuItem,
  MenuModifier,
  MenuRole,
  Op,
  WindowDeclaration,
} from "./protocol.js";

/** A custom command, native role, separator, or nested menu. IDs are application metadata. */
export type MenuBarItem =
  | {
      id?: string;
      label: string;
      shortcut?: string;
      checked?: boolean;
      disabled?: boolean;
      onSelect: () => void;
    }
  | { role: MenuRole }
  | { type: "separator" }
  | { label: string; items: readonly MenuBarItem[] };

/** The native App menu is implicit; standard menus can be positioned explicitly. */
export interface MenuBarSpec {
  appItems?: readonly MenuBarItem[];
  menus?: readonly (
    | "edit"
    | "window"
    | { label: string; items: readonly MenuBarItem[] }
  )[];
}

interface Declaration<T> {
  value: T;
  handlers: (() => void)[];
}

interface Owners<T> {
  entries: Map<object, Declaration<T>>;
  sent: string;
  tokens: number[];
  warned: boolean;
}

function owners<T>(sent: string): Owners<T> {
  return { entries: new Map(), sent, tokens: [], warned: false };
}

/** Root-local commit storage; hooks only publish through insertion effects. */
export function createWindowDeclarations(root: number, allocate: () => number) {
  const menu = owners<MenuBar>("null");
  const window = owners<WindowDeclaration>("");
  let handlers = new Map<number, () => void>();
  let dirty = false;
  function binding<T>(stack: Owners<T>, name: string) {
    return {
      set(owner: object, declaration: Declaration<T>) {
        stack.entries.set(owner, declaration);
        dirty = true;
      },
      remove(owner: object) {
        stack.entries.delete(owner);
        dirty = true;
      },
      warn() {
        if (process.env.NODE_ENV !== "production") {
          const multiple = stack.entries.size > 1;
          if (multiple && !stack.warned)
            console.warn(
              `${name}: multiple mounted owners; the most recently mounted wins`,
            );
          stack.warned = multiple;
        }
      },
    };
  }
  const menuBinding = binding(menu, "useMenuBar");
  const titleBinding = binding(window, "useWindowTitle");
  function latest<T>(stack: Owners<T>): Declaration<T> | undefined {
    let result: Declaration<T> | undefined;
    for (const declaration of stack.entries.values()) result = declaration;
    return result;
  }
  return {
    menu: menuBinding,
    title: titleBinding,
    handler: (token: number) => handlers.get(token),
    flush(ops: Op[]) {
      if (!dirty) return;
      dirty = false;
      menuBinding.warn();
      titleBinding.warn();
      const active = latest(menu);
      const canonical = JSON.stringify(active?.value ?? null);
      if (canonical !== menu.sent) {
        menu.sent = canonical;
        menu.tokens = [];
        const value: MenuBar | null = active ? JSON.parse(canonical) : null;
        if (value) {
          const pending = [
            ...value.app_items,
            ...value.menus.flatMap((entry) =>
              "items" in entry ? entry.items : [],
            ),
          ];
          while (pending.length) {
            const item = pending.pop();
            if (!item)
              throw new Error("Tansy internal invariant: empty menu traversal");
            if ("items" in item) pending.push(...item.items);
            else if ("item" in item) {
              // The canonical item index preserves handler order through the walk.
              const index = item.item;
              item.item = allocate();
              menu.tokens[index] = item.item;
            }
          }
        }
        ops.push({ op: "menu_bar", root, menu: value });
      }
      handlers = new Map();
      active?.handlers.forEach((handler, index) => {
        const token = menu.tokens[index];
        if (token === undefined)
          throw new Error("Tansy internal invariant: missing menu token");
        handlers.set(token, handler);
      });
      const title = latest(window)?.value ?? {
        title: null,
        edited: false,
      };
      // Preserve the launch title until an owner has actually declared a title.
      if (window.sent === "" && window.entries.size === 0) return;
      const titleCanonical = JSON.stringify(title);
      if (titleCanonical !== window.sent) {
        window.sent = titleCanonical;
        ops.push({ op: "window", root, ...title });
      }
    },
  };
}

type Declarations = ReturnType<typeof createWindowDeclarations>;

/** Provided by the renderer without adding a host node. */
export const WindowDeclarationsContext = createContext<Declarations | null>(
  null,
);

function useDeclaration<T>(
  binding: {
    set(owner: object, declaration: Declaration<T>): void;
    remove(owner: object): void;
  },
  declaration: Declaration<T>,
): void {
  const [owner] = useState(() => ({}));
  // No render-phase mutation: abandoned renders cannot publish handlers or owners.
  useInsertionEffect(() => () => binding.remove(owner), [binding, owner]);
  useInsertionEffect(() => {
    binding.set(owner, declaration);
  });
}

function useDeclarations(): Declarations {
  const context = useContext(WindowDeclarationsContext);
  if (!context) throw new Error("Window hooks require a Tansy root");
  return context;
}

/** Declares the window's menu; the most recently mounted owner wins until unmount. */
export function useMenuBar(spec: MenuBarSpec): void {
  const context = useDeclarations();
  const handlers: (() => void)[] = [];
  let count = 0;
  function items(source: readonly MenuBarItem[], depth: number): MenuItem[] {
    if (depth > 4) throw new TypeError("Menu nesting exceeds four levels");
    return source.map((entry) => {
      if (++count > 1000) throw new TypeError("Menu exceeds 1000 items");
      if ("role" in entry) return { role: entry.role };
      if ("type" in entry) return { separator: true };
      if ("items" in entry)
        return { label: entry.label, items: items(entry.items, depth + 1) };
      const item = handlers.length;
      handlers.push(entry.onSelect);
      let shortcut: { key: string; mods: MenuModifier[] } | undefined;
      if (entry.shortcut !== undefined) {
        const parts = entry.shortcut.toLowerCase().split("+");
        const key = parts.pop() ?? "";
        const order: MenuModifier[] = ["cmd", "ctrl", "alt", "shift"];
        if (
          parts.some((part) => !order.some((mod) => mod === part)) ||
          new Set(parts).size !== parts.length
        )
          throw new TypeError("Invalid menu shortcut modifiers");
        shortcut = { key, mods: order.filter((mod) => parts.includes(mod)) };
      }
      return {
        item,
        label: entry.label,
        checked: entry.checked ?? false,
        disabled: entry.disabled ?? false,
        ...(shortcut ? { shortcut } : {}),
      };
    });
  }
  if ((spec.menus?.length ?? 0) > 16)
    throw new TypeError("Menu exceeds 16 top-level menus");
  const value: MenuBar = {
    app_items: items(spec.appItems ?? [], 1),
    menus: (spec.menus ?? []).map((entry) =>
      typeof entry === "string"
        ? { standard: entry }
        : { label: entry.label, items: items(entry.items, 1) },
    ),
  };
  useDeclaration(context.menu, { value, handlers });
}

/** Declares a title and edited dot; final unmount restores the native launch title. */
export function useWindowTitle(
  title: string,
  options: { edited?: boolean } = {},
): void {
  useDeclaration(useDeclarations().title, {
    value: { title, edited: options.edited ?? false },
    handlers: [],
  });
}
