import { expect, test } from "vitest";
import {
  ops,
  opsOf,
} from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type {
  Batch,
  Op,
  StatusItemDeclaration,
  StatusMenuEntry,
} from "../../../packages/dekto/src/protocol.js";
import type { Realm } from "../../../packages/dekto/src/realm.test-helper.js";
import {
  cardBody,
  compileGallery,
  createGalleryRealm,
  creates,
  galleryCard,
  pressCardButton,
} from "./gallery.test-helper.js";

// Card 48 declares the production `StatusItem`; native is the realm's host, so each
// declaration below is the exact `status_items` op a runner would receive.
const script = await compileGallery();

const TITLE = "48 · Menu bar icon";
const STAR_MENU: StatusMenuEntry[] = [
  { item: 0, label: "Count every second" },
  { item: 0, label: "Reset count" },
  { item: 0, label: "Unavailable command", disabled: true },
  { separator: true },
  {
    label: "More",
    items: [
      { item: 0, label: "Say hello" },
      { label: "Deeper", items: [{ item: 0, label: "Deepest" }] },
    ],
  },
  { separator: true },
  { item: 0, label: "Show window…", activates: true },
  { item: 0, label: "Show window without activating…" },
  { separator: true },
  { role: "open" },
  { role: "quit" },
];
const SECOND_CHROME = {
  tooltip: "Dekto gallery: second item",
  label: "Gallery second item",
};

/**
 * The production gallery with delayed timers held until a test fires them, and
 * `performance.now` reading `now` when given.
 */
function gallery(now?: () => number): Realm {
  return createGalleryRealm(script, {
    delayedTimers: true,
    ...(now === undefined ? {} : { now }),
  });
}

/** Every `status_items` op `batches` sent, in commit order. */
const statusOps = (batches: readonly Batch[]) =>
  batches.flatMap((batch) => opsOf(batch, "status_items"));

/** The app's status items as last declared. Throws when none was declared. */
function items(realm: Realm): StatusItemDeclaration[] {
  const last = statusOps(realm.batches).at(-1);
  if (!last) throw new Error("No status_items op");
  return last.items;
}

/** `menu` with every command's token replaced by 0, so menus compare by shape. */
function shape(
  menu: readonly StatusMenuEntry[] | undefined,
): StatusMenuEntry[] {
  return (menu ?? []).map((entry) =>
    "item" in entry
      ? { ...entry, item: 0 }
      : "items" in entry
        ? { ...entry, items: shape(entry.items) }
        : entry,
  );
}

/**
 * The token of the command at `path` (labels from the top level down) in status item
 * `index`'s menu as last declared. Throws when there is none.
 */
function token(realm: Realm, index: number, path: readonly string[]): number {
  let entries = items(realm)[index]?.menu ?? [];
  for (const [depth, label] of path.entries()) {
    const entry = entries.find(
      (each) => "label" in each && each.label === label,
    );
    if (entry && "item" in entry && depth === path.length - 1)
      return entry.item;
    if (!entry || !("items" in entry)) break;
    entries = entry.items;
  }
  throw new Error(`No status menu command ${path.join(" › ")}`);
}

/** The person picks the command whose token is `item` from a status menu. */
function choose(realm: Realm, item: number): void {
  realm.event({ node: 0, kind: "menu_select", item, priority: "discrete" });
}

/**
 * Runs the held timers armed with `delay` ms, then commits what they rendered. Throws
 * unless exactly one is held, so a test also pins that the card armed one.
 */
function fire(realm: Realm, delay: number): void {
  const due = [...realm.timers].filter(([, timer]) => timer.delay === delay);
  if (due.length !== 1)
    throw new Error(`${due.length} timers held with delay ${delay}`);
  for (const [id, timer] of due) {
    realm.timers.delete(id);
    timer.callback();
  }
  realm.drain();
}

/** How many held timers were armed with `delay` ms. */
function held(realm: Realm, delay: number): number {
  return [...realm.timers.values()].filter((timer) => timer.delay === delay)
    .length;
}

const body = (realm: Realm) => cardBody(realm.batches, TITLE);
const press = (realm: Realm, label: string) =>
  pressCardButton(realm, TITLE, label);

/**
 * Presses Start counting, which reads Stop counting while counting: `galleryCard` names
 * a button by the title it was created with.
 */
const toggleCounting = (realm: Realm) => press(realm, "Start counting");
/** Presses Add second item, which reads Remove second item while the item shows. */
const toggleSecond = (realm: Realm) => press(realm, "Add second item");

/** Whether the latest batch shows `text` anywhere, as a created or changed string. */
const lastSays = (realm: Realm, text: string) =>
  JSON.stringify(realm.batches.at(-1)).includes(JSON.stringify(text));

/** The windows `batches` open and close, in commit order. */
const windowOps = (batches: readonly Batch[]): Op[] =>
  ops(batches).filter(
    (op) => op.op === "open_window" || op.op === "close_window",
  );

