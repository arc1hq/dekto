import { createContext, useContext, useInsertionEffect, useState } from "react";
import { unknownValue } from "./accessibility.js";
import {
  MAX_MENU_LABEL_BYTES,
  MAX_MENU_SHORTCUTS,
  MAX_TOTAL_MENU_LABEL_BYTES,
  MAX_WINDOW_TITLE_BYTES,
  type MenuBar,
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

export interface Declaration<T> {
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
 * What a module adds to a root's declarations through `extend`: `<StatusItem>`'s. An app
 * that never imports the module ships none of it.
 */
export interface DeclarationExtension {
  /** Called at every commit, before the root's own declarations; pushes `root`'s ops. */
  flush(ops: Op[], root: RootNode): void;
  /** The handler of menu token `item`, if the extension declared it. */
  route(item: number): (() => void) | undefined;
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
  let extension: DeclarationExtension | undefined;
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
    /**
     * Installs the root's one extension, replacing any earlier one. A `<Window>` forwards
     * its parent's, as it forwards `menu`: the declarations are the app's.
     */
    extend(next: DeclarationExtension) {
      extension = next;
    },
    /** The handler an event posted on this root asks for: a menu item's `onSelect`. */
    route: (event: NativeEvent): (() => void) | undefined =>
      event.kind === "menu_select"
        ? (handlers.get(event.item) ?? extension?.route(event.item))
        : undefined,
    flush(ops: Op[]) {
      extension?.flush(ops, container);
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
 * Internal: app text as native takes it in a title or menu label: each control character
 * (C0, DEL, C1) becomes a space, a lone surrogate U+FFFD, and the text is cut on a
 * code point to `limit` UTF-8 bytes. Anything else is converted with `String`.
 */
export function declaredText(value: unknown, limit: number): string {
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
 * Internal: a command's `checked`, `disabled` or other flag. Absent (null too) is
 * false; any other non-boolean throws a TypeError naming it.
 */
export function menuFlag(value: unknown, name: string): boolean {
  const flag = value ?? false;
  if (typeof flag !== "boolean")
    throw new TypeError(`${name} must be a boolean`);
  return flag;
}

/** A menu entry as an app declares it, with `Command` the app's command shape. */
type MenuSource<Command, Role> =
  | Command
  | { role: Role }
  | { type: "separator" }
  | { label: string; items: readonly MenuSource<Command, Role>[] };

/** A menu entry as native takes it, with `Entry` native's command shape. */
type MenuEntry<Entry, Role> =
  | Entry
  | { role: Role }
  | { separator: true }
  | { label: string; items: MenuEntry<Entry, Role>[] };

/** The keys every app command has; the others are its own. */
interface MenuCommand {
  label: string;
  onSelect: () => void;
  role?: never;
  type?: never;
  items?: never;
}

/**
 * Internal: walks an app's menu entries into the ones native takes, for the menu bar and
 * status menus. `items` throws a TypeError for nesting deeper than four levels, for more
 * than `limit` entries over all its calls, and for a role `roles` lacks. A command's
 * `onSelect` becomes handler `item` (its index in `handlers`), and `command` maps the
 * command's own keys, throwing for any native refuses. Labels are repaired as
 * `declaredText` says, an empty one becomes a space, and `bytes` sums their UTF-8 bytes.
 */
export function menuWalk<
  Command extends MenuCommand,
  Role extends string,
  Extra,
>(
  roles: Readonly<Record<Role, true>>,
  limit: number,
  command: (entry: Command) => Extra,
) {
  const handlers: (() => void)[] = [];
  const walk = {
    handlers,
    count: 0,
    bytes: 0,
    label(value: unknown): string {
      const text = declaredText(value, MAX_MENU_LABEL_BYTES) || " ";
      walk.bytes += utf8Length(text);
      return text;
    },
    items(
      source: readonly MenuSource<Command, Role>[],
      depth: number,
    ): MenuEntry<{ item: number; label: string } & Extra, Role>[] {
      if (depth > 4) throw new TypeError("Menu nesting exceeds four levels");
      return source.map((entry) => {
        if (++walk.count > limit)
          throw new TypeError(`Menu exceeds ${limit} items`);
        if ("role" in entry) {
          if (!Object.hasOwn(roles, entry.role))
            throw unknownValue("menu item role", entry.role);
          return { role: entry.role };
        }
        if ("type" in entry) return { separator: true };
        if ("items" in entry)
          return {
            label: walk.label(entry.label),
            items: walk.items(entry.items, depth + 1),
          };
        const extra = command(entry);
        const item = walk.handlers.length;
        walk.handlers.push(entry.onSelect);
        return { item, label: walk.label(entry.label), ...extra };
      });
    },
  };
  return walk;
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
  const shortcuts = new Set<string>();
  const walk = menuWalk(
    MENU_ROLES,
    1000,
    (entry: Extract<MenuBarItem, { onSelect: unknown }>) => ({
      checked: menuFlag(entry.checked, "checked"),
      disabled: menuFlag(entry.disabled, "disabled"),
      ...(entry.shortcut === undefined
        ? {}
        : { shortcut: menuShortcut(entry.shortcut, shortcuts) }),
    }),
  );
  if ((spec.menus?.length ?? 0) > 16)
    throw new TypeError("Menu exceeds 16 top-level menus");
  const value: MenuBar = {
    app_items: walk.items(spec.appItems ?? [], 1),
    menus: (spec.menus ?? []).map((entry) => {
      if (typeof entry !== "string")
        return {
          label: walk.label(entry.label),
          items: walk.items(entry.items, 1),
        };
      if (entry !== "edit" && entry !== "window")
        throw unknownValue("standard menu", entry);
      return { standard: entry };
    }),
  };
  if (walk.bytes > MAX_TOTAL_MENU_LABEL_BYTES)
    throw new TypeError(
      `Menu labels total ${walk.bytes} UTF-8 bytes; native takes ${MAX_TOTAL_MENU_LABEL_BYTES}`,
    );
  useDeclaration(context.menu, { value, handlers: walk.handlers });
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
