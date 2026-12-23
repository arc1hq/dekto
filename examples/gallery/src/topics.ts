import type { ComponentType } from "react";
import { Buttons } from "./topics/buttons.js";
import { Choices } from "./topics/choices.js";
import { Dates } from "./topics/dates.js";
import { Fields } from "./topics/fields.js";
import { FilesAndSystem } from "./topics/files-and-system.js";
import { Layout } from "./topics/layout.js";
import { Lists } from "./topics/lists.js";
import { MenuBar } from "./topics/menu-bar.js";
import { MenusAndPopovers } from "./topics/menus-and-popovers.js";
import { Outlines } from "./topics/outlines.js";
import { SheetsAndAlerts } from "./topics/sheets-and-alerts.js";
import { SplitViews } from "./topics/split-views.js";
import { Tables } from "./topics/tables.js";
import { TabsAndDisclosure } from "./topics/tabs-and-disclosure.js";
import { TextTopic } from "./topics/text.js";
import { Toggles } from "./topics/toggles.js";
import { Values } from "./topics/values.js";
import { WindowsAndToolbars } from "./topics/windows-and-toolbars.js";

/** One page of the gallery. `terms` are what a search also finds it by. */
export interface Topic {
  readonly key: string;
  readonly title: string;
  readonly terms: string;
  readonly Page: ComponentType;
}

/** A heading of the sidebar and the topics under it. */
export interface Group {
  readonly key: string;
  readonly title: string;
  readonly topics: readonly Topic[];
}

export const GROUPS: readonly Group[] = [
  {
    key: "basics",
    title: "Basics",
    topics: [
      { key: "text", title: "Text", terms: "font label", Page: TextTopic },
      {
        key: "layout",
        title: "Layout & images",
        terms: "view flex scroll image picture",
        Page: Layout,
      },
    ],
  },
  {
    key: "controls",
    title: "Controls",
    topics: [
      { key: "buttons", title: "Buttons", terms: "pressable", Page: Buttons },
      {
        key: "fields",
        title: "Text fields",
        terms: "input search combo box password",
        Page: Fields,
      },
      {
        key: "toggles",
        title: "Checkboxes & switches",
        terms: "toggle radio",
        Page: Toggles,
      },
      {
        key: "choices",
        title: "Pop-up menus & segments",
        terms: "picker segmented control select",
        Page: Choices,
      },
      {
        key: "values",
        title: "Sliders & progress",
        terms: "slider stepper progress bar activity indicator spinner",
        Page: Values,
      },
      {
        key: "dates",
        title: "Dates",
        terms: "date picker calendar",
        Page: Dates,
      },
    ],
  },
  {
    key: "collections",
    title: "Collections",
    topics: [
      { key: "lists", title: "Lists", terms: "section list rows", Page: Lists },
      { key: "tables", title: "Tables", terms: "columns sort", Page: Tables },
      {
        key: "outlines",
        title: "Outlines",
        terms: "tree outline list folders",
        Page: Outlines,
      },
    ],
  },
  {
    key: "containers",
    title: "Containers",
    topics: [
      {
        key: "tabs",
        title: "Tabs & disclosure",
        terms: "tab view disclosure group",
        Page: TabsAndDisclosure,
      },
      {
        key: "split-views",
        title: "Split views",
        terms: "sidebar panes divider",
        Page: SplitViews,
      },
    ],
  },
  {
    key: "overlays",
    title: "Overlays",
    topics: [
      {
        key: "menus",
        title: "Menus & popovers",
        terms: "context menu pull-down popover",
        Page: MenusAndPopovers,
      },
      {
        key: "sheets",
        title: "Sheets & alerts",
        terms: "sheet modal alert dialog",
        Page: SheetsAndAlerts,
      },
    ],
  },
  {
    key: "app",
    title: "App",
    topics: [
      {
        key: "windows",
        title: "Windows & toolbars",
        terms: "window toolbar title",
        Page: WindowsAndToolbars,
      },
      {
        key: "menu-bar",
        title: "Menu bar",
        terms: "status item menu bar extra",
        Page: MenuBar,
      },
      {
        key: "system",
        title: "Files & system",
        terms: "open save dialog files notifications clipboard link",
        Page: FilesAndSystem,
      },
    ],
  },
];

/** The groups with only the topics whose title or terms hold every word of `query`. */
export function search(query: string): Group[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return GROUPS.map((group) => ({
    ...group,
    topics: group.topics.filter((topic) => {
      const text = `${topic.title} ${topic.terms}`.toLowerCase();
      return words.every((word) => text.includes(word));
    }),
  })).filter((group) => group.topics.length > 0);
}
