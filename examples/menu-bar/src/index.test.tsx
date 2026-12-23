import { expect, test } from "vitest";
import {
  opsOf,
  texts,
} from "../../../packages/dekto/src/batch-ops.test-helper.js";
import type {
  AlertRequest,
  AlertResult,
} from "../../../packages/dekto/src/host.js";
import {
  compile,
  createRealm,
} from "../../../packages/dekto/src/realm.test-helper.js";
import { storageOver } from "../../../packages/dekto/src/storage.test-helper.js";
import { settleGallery } from "../../../testbench/src/gallery.test-helper.js";

const script = await compile('import "../../examples/menu-bar/src/index.tsx";');

const MINUTE = 60_000;

/** The app over `store`, with a clock that stands still and ticks only when told to. */
function launch(store = new Map<string, string>()) {
  let now = 0;
  const alerts: AlertRequest[] = [];
  const shown: {
    answer: (result: AlertResult) => void;
    refuse: (error: Error) => void;
  }[] = [];
  const realm = createRealm(script, {
    settle: true,
    delayedTimers: true,
    globals: { Date: { now: () => now } },
    services: () => ({
      storage: storageOver(store),
      alert(request) {
        alerts.push(request);
        return new Promise((answer, refuse) => {
          shown.push({ answer, refuse });
        });
      },
    }),
  });
  const item = () => {
    const last = realm.batches
      .flatMap((batch) => opsOf(batch, "status_items"))
      .at(-1)?.items;
    if (last?.length !== 1) throw new Error("The app has not one status item");
    return last[0];
  };
  const stepper = opsOf(realm.batches[0], "create").find(
    (op) => op.kind.stepper !== undefined,
  );
  return {
    realm,
    store,
    alerts,
    item,
    /** The menu's first entry: Start or Stop. */
    command() {
      const command = item()?.menu?.[0];
      if (!command || !("item" in command)) throw new Error("No command");
      return command;
    },
    choose() {
      const { item: token } = this.command();
      realm.event({
        node: 0,
        kind: "menu_select",
        item: token,
        priority: "discrete",
      });
    },
    /** The person sets the length in the window. */
    step(value: number) {
      if (!stepper) throw new Error("The window has no stepper");
      realm.event({
        node: stepper.id,
        kind: "value_change",
        value,
        revision: 1,
        sync: false,
        priority: "discrete",
      });
    },
    /** Lets `time` ms pass, then the ticks of one second run. */
    pass(time: number) {
      now += time;
      for (const timer of [...realm.timers.values()]) timer.callback();
      realm.drain();
    },
    /** The person clicks OK in the alert. */
    async answer() {
      shown.at(-1)?.answer({ kind: "button", index: 0 });
      await settleGallery(realm);
    },
    /** Native cannot show the alert. */
    async refuse(error: Error) {
      shown.at(-1)?.refuse(error);
      await settleGallery(realm);
    },
  };
}

test("the item offers Start, Open and Quit, and the window shows 25 minutes at first", () => {
  const app = launch();
  expect(app.item()).toMatchObject({
    icon: { symbol: "timer" },
    tooltip: "Focus Timer",
    label: "Focus Timer",
    menu: [
      { label: "Start" },
      { separator: true },
      { role: "open" },
      { role: "quit" },
    ],
  });
  expect(app.item()).not.toHaveProperty("title");
  expect(texts(app.realm.batches[0])).toEqual([
    "25:00",
    "Length: 25 min",
    "Start",
  ]);
  expect(app.realm.timers.size).toBe(0);
  expect(app.realm.errors).toEqual([]);
});

test("Start counts down in the menu bar, and Stop ends it", () => {
  const app = launch();
  app.choose();
  expect(app.item()?.title).toBe("25:00");
  expect(app.command().label).toBe("Stop");
  app.pass(1000);
  expect(app.item()?.title).toBe("24:59");
  // A Mac that slept for a while has no ticks to count.
  app.pass(20 * MINUTE - 5000);
  expect(app.item()?.title).toBe("5:04");
  app.choose();
  expect(app.item()).not.toHaveProperty("title");
  expect(app.command().label).toBe("Start");
  expect(app.realm.timers.size).toBe(0);
  expect(app.alerts).toEqual([]);
  expect(app.realm.errors).toEqual([]);
});

test("the end of the time is one alert, and nothing starts until it is answered", async () => {
  const app = launch(new Map([["minutes", "1"]]));
  app.choose();
  app.pass(MINUTE);
  expect(app.alerts).toMatchObject([
    { title: "Time is up", message: "Take a break." },
  ]);
  expect(app.item()).not.toHaveProperty("title");
  expect(app.command()).toMatchObject({ label: "Start", disabled: true });
  expect(app.realm.timers.size).toBe(0);
  await app.answer();
  expect(app.command()).not.toHaveProperty("disabled");
  app.choose();
  expect(app.item()?.title).toBe("1:00");
  expect(app.alerts).toHaveLength(1);
  expect(app.realm.errors).toEqual([]);
});

test("an alert that cannot show is reported and the timer can start again", async () => {
  const app = launch(new Map([["minutes", "1"]]));
  app.choose();
  app.pass(MINUTE);
  const error = new Error("submission");
  await app.refuse(error);
  expect(app.realm.errors).toEqual([["The alert did not show", error]]);
  expect(app.command()).not.toHaveProperty("disabled");
});

test("the length outlives a restart, and a running timer keeps its own", () => {
  const first = launch();
  first.choose();
  first.step(30);
  expect(first.store).toEqual(new Map([["minutes", "30"]]));
  first.pass(1000);
  expect(first.item()?.title).toBe("24:59");
  const second = launch(first.store);
  expect(texts(second.realm.batches[0])).toContain("Length: 30 min");
  second.choose();
  expect(second.item()?.title).toBe("30:00");
});

test.each(["", "0", "2.5", "121", "half an hour"])(
  "a stored length of %j is no length, so it is 25 minutes",
  (stored) => {
    const app = launch(new Map([["minutes", stored]]));
    expect(texts(app.realm.batches[0])).toContain("Length: 25 min");
  },
);