test("the mount batch declares the star with its counter title, every row kind and both roles, and arms no timer", () => {
  const realm = gallery();
  expect(statusOps(realm.batches)).toHaveLength(1);
  expect(statusOps(realm.batches.slice(0, 1))).toHaveLength(1);
  const [star, ...others] = items(realm);
  expect(others).toEqual([]);
  expect({ ...star, menu: shape(star?.menu) }).toEqual({
    icon: { symbol: "star.fill" },
    title: "0",
    tooltip: "Dekto gallery: card 48",
    label: "Gallery star",
    menu: STAR_MENU,
  });
  expect(body(realm)).toEqual([
    "Count: 0 · counting off",
    "Second item: none",
    "Window: closed",
    "Last command: none",
  ]);
  expect(held(realm, 1000)).toBe(0);
  expect(realm.errors).toEqual([]);
});

test("Start counting ticks the title once a second without new menu tokens, and Stop counting ends it", () => {
  const realm = gallery();
  toggleCounting(realm);
  expect(lastSays(realm, "Stop counting")).toBe(true);
  expect(body(realm)[0]).toBe("Count: 0 · counting on");
  fire(realm, 1000);
  fire(realm, 1000);
  expect(items(realm)[0]?.title).toBe("2");
  expect(body(realm)[0]).toBe("Count: 2 · counting on");
  // Only "Count every second" gains its checkmark; ticks leave the menu as it was.
  const counting = items(realm)[0]?.menu;
  expect(counting?.[0]).toMatchObject({ checked: true });
  fire(realm, 1000);
  expect(items(realm)[0]?.menu).toEqual(counting);
  toggleCounting(realm);
  expect(lastSays(realm, "Start counting")).toBe(true);
  expect(held(realm, 1000)).toBe(0);
  expect(items(realm)[0]?.title).toBe("3");
  expect(body(realm)[0]).toBe("Count: 3 · counting off");
  expect(realm.errors).toEqual([]);
});

test("the checked row toggles counting from the menu, and Reset count sets the title to 0", () => {
  const realm = gallery();
  choose(realm, token(realm, 0, ["Count every second"]));
  expect(items(realm)[0]?.menu?.[0]).toMatchObject({
    label: "Count every second",
    checked: true,
  });
  expect(body(realm)).toEqual([
    "Count: 0 · counting on",
    "Second item: none",
    "Window: closed",
    "Last command: Count every second",
  ]);
  fire(realm, 1000);
  expect(items(realm)[0]?.title).toBe("1");
  choose(realm, token(realm, 0, ["Reset count"]));
  expect(items(realm)[0]?.title).toBe("0");
  expect(body(realm).at(-1)).toBe("Last command: Reset count");
  choose(realm, token(realm, 0, ["Count every second"]));
  expect(items(realm)[0]?.menu?.[0]).toEqual({
    item: expect.any(Number),
    label: "Count every second",
  });
  expect(held(realm, 1000)).toBe(0);
  expect(realm.errors).toEqual([]);
});

test("commands two and three levels deep run their own handlers", () => {
  const realm = gallery();
  choose(realm, token(realm, 0, ["More", "Say hello"]));
  expect(body(realm).at(-1)).toBe("Last command: More › Say hello");
  choose(realm, token(realm, 0, ["More", "Deeper", "Deepest"]));
  expect(body(realm).at(-1)).toBe("Last command: More › Deeper › Deepest");
  expect(realm.errors).toEqual([]);
});

test("Show window… and its non-activating twin each open the card's window, and its close button closes it", () => {
  for (const command of ["Show window…", "Show window without activating…"]) {
    const realm = gallery();
    const before = realm.batches.length;
    choose(realm, token(realm, 0, [command]));
    const opened = windowOps(realm.batches.slice(before));
    expect(opened).toEqual([
      {
        op: "open_window",
        root: 1,
        window: expect.objectContaining({ width: 360, height: 160 }),
      },
    ]);
    expect(
      ops(realm.batches.slice(before)).find(
        (op) => op.op === "window" && op.root === 1,
      ),
    ).toMatchObject({ title: "Menu bar icon window" });
    expect(body(realm).slice(-2)).toEqual([
      "Window: open",
      `Last command: ${command}`,
    ]);
    const closing = realm.batches.length;
    realm.event({ node: 1, kind: "request_close", priority: "discrete" });
    expect(windowOps(realm.batches.slice(closing))).toEqual([
      { op: "close_window", root: 1 },
    ]);
    expect(body(realm).at(-2)).toBe("Window: closed");
    expect(realm.errors).toEqual([]);
  }
});

