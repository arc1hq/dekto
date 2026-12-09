import { createContext, useContext, useInsertionEffect, useState } from "react";
import { unknownValue } from "./accessibility.js";
import {
  MAX_MENU_LABEL_BYTES,
  MAX_MENU_SHORTCUTS,
  MAX_TOTAL_MENU_LABEL_BYTES,
  MAX_WINDOW_TITLE_BYTES,
  type MenuBar,
  type MenuItem,
  type MenuModifier,
  type MenuRole,
  type MenuShortcut,
  type Event as NativeEvent,
  type Op,
  type WindowDeclaration,
} from "./protocol.js";
import { nativeId, type RootNode } from "./shadow-tree.js";
import { cutText, utf8Length, wellFormed } from "./wire-text.js";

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

/**
 * Root-local commit storage; hooks only publish through insertion effects. The ops
 * name `container`'s ID, which a `<Window>` root gets at the commit that first names it.
 */
export function createWindowDeclarations(
  container: RootNode,
  allocate: () => number,
) {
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
    /** The handler an event posted on this root asks for: a menu item's `onSelect`. */
    route: (event: NativeEvent): (() => void) | undefined =>
      event.kind === "menu_select" ? handlers.get(event.item) : undefined,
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
              throw new Error("Dekto internal invariant: empty menu traversal");
            if ("items" in item) pending.push(...item.items);
            else if ("item" in item) {
              // The canonical item index preserves handler order through the walk.
              const index = item.item;
              item.item = allocate();
              menu.tokens[index] = item.item;
            }
          }
        }
        ops.push({ op: "menu_bar", root: nativeId(container), menu: value });
      }
      handlers = new Map();
      active?.handlers.forEach((handler, index) => {
        const token = menu.tokens[index];
        if (token === undefined)
          throw new Error("Dekto internal invariant: missing menu token");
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
        ops.push({ op: "window", root: nativeId(container), ...title });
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
  if (!context) throw new Error("Window hooks require a Dekto root");
  return context;
}

/**
 * App text as native takes it in a title or menu label: each control character
 * (C0, DEL, C1) becomes a space, a lone surrogate U+FFFD, and the text is cut on a
 * code point to `limit` UTF-8 bytes. Anything else is converted with `String`.
 */
function declaredText(value: unknown, limit: number): string {
  // biome-ignore lint/suspicious/noControlCharactersInRegex: these are the characters native refuses.
  const spaced = String(value).replace(/[\0-\x1f\x7f-\x9f]/g, " ");
  return cutText(wellFormed(spaced), limit);
}

/** Every menu role native decodes, as own keys, so a lookup costs one hash. */
const MENU_ROLES: Record<MenuRole, true> = {
  about: true,
  hide: true,
  hideOthers: true,
  showAll: true,
  quit: true,
  undo: true,
  redo: true,
  cut: true,
  copy: true,
  paste: true,
  selectAll: true,
  minimize: true,
  zoom: true,
  close: true,
  services: true,
};

/**
 * The canonical bindings native keeps for itself (dekto-core `MenuBar::validate`):
 * cmd with q, h, m, w, z, x, c, v or a, cmd+alt+h and cmd+shift+z.
 */
const RESERVED = /^cmd\+(?:[qhmwzxcva]|alt\+h|shift\+z)$/;

// Native's closed key set (dekto-core `MenuShortcut::is_valid`): printable keys and
// space need cmd or ctrl, the others do not. fixtures/protocol/menu-shortcuts.json
// pins both key sets and RESERVED against native.
const COMMAND_KEY = /^(?:[a-z\d\-=[\]\\;',./`]|space)$/;
const OTHER_KEY =
  /^(?:f(?:[1-9]|1\d|20)|up|down|left|right|home|end|pageup|pagedown|escape|backspace|delete)$/;
const MODIFIERS: MenuModifier[] = ["cmd", "ctrl", "alt", "shift"];

/**
 * Internal: parses an app shortcut into native's canonical form and records it in
 * `used`, or throws a TypeError naming it for anything native refuses: malformed
 * modifiers, an unknown key, a printable key or space without cmd or ctrl, a
 * reserved binding, one already in `used`, or more than MAX_MENU_SHORTCUTS in all.
 */
export function menuShortcut(text: string, used: Set<string>): MenuShortcut {
  const fail = (reason: string) =>
    new TypeError(`Menu shortcut "${text}" ${reason}`);
  if (used.size === MAX_MENU_SHORTCUTS)
    throw new TypeError(`Menu has more than ${MAX_MENU_SHORTCUTS} shortcuts`);
  const parts = text.toLowerCase().split("+");
  const key = parts.pop() ?? "";
  if (
    parts.some((part) => !MODIFIERS.some((mod) => mod === part)) ||
    new Set(parts).size !== parts.length
  )
    throw fail("has invalid modifiers");
  const mods = MODIFIERS.filter((mod) => parts.includes(mod));
  const command = COMMAND_KEY.test(key);
  if (!command && !OTHER_KEY.test(key)) throw fail("has an unknown key");
  if (command && !mods.includes("cmd") && !mods.includes("ctrl"))
    throw fail("needs cmd or ctrl");
  const canonical = [...mods, key].join("+");
  if (RESERVED.test(canonical)) throw fail("is reserved by the system");
  if (used.has(canonical)) throw fail("is used twice");
  used.add(canonical);
  return { key, mods };
}

/**
 * Declares the window's menu; the most recently mounted owner wins until unmount.
 * Labels are repaired as `declaredText` says, and an empty one becomes a space. A
 * shortcut native refuses, or labels over 64 KiB in all, throw here at render, as do
 * the values only untyped code can pass: an unknown role or standard menu, and a
 * `checked` or `disabled` that is neither a boolean nor absent (null is absent).
 */
export function useMenuBar(spec: MenuBarSpec): void {
  const context = useDeclarations();
  const handlers: (() => void)[] = [];
  const shortcuts = new Set<string>();
  let count = 0;
  let bytes = 0;
  function label(value: unknown): string {
    const text = declaredText(value, MAX_MENU_LABEL_BYTES) || " ";
    bytes += utf8Length(text);
    return text;
  }
  function items(source: readonly MenuBarItem[], depth: number): MenuItem[] {
    if (depth > 4) throw new TypeError("Menu nesting exceeds four levels");
    return source.map((entry) => {
      if (++count > 1000) throw new TypeError("Menu exceeds 1000 items");
      if ("role" in entry) {
        if (!Object.hasOwn(MENU_ROLES, entry.role))
          throw unknownValue("menu item role", entry.role);
        return { role: entry.role };
      }
      if ("type" in entry) return { separator: true };
      if ("items" in entry)
        return {
          label: label(entry.label),
          items: items(entry.items, depth + 1),
        };
      const checked = entry.checked ?? false;
      const disabled = entry.disabled ?? false;
      if (typeof checked !== "boolean")
        throw new TypeError("checked must be a boolean");
      if (typeof disabled !== "boolean")
        throw new TypeError("disabled must be a boolean");
      const item = handlers.length;
      handlers.push(entry.onSelect);
      return {
        item,
        label: label(entry.label),
        checked,
        disabled,
        ...(entry.shortcut === undefined
          ? {}
          : { shortcut: menuShortcut(entry.shortcut, shortcuts) }),
      };
    });
  }
  if ((spec.menus?.length ?? 0) > 16)
    throw new TypeError("Menu exceeds 16 top-level menus");
  const value: MenuBar = {
    app_items: items(spec.appItems ?? [], 1),
    menus: (spec.menus ?? []).map((entry) => {
      if (typeof entry !== "string")
        return { label: label(entry.label), items: items(entry.items, 1) };
      if (entry !== "edit" && entry !== "window")
        throw unknownValue("standard menu", entry);
      return { standard: entry };
    }),
  };
  if (bytes > MAX_TOTAL_MENU_LABEL_BYTES)
    throw new TypeError(
      `Menu labels total ${bytes} UTF-8 bytes; native takes ${MAX_TOTAL_MENU_LABEL_BYTES}`,
    );
  useDeclaration(context.menu, { value, handlers });
}

/**
 * Declares a title and edited dot; final unmount restores the native launch title.
 * The title is repaired as `declaredText` says, to at most MAX_WINDOW_TITLE_BYTES.
 * `edited` defaults to false (null too); any other non-boolean throws a TypeError here.
 */
export function useWindowTitle(
  title: string,
  options: { edited?: boolean } = {},
): void {
  const edited = options.edited ?? false;
  if (typeof edited !== "boolean")
    throw new TypeError("edited must be a boolean");
  useDeclaration(useDeclarations().title, {
    value: { title: declaredText(title, MAX_WINDOW_TITLE_BYTES), edited },
    handlers: [],
  });
}
