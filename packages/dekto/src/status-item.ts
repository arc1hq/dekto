import { useContext, useInsertionEffect, useState } from "react";
import { unknownValue } from "./accessibility.js";
import {
  type DeclarationExtension,
  declaredText,
  menuFlag,
  menuWalk,
  WindowDeclarationsContext,
} from "./menu-bar.js";
import {
  MAX_STATUS_ICON_PATH_BYTES,
  MAX_STATUS_ITEMS,
  MAX_STATUS_MENU_ITEMS,
  MAX_STATUS_SYMBOL_BYTES,
  MAX_STATUS_TEXT_BYTES,
  MAX_STATUS_TITLE_BYTES,
  MAX_TOTAL_STATUS_LABEL_BYTES,
  type Op,
  type StatusIconDeclaration,
  type StatusItemDeclaration,
  type StatusMenuEntry,
  type StatusRole,
} from "./protocol.js";
import { windowHost } from "./renderer.js";
import { nativeId, type RootNode } from "./shadow-tree.js";
import { utf8Length } from "./wire-text.js";

/** A menu entry of a status item. IDs are application metadata, as in `useMenuBar`. */
export type StatusMenuItem =
  | {
      id?: string;
      label: string;
      checked?: boolean;
      disabled?: boolean;
      /** Brings the app to the front before `onSelect` runs, for a command that opens a window. */
      activates?: boolean;
      onSelect: () => void;
    }
  | { role: StatusMenuRole }
  | { type: "separator" }
  | { label: string; items: readonly StatusMenuItem[] };

/** `"open"` activates the app and shows its main window; `"quit"` quits it. */
export type StatusMenuRole = StatusRole;

/**
 * An SF Symbols name, such as `"cloud.fill"`, or a PNG path in the app's assets. A PNG is
 * drawn in the menu bar's own ink unless `template` is false, which keeps its colours.
 */
export type StatusItemIcon =
  | { symbol: string }
  | { bundle: string; template?: boolean };

export interface StatusItemProps {
  icon?: StatusItemIcon;
  /** Short text beside the icon, or alone; repaired and cut to 64 UTF-8 bytes. */
  title?: string;
  /** The text shown on hover; repaired and cut to 256 UTF-8 bytes. */
  tooltip?: string;
  /**
   * What VoiceOver reads. Without it, VoiceOver reads what macOS makes of the item, such
   * as its title.
   */
  accessibilityLabel?: string;
  /** The menu a click opens; without one the item is an indicator. */
  menu?: readonly StatusMenuItem[];
}

/** One mounted `StatusItem`: what it last sent, made at its first render. */
interface Owner {
  /** Its menu as last flushed, with handler indices for tokens; "" without a menu. */
  menu: string;
  /** The token of each handler index of `menu`. */
  tokens: number[];
  /** Development only: ignored children were reported. */
  warned: boolean;
}

/** One `StatusItem`'s committed declaration. */
interface Declared {
  /** The item without its menu. */
  readonly chrome: StatusItemDeclaration;
  /** Its menu with handler indices for tokens, or undefined without one. */
  readonly menu: StatusMenuEntry[] | undefined;
  readonly handlers: (() => void)[];
  /** Its menu entries over every level, and their label bytes. */
  readonly count: number;
  readonly bytes: number;
}

/** The status items of one root's declarations (the app's), in mount order. */
interface Registry extends DeclarationExtension {
  readonly entries: Map<Owner, Declared>;
  /**
   * Each item's latest declaration rendered since the last commit, in this task, mounting
   * or not: a render that never commits leaves it until the next commit or the end of the
   * task. It stands in for the item's committed one when render counts the app's items.
   */
  readonly rendered: Map<Owner, Declared>;
  dirty: boolean;
}

/** Each root's registry, by the root's `extend`, which its `<Window>`s share. */
const registries = new WeakMap<object, Registry>();

