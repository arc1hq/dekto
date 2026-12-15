import { expect, test } from "vitest";
import {
  type Action,
  arriving,
  DEFAULT_SETTINGS,
  MAX_CHATS,
  type Message,
  reduce,
  type State,
  turnsOf,
} from "./state.js";

const EMPTY: State = {
  chats: [],
  messages: {},
  drafts: {},
  selected: "",
  settings: DEFAULT_SETTINGS,
  apiKey: "",
  sheet: null,
  renaming: { chat: "", title: "" },
};

const after = (state: State, ...actions: readonly Action[]) =>
  actions.reduce(reduce, state);

/** Asks `text` in `chat`; the reply's id is `<chat>-reply-<now>`. */
const send = (chat: string, text: string, now: number): Action => ({
  type: "send",
  chat,
  question: {
    id: `${chat}-question-${now}`,
    role: "user",
    text,
    status: "done",
    note: "",
  },
  reply: `${chat}-reply-${now}`,
  now,
});
const piece = (chat: string, reply: string, text: string): Action => ({
  type: "piece",
  chat,
  reply,
  text,
});
const finish = (
  chat: string,
  reply: string,
  status: "done" | "stopped" | "failed",
  note = "",
): Action => ({ type: "finish", chat, reply, status, note });
const last = (state: State, chat: string): Message | undefined =>
  state.messages[chat]?.at(-1);

test("the first question makes a conversation named by its first line", () => {
  const typed = after(EMPTY, { type: "draft", text: "Hi\nthere" });
  const state = after(typed, send("a", "Hi\nthere", 1));
  expect(state.chats).toEqual([{ id: "a", title: "Hi", asked: 1 }]);
  expect(state.selected).toBe("a");
  expect(state.drafts).toEqual({});
  expect(last(state, "a")).toMatchObject({ text: "", status: "arriving" });
  const long = after(EMPTY, send("b", "😀".repeat(80), 1));
  expect(long.chats[0]?.title).toBe("😀".repeat(60));
});

test("a question moves its conversation to the top and keeps its name", () => {
  const state = after(
    EMPTY,
    send("a", "First", 1),
    finish("a", "a-reply-1", "done"),
    send("b", "Second", 2),
    send("a", "Again", 3),
  );
  expect(state.chats.map(({ title }) => title)).toEqual(["First", "Second"]);
});

test("a piece changes its own reply and keeps every other object", () => {
  const state = after(
    EMPTY,
    send("a", "One", 1),
    finish("a", "a-reply-1", "done"),
    send("a", "Two", 2),
  );
  const next = after(
    state,
    piece("a", "a-reply-2", "He"),
    piece("a", "a-reply-2", "y"),
  );
  expect(last(next, "a")?.text).toBe("Hey");
  expect(next.chats).toBe(state.chats);
  for (const index of [0, 1, 2])
    expect(next.messages.a?.[index]).toBe(state.messages.a?.[index]);
});

test("what comes late for a reply that ended, was retried or was deleted changes nothing", () => {
  const stopped = after(
    EMPTY,
    send("a", "One", 1),
    finish("a", "a-reply-1", "stopped"),
  );
  const retried = after(stopped, { type: "retry", chat: "a", reply: "again" });
  const deleted = after(retried, { type: "delete", chat: "a" });
  for (const state of [stopped, retried, deleted]) {
    expect(after(state, piece("a", "a-reply-1", "late"))).toBe(state);
    expect(after(state, finish("a", "a-reply-1", "failed", "late"))).toBe(
      state,
    );
  }
});

test("a retry puts a new reply in the place of the last one", () => {
  const state = after(
    EMPTY,
    send("a", "One", 1),
    piece("a", "a-reply-1", "Half"),
    finish("a", "a-reply-1", "failed", "Overloaded"),
    { type: "retry", chat: "a", reply: "again" },
  );
  expect(state.messages.a).toMatchObject([
    { text: "One" },
    { id: "again", text: "", status: "arriving", note: "" },
  ]);
});

test("the API is told each turn that has text", () => {
  const state = after(
    EMPTY,
    send("a", "One", 1),
    finish("a", "a-reply-1", "stopped"),
    send("a", "Two", 2),
    piece("a", "a-reply-2", "Half"),
    finish("a", "a-reply-2", "stopped"),
  );
  expect(turnsOf(state.messages.a ?? [])).toEqual([
    { role: "user", content: "One" },
    { role: "user", content: "Two" },
    { role: "assistant", content: "Half" },
  ]);
});

test("one conversation over the limit drops the oldest that is not being answered", () => {
  let state = EMPTY;
  for (let index = 0; index < MAX_CHATS; index++)
    state = after(state, send(`chat-${index}`, `${index}`, index));
  state = after(state, finish("chat-1", "chat-1-reply-1", "done"));
  state = after(state, send("new", "new", MAX_CHATS));
  expect(state.chats).toHaveLength(MAX_CHATS);
  expect(state.messages["chat-1"]).toBeUndefined();
  // Older, and its reply still arrives.
  expect(arriving(state.messages["chat-0"] ?? [])).toBeDefined();
});

test("each conversation has its own draft, and deleting one opens a new one", () => {
  const state = after(
    EMPTY,
    { type: "draft", text: "for a new one" },
    send("a", "One", 1),
    { type: "draft", text: "for a" },
    { type: "select", chat: "" },
    { type: "draft", text: "another" },
  );
  expect(state.drafts).toEqual({ a: "for a", "": "another" });
  const deleted = after(
    state,
    { type: "select", chat: "a" },
    { type: "delete", chat: "a" },
  );
  expect(deleted).toMatchObject({
    chats: [],
    messages: {},
    drafts: { "": "another" },
    selected: "",
  });
});

test("a rename takes the trimmed name, and an empty one keeps the old", () => {
  const asked = after(EMPTY, send("a", "One", 1), {
    type: "askName",
    chat: "a",
  });
  expect(asked).toMatchObject({ sheet: "rename", renaming: { title: "One" } });
  const named = (title: string) =>
    after(asked, { type: "typeName", title }, { type: "rename" });
  expect(named(" Trip ")).toMatchObject({
    sheet: null,
    chats: [{ title: "Trip" }],
  });
  expect(named("  ").chats[0]?.title).toBe("One");
});