test("Add second item adds a template PNG item after the star, and Change second icon steps through colour, missing and title only", () => {
  const realm = gallery();
  toggleSecond(realm);
  expect(lastSays(realm, "Remove second item")).toBe(true);
  const looks: [string, Partial<StatusItemDeclaration>][] = [
    ["template PNG", { icon: { bundle: "icons/ring.png" } }],
    ["colour PNG", { icon: { bundle: "icons/ring.png", template: false } }],
    ["missing PNG", { icon: { bundle: "icons/missing.png" }, title: "Two" }],
    ["title only", { title: "Two" }],
    ["template PNG", { icon: { bundle: "icons/ring.png" } }],
  ];
  for (const [index, [name, look]] of looks.entries()) {
    if (index > 0) press(realm, "Change second icon");
    const [star, second, ...others] = items(realm);
    expect(star?.icon).toEqual({ symbol: "star.fill" });
    expect(others).toEqual([]);
    expect({ ...second, menu: shape(second?.menu) }).toEqual({
      ...look,
      ...SECOND_CHROME,
      menu: [
        { item: 0, label: "Say hello" },
        { item: 0, label: "Relabel in 3 s, remove 3 s later" },
      ],
    });
    expect(body(realm)[1]).toBe(`Second item: ${name}`);
  }
  choose(realm, token(realm, 1, ["Say hello"]));
  expect(body(realm).at(-1)).toBe("Last command: Second › Say hello");
  toggleSecond(realm);
  expect(lastSays(realm, "Add second item")).toBe(true);
  expect(items(realm)).toHaveLength(1);
  expect(body(realm)[1]).toBe("Second item: none");
  expect(realm.errors).toEqual([]);
});

test("Change second icon is disabled until the second item shows, then pressable", () => {
  const realm = gallery();
  const node = galleryCard(realm.batches, TITLE).button("Change second icon");
  const view = creates(realm).find((op) => op.id === node)?.kind.view;
  expect(view?.accessibility?.state?.disabled).toBe(true);
  expect(view?.press).toBeFalsy();
  const before = realm.batches.length;
  toggleSecond(realm);
  const patches = ops(realm.batches.slice(before)).filter(
    (op) => op.op === "patch" && op.id === node,
  );
  expect(patches).toEqual([
    expect.objectContaining({
      props: expect.objectContaining({
        press: { set: true },
        accessibility: {
          set: { role: "button", label: "Change second icon" },
        },
      }),
    }),
  ]);
  expect(realm.errors).toEqual([]);
});

test("the second item's timed command relabels its menu after 3 s and removes the item 3 s later; the old label's token runs nothing", () => {
  const realm = gallery();
  toggleSecond(realm);
  const stale = token(realm, 1, ["Say hello"]);
  choose(realm, token(realm, 1, ["Relabel in 3 s, remove 3 s later"]));
  expect(body(realm).at(-1)).toBe(
    "Last command: Second › Relabel, then remove",
  );
  fire(realm, 3000);
  expect(items(realm)[1]?.menu?.[0]).toMatchObject({
    label: "Say hello (relabelled)",
  });
  // A choice from a menu that was open before the relabel names a token no handler has.
  const settled = realm.batches.length;
  choose(realm, stale);
  expect(realm.batches.length).toBe(settled);
  choose(realm, token(realm, 1, ["Say hello (relabelled)"]));
  expect(body(realm).at(-1)).toBe(
    "Last command: Second › Say hello (relabelled)",
  );
  fire(realm, 3000);
  expect(items(realm)).toHaveLength(1);
  expect(body(realm)[1]).toBe("Second item: none");
  expect(held(realm, 3000)).toBe(0);
  expect(realm.errors).toEqual([]);
});

test("removing the second item by hand cancels its pending relabel, and it comes back unrelabelled", () => {
  const realm = gallery();
  toggleSecond(realm);
  choose(realm, token(realm, 1, ["Relabel in 3 s, remove 3 s later"]));
  expect(held(realm, 3000)).toBe(1);
  toggleSecond(realm);
  expect(held(realm, 3000)).toBe(0);
  toggleSecond(realm);
  expect(items(realm)[1]?.menu?.[0]).toMatchObject({ label: "Say hello" });
  expect(realm.errors).toEqual([]);
});

test("removing the relabelled second item by hand cancels its pending removal, and it comes back with its first label", () => {
  const realm = gallery();
  toggleSecond(realm);
  choose(realm, token(realm, 1, ["Relabel in 3 s, remove 3 s later"]));
  fire(realm, 3000);
  expect(items(realm)[1]?.menu?.[0]).toMatchObject({
    label: "Say hello (relabelled)",
  });
  toggleSecond(realm);
  expect(held(realm, 3000)).toBe(0);
  toggleSecond(realm);
  expect(items(realm)[1]?.menu?.[0]).toMatchObject({ label: "Say hello" });
  expect(realm.errors).toEqual([]);
});

test("choosing the timed command twice keeps one pending relabel", () => {
  const realm = gallery();
  toggleSecond(realm);
  const relabel = token(realm, 1, ["Relabel in 3 s, remove 3 s later"]);
  choose(realm, relabel);
  choose(realm, relabel);
  expect(held(realm, 3000)).toBe(1);
  expect(realm.errors).toEqual([]);
});

test("Busy JS 3 s blocks the JS thread for three seconds of the realm's clock", () => {
  let milliseconds = 0;
  const realm = gallery(() => milliseconds++);
  const before = milliseconds;
  press(realm, "Busy JS 3 s");
  expect(milliseconds - before).toBeGreaterThanOrEqual(3000);
  expect(realm.errors).toEqual([]);
});