function createRegistry(allocate: () => number): Registry {
  let sent = "[]";
  let handlers = new Map<number, () => void>();
  const registry: Registry = {
    entries: new Map(),
    rendered: new Map(),
    dirty: false,
    route: (item) => handlers.get(item),
    flush(ops: Op[], root: RootNode) {
      registry.rendered.clear();
      if (!registry.dirty) return;
      registry.dirty = false;
      handlers = new Map();
      const items: StatusItemDeclaration[] = [];
      for (const [owner, declared] of registry.entries) {
        const item = { ...declared.chrome };
        const canonical = declared.menu ? JSON.stringify(declared.menu) : "";
        // Only a changed menu gets fresh tokens: native keeps an equal menu as it is.
        if (canonical !== owner.menu) {
          owner.menu = canonical;
          owner.tokens = declared.handlers.map(() => allocate());
        }
        if (canonical) {
          const menu: StatusMenuEntry[] = JSON.parse(canonical);
          const pending = [...menu];
          for (let entry = pending.pop(); entry; entry = pending.pop())
            if ("items" in entry) pending.push(...entry.items);
            else if ("item" in entry) {
              const token = owner.tokens[entry.item];
              const handler = declared.handlers[entry.item];
              if (token === undefined || !handler)
                throw new Error(
                  "Dekto internal invariant: missing status menu token",
                );
              handlers.set(token, handler);
              entry.item = token;
            }
          item.menu = menu;
        }
        items.push(item);
      }
      const canonical = JSON.stringify(items);
      if (canonical !== sent) {
        sent = canonical;
        ops.push({ op: "status_items", root: nativeId(root), items });
      }
    },
  };
  return registry;
}

/** Text native takes for a title, tooltip or label: absent when null, undefined or empty. */
function statusText(value: unknown, limit: number) {
  return value === undefined || value === null
    ? undefined
    : declaredText(value, limit) || undefined;
}

// The SF Symbols names' character set, as dekto-core's `valid_symbol` checks it.
const SYMBOL = /^[a-z\d]+(?:\.[a-z\d]+)*$/;

/** The icon native takes, or a TypeError for one it refuses. Null is absent. */
function statusIcon(icon: unknown): StatusIconDeclaration | undefined {
  if (icon === undefined || icon === null) return undefined;
  if (typeof icon !== "object") throw unknownValue("status item icon", icon);
  if ("symbol" in icon) {
    const { symbol } = icon;
    if (
      typeof symbol !== "string" ||
      symbol.length > MAX_STATUS_SYMBOL_BYTES ||
      !SYMBOL.test(symbol)
    )
      throw unknownValue("SF Symbols name", symbol);
    return { symbol };
  }
  if (!("bundle" in icon)) throw unknownValue("status item icon", icon);
  const { bundle } = icon;
  // A repaired path would name another file, so a path native refuses throws.
  if (
    typeof bundle !== "string" ||
    !bundle ||
    utf8Length(bundle) > MAX_STATUS_ICON_PATH_BYTES ||
    !bundle.isWellFormed() ||
    // biome-ignore lint/suspicious/noControlCharactersInRegex: these are the characters native refuses.
    /[\0-\x1f\x7f-\x9f]/.test(bundle)
  )
    throw new TypeError(
      `Status item icon path must be 1 to ${MAX_STATUS_ICON_PATH_BYTES} UTF-8 bytes without control characters`,
    );
  const template =
    "template" in icon ? menuFlag(icon.template ?? true, "template") : true;
  return template ? { bundle } : { bundle, template: false };
}

/** Every status menu role native decodes, as own keys. */
const STATUS_ROLES: Record<StatusRole, true> = { open: true, quit: true };

/** `props` as native takes them, or the error native's refusal would be. */
function declare(props: StatusItemProps): Declared {
  const icon = statusIcon(props.icon);
  const title = statusText(props.title, MAX_STATUS_TITLE_BYTES);
  const tooltip = statusText(props.tooltip, MAX_STATUS_TEXT_BYTES);
  const label = statusText(props.accessibilityLabel, MAX_STATUS_TEXT_BYTES);
  if (!icon && title === undefined)
    throw new TypeError("StatusItem needs an icon or a title");
  const walk = menuWalk(
    STATUS_ROLES,
    MAX_STATUS_MENU_ITEMS,
    (entry: Extract<StatusMenuItem, { onSelect: unknown }>) => {
      if (typeof entry.onSelect !== "function")
        throw new TypeError("onSelect must be a function");
      const checked = menuFlag(entry.checked, "checked");
      const disabled = menuFlag(entry.disabled, "disabled");
      const activates = menuFlag(entry.activates, "activates");
      return {
        ...(checked ? { checked } : {}),
        ...(disabled ? { disabled } : {}),
        ...(activates ? { activates } : {}),
      };
    },
  );
  const menu = props.menu ? walk.items(props.menu, 1) : [];
  return {
    chrome: {
      ...(icon ? { icon } : {}),
      ...(title === undefined ? {} : { title }),
      ...(tooltip === undefined ? {} : { tooltip }),
      ...(label === undefined ? {} : { label }),
    },
    menu: menu.length ? menu : undefined,
    handlers: walk.handlers,
    count: walk.count,
    bytes: walk.bytes,
  };
}

