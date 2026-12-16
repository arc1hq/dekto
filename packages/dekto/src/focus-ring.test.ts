import { describe, expect, test } from "vitest";
import { parentOf } from "./batch-ops.test-helper.js";
import { created, createdViews } from "./batch-styles.test-helper.js";
import { compile, createRealm } from "./realm.test-helper.js";

// hue-11e: every control declares the system's focus ring once, on the box the Mac rings,
// and native finds it from the focused View, its first child or its focus group. So the
// focus is no business of JS: no control has a focus style, and none sends a batch when the
// focus comes or goes. dekto-gpui's `tests/focus_ring.rs` has what native draws.

const script = await compile(`import React from "react";
import * as dekto from "./src/index.ts";
const root = dekto.createRoot(0);
const h = React.createElement;
const choices = (type) => ["One", "Two"].map((value) => h(type, { key: value, value, label: value }));
const controls = {
  Button: () => h(dekto.Button, { title: "Save", onPress() {} }),
  Checkbox: () => h(dekto.Checkbox, { value: true }, h(dekto.Text, null, "All")),
  Switch: () => h(dekto.Switch, { value: true }),
  RadioGroup: () => h(dekto.RadioGroup, { value: "One" }, choices(dekto.RadioGroup.Item)),
  SegmentedControl: () => h(dekto.SegmentedControl, { values: ["One", "Two"], selectedIndex: 0 }),
  Tabs: () => h(dekto.Tabs, { items: [{ key: "a", title: "A" }, { key: "b", title: "B" }] }),
  Picker: () => h(dekto.Picker, { selectedValue: "One" }, choices(dekto.Picker.Item)),
  DisclosureGroup: () => h(dekto.DisclosureGroup, { title: "More" }),
  Toolbar: () => h(dekto.Toolbar, null, h(dekto.ToolbarItem, { label: "Share", onPress() {} })),
  DateCalendar: () => h(dekto.DateCalendar, { defaultValue: "2026-11-10" }),
};
globalThis.show = (name) => root.render(controls[name]());`);

/** Where the ring is, from a View that takes the focus. */
type Place = "itself" | "its first child" | "its group's parent";

const CONTROLS: readonly [
  name: string,
  place: Place,
  /** How many Views of the control take the focus. */
  stops: number,
][] = [
  ["Button", "itself", 1],
  ["Checkbox", "its first child", 1],
  ["Switch", "its first child", 1],
  ["RadioGroup", "its first child", 2],
  ["SegmentedControl", "itself", 2],
  ["Tabs", "itself", 2],
  ["Picker", "itself", 1],
  ["DisclosureGroup", "itself", 1],
  // The item and the » button.
  ["Toolbar", "itself", 2],
  ["DateCalendar", "its group's parent", 42],
];

/** The control `name` in a realm of its own, and its Views that take the focus. */
function mounted(name: string) {
  const realm = createRealm(script, { environmentService: true });
  (realm.globals.show as (name: string) => void)(name);
  realm.drain();
  expect(realm.errors).toEqual([]);
  const focusable = createdViews(realm.batches).filter(
    (view) => view.props.focusable,
  );
  return { realm, focusable };
}

describe.each(CONTROLS)("%s", (name, place, stops) => {
  const start = () => {
    const control = mounted(name);
    expect(control.focusable).toHaveLength(stops);
    return control;
  };

  test(`declares the system's ring on ${place} and no focus style`, () => {
    const { realm, focusable } = start();
    const { batches } = realm;
    const ringOf = (id: number) => {
      if (place === "itself") return id;
      if (place === "its first child")
        return createdViews(batches).find(
          (view) => view.id !== id && parentOf(batches, view.id) === id,
        )?.id;
      const group = parentOf(batches, id);
      const grid = createdViews(batches).find((view) => view.id === group);
      expect(grid?.props.focus_group).toBeDefined();
      // By this role native rings the whole after a click on a day too, as AppKit does.
      expect(grid?.props.accessibility?.role).toBe("grid");
      return parentOf(batches, group);
    };
    const ringed = created(batches).filter((node) => node.props.focus_ring);
    expect(new Set(ringed.map((node) => node.id))).toEqual(
      new Set(focusable.map((view) => ringOf(view.id))),
    );
    for (const node of created(batches))
      expect(node.props).not.toHaveProperty("focus_style");
  });

  test("sends no batch when the focus comes or goes", () => {
    const { realm, focusable } = start();
    const sent = realm.batches.length;
    for (const { id: node } of focusable)
      for (const kind of ["focus", "blur"] as const)
        realm.event({ node, kind, priority: "discrete" });
    realm.drain();
    expect(realm.batches).toHaveLength(sent);
    expect(realm.errors).toEqual([]);
  });
});

// The row had a clear 2 pt border for the old ring, and its padding keeps that room, so a
// toggle is as large as before.
test.each(["Checkbox", "Switch", "RadioGroup"])(
  "%s pads its row by 2 pt and has no border",
  (name) => {
    const { focusable } = mounted(name);
    expect(focusable.length).toBeGreaterThan(0);
    for (const { props } of focusable) {
      expect(props.style?.padding).toEqual([2, 2, 2, 2]);
      expect(props.style).not.toHaveProperty("border_width");
    }
  },
);
