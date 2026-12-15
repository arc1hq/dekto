import { expect, test } from "vitest";
import type {
  AlertRequest,
  AlertResult,
} from "../../../packages/dekto/src/host.js";
import {
  type QuitAnswer,
  quitHost,
} from "../../../packages/dekto/src/quit-request.test-helper.js";
import {
  cardSubtree,
  compileGallery,
  createGalleryRealm,
  expectQuiet,
  galleryCard,
  pressCardButton,
  settleGallery,
  textInputNamed,
  typed,
} from "./gallery.test-helper.js";

// Card 50 drives the production `useQuitRequest` and `Alert`; native is the host's quit
// listener and alert service, faked here.
const script = await compileGallery();

const TITLE = "50 · Unsaved changes";
const SAVE = 0;
const CANCEL = 1;
const DONT_SAVE = 2;

/** The production gallery on a host that records each alert and answers it on demand. */
async function gallery() {
  const quit = quitHost();
  const alerts: {
    readonly request: AlertRequest;
    readonly answer: (result: AlertResult) => void;
  }[] = [];
  const realm = createGalleryRealm(script, {
    services: (records) => ({
      ...quit.services(records),
      alert: (request) =>
        new Promise((answer) => {
          alerts.push({ request, answer });
        }),
    }),
  });
  await settleGallery(realm);
  let revision = 0;
  return {
    realm,
    quit,
    alerts,
    shown: () => galleryCard(realm.batches, TITLE).texts,
    async type(text: string) {
      const letter = textInputNamed(realm.batches, "Letter");
      realm.event(typed(letter, text, ++revision));
      await settleGallery(realm);
    },
    async press(label: string) {
      pressCardButton(realm, TITLE, label);
      await settleGallery(realm);
    },
    /** Turns the card's one switch over. */
    async toggleSwitch() {
      const mount = realm.batches[0];
      const card = cardSubtree(mount, TITLE);
      const node = mount?.ops.find(
        (op) =>
          op.op === "create" &&
          card.has(op.id) &&
          op.kind.view?.accessibility?.role === "switch",
      );
      if (node?.op !== "create") throw new Error("Missing the card's switch");
      realm.event({ node: node.id, kind: "press", priority: "discrete" });
      await settleGallery(realm);
    },
    /** Asks as native does when the person quits; `answer` fills once the app decided. */
    async ask() {
      const question: { answer?: QuitAnswer } = {};
      void quit.ask().then((answer) => {
        question.answer = answer;
      });
      await settleGallery(realm);
      return question;
    },
    /** Native completes the newest alert. */
    async answerAlert(result: AlertResult) {
      alerts.at(-1)?.answer(result);
      await settleGallery(realm);
    },
  };
}

test("the card asks native for questions only while the letter is edited", async () => {
  const app = await gallery();
  expect(app.shown()).toContain("Saved");
  expect(app.quit.declarations).toEqual([]);
  await app.type("Dear reader, hello");
  expect(app.shown()).toContain("Edited");
  expect(app.quit.listening()).toBe(true);
  await app.type("Dear reader, hello again");
  expect(app.quit.declarations).toHaveLength(1);
  await app.press("Save letter");
  expect(app.shown()).toContain("Saved");
  expect(app.quit.listening()).toBe(false);
  expectQuiet(app.realm);
});

test.each([
  ["Save", { kind: "button", index: SAVE }, true, "Saved"],
  ["Cancel", { kind: "button", index: CANCEL }, false, "Edited"],
  ["Don’t Save", { kind: "button", index: DONT_SAVE }, true, "Edited"],
  [
    "a window that closed",
    { kind: "dismissed", reason: "window_closed" },
    false,
    "Edited",
  ],
] satisfies [string, AlertResult, boolean, string][])(
  "a quit shows Save, Cancel and Don’t Save, and %s answers it",
  async (_, result, quit, state) => {
    const app = await gallery();
    await app.type("Dear reader, hello");
    const question = await app.ask();
    expect(app.alerts.map(({ request }) => request)).toEqual([
      {
        root: 0,
        title: "Save changes to the letter?",
        message: "Your changes are lost if you do not save them.",
        buttons: [
          { text: "Save" },
          { text: "Cancel", style: "cancel" },
          { text: "Don’t Save" },
        ],
        level: "info",
      },
    ]);
    expect(question).toEqual({});
    expect(app.shown()).toContain("Asked 1 time");
    await app.answerAlert(result);
    expect(question).toEqual({ answer: { quit } });
    expect(app.shown()).toContain(state);
    expectQuiet(app.realm);
  },
);

test("with the switch on the app takes the question and never answers, and off it asks again", async () => {
  const app = await gallery();
  await app.type("Dear reader, hello");
  await app.toggleSwitch();
  const held = await app.ask();
  expect(held).toEqual({});
  expect(app.alerts).toEqual([]);
  expect(app.shown()).toContain("Asked 1 time");
  await app.toggleSwitch();
  const question = await app.ask();
  expect(app.shown()).toContain("Asked 2 times");
  await app.answerAlert({ kind: "button", index: CANCEL });
  expect(question).toEqual({ answer: { quit: false } });
  expect(held).toEqual({});
  expectQuiet(app.realm);
});