/**
 * `props` declared for `owner`, recorded as rendered in this task, or the error native's
 * refusal of the app's items would be: the totals and the item count are over every other
 * item, committed or rendered since the last commit, an item rendered again counting as
 * it renders now.
 */
function counted(
  app: Registry,
  owner: Owner,
  props: StatusItemProps,
): Declared {
  const { entries, rendered } = app;
  const declared = declare(props);
  let count = declared.count;
  let bytes = declared.bytes;
  let items = 1;
  const add = (other: Owner, latest: Declared) => {
    if (other === owner) return;
    count += latest.count;
    bytes += latest.bytes;
    items++;
  };
  for (const [other, committed] of entries)
    add(other, rendered.get(other) ?? committed);
  for (const [other, latest] of rendered)
    if (!entries.has(other)) add(other, latest);
  if (count > MAX_STATUS_MENU_ITEMS)
    throw new TypeError(
      `Status menus total ${count} entries; native takes ${MAX_STATUS_MENU_ITEMS}`,
    );
  if (bytes > MAX_TOTAL_STATUS_LABEL_BYTES)
    throw new TypeError(
      `Status menu labels total ${bytes} UTF-8 bytes; native takes ${MAX_TOTAL_STATUS_LABEL_BYTES}`,
    );
  if (items > MAX_STATUS_ITEMS)
    throw new RangeError(
      `Dekto shows at most ${MAX_STATUS_ITEMS} status items`,
    );
  if (!rendered.size)
    queueMicrotask(() => {
      rendered.clear();
    });
  rendered.set(owner, declared);
  return declared;
}

/**
 * While mounted, an item in the macOS menu bar's status area, after the items mounted
 * before it; it renders nothing. Inside a `<Window>` it is still the app's, declared on
 * the main root. A click opens its `menu` natively, even while JS is busy; choosing a
 * command runs its `onSelect`, and the `open` and `quit` roles run natively.
 *
 * Text is repaired as `useMenuBar` repairs labels (control characters become spaces, a
 * lone surrogate U+FFFD) and cut to its limit; an empty title, tooltip or label is absent,
 * and an empty menu label a space. At render it throws a TypeError for an item with
 * neither an icon nor a title, an SF Symbols name or icon path native refuses, a
 * `template`, `checked`, `disabled` or `activates` that is neither a boolean nor absent
 * (null is absent), an unknown role, an `onSelect` that is not a function, menus nested
 * deeper than four levels, and more than 256 menu entries or 32,768 bytes of menu labels
 * over the app's items; it throws a RangeError for a fifth item. Both count the mounted
 * items and those rendered in the same task, with an item rendered again counted as it
 * renders now; an item that unmounts in the same commit still counts, so replacing one
 * of four in one commit throws. Children are ignored.
 */
export function StatusItem(props: StatusItemProps): null {
  const declarations = useContext(WindowDeclarationsContext);
  const host = windowHost();
  if (!declarations || !host)
    throw new Error(
      "StatusItem must be rendered inside a Dekto createRoot tree",
    );
  const [owner] = useState(
    (): Owner => ({ menu: "", tokens: [], warned: false }),
  );
  let registry = registries.get(declarations.extend);
  if (!registry) {
    registry = createRegistry(host.allocateMenuToken);
    registries.set(declarations.extend, registry);
    declarations.extend(registry);
  }
  const app = registry;
  let declared: Declared;
  try {
    declared = counted(app, owner, props);
  } catch (error) {
    // React renders once more after a render throws: that pass counts from scratch.
    app.rendered.clear();
    throw error;
  }
  // No render-phase mutation: abandoned renders publish no declaration or handler.
  useInsertionEffect(
    () => () => {
      app.entries.delete(owner);
      app.dirty = true;
    },
    [app, owner],
  );
  useInsertionEffect(() => {
    app.entries.set(owner, declared);
    app.dirty = true;
    if (
      process.env.NODE_ENV !== "production" &&
      !owner.warned &&
      Object.hasOwn(props, "children")
    ) {
      owner.warned = true;
      console.warn(
        "StatusItem: children are ignored; declare the item's menu with the menu prop",
      );
    }
  });
  return null;
}
