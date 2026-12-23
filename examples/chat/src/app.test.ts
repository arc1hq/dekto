import { expect, test } from "vitest";
import { expectQuiet } from "../../../testbench/src/gallery.test-helper.js";
import { type ChatApp, launch, refusedConnection } from "./chat.test-helper.js";

/** Asks `question` and gives the stream that answers it. */
async function ask(app: ChatApp, question: string) {
  await app.type("Message", question);
  await app.enter("Message");
  return app.request().stream();
}

/** Asks `question` and lets `reply` arrive in full. */
async function converse(app: ChatApp, question: string, reply: string) {
  const stream = await ask(app, question);
  stream.piece(reply);
  stream.finish();
  await app.settle();
}

const field = (body: unknown, name: string): unknown =>
  Reflect.get(Object(body), name);

test("Enter sends, the reply is drawn as it arrives, and the field is empty and focused", async () => {
  const app = await launch();
  expect(app.focused()).toBe("Message");
  await app.type("Message", "Hello");
  const ops = await app.during(() => app.enter("Message"));
  const id = app.labelled("Message");
  expect(ops).toContainEqual(
    expect.objectContaining({ op: "set_input_state", id, text: "" }),
  );
  expect(app.texts("Transcript")).toEqual(["Hello"]);
  expect(app.has("Waiting for the reply")).toBe(true);
  const stream = app.request().stream();
  stream.piece("Hi");
  await app.settle();
  expect(app.texts("Transcript")).toEqual(["Hello", "Hi"]);
  expect(app.has("Waiting for the reply")).toBe(false);
  stream.piece(" there");
  stream.finish();
  await app.settle();
  expect(app.texts("Transcript")).toEqual(["Hello", "Hi there"]);
  expect(app.has("Stop")).toBe(false);
  expect(app.titles()).toEqual(["Hello"]);
  expectQuiet(app.realm);
});

test("what native does by itself is declared: Enter, following the end, selecting text and shortcuts", async () => {
  const app = await launch();
  await converse(app, "Hello", "Hi");
  const { kinds, under } = app.page();
  expect(
    kinds.get(app.labelled("Message"))?.text_input?.multiline,
  ).toMatchObject({ enter: "submit", max_lines: 8 });
  const transcript = app.labelled("Transcript");
  expect(kinds.get(transcript)?.view?.list?.stick_to_end).toBe(true);
  const texts = under(transcript).flatMap((id) => kinds.get(id)?.text ?? []);
  expect(texts.map(({ selectable }) => selectable)).toEqual([true, true]);
  for (const [label, key] of [
    ["New Chat", "n"],
    ["Settings…", ","],
    ["Stop", "."],
  ] as const)
    expect(app.menuItem(label).shortcut).toEqual({ key, mods: ["cmd"] });
});

test("the next question carries the conversation, and Send does what Enter does and gives the field the focus", async () => {
  const app = await launch();
  await converse(app, "One", "First");
  await app.type("Message", "Two");
  const ops = await app.during(() => app.press("Send"));
  expect(field(app.request().body, "messages")).toEqual([
    { role: "user", content: "One" },
    { role: "assistant", content: "First" },
    { role: "user", content: "Two" },
  ]);
  const id = app.labelled("Message");
  expect(ops).toContainEqual({ op: "focus", id, focused: true });
  // Why: Send was reached with Tab, say, and it is the button that now stops the reply and
  // that has nothing to send, so no focus, once the reply is there.
  const stop = app.labelled("Stop");
  await app.press("Stop");
  expect(app.labelled("Send")).toBe(stop);
  expect(app.page().kinds.get(stop)?.view?.focusable).toBe(false);
});

test("nothing is sent for blank text or while a reply arrives", async () => {
  const app = await launch();
  await app.type("Message", "  ");
  await app.enter("Message");
  expect(app.requests).toEqual([]);
  await app.type("Message", "日本");
  await app.enter("Message");
  expect(app.requests).toHaveLength(1);
  await app.type("Message", "Next");
  await app.enter("Message");
  expect(app.requests).toHaveLength(1);
});

test("a piece renders and sends its own reply and nothing else", async () => {
  const app = await launch();
  await converse(app, "Old question", "Old reply");
  const stream = await ask(app, "New question");
  stream.piece("word 0");
  await app.settle();
  const transcript = app.labelled("Transcript");
  const { kinds, under } = app.page();
  const growing = under(transcript).find(
    (id) => kinds.get(id)?.raw === "word 0",
  );
  const before = app.realm.batches.length;
  app.rendered.length = 0;
  for (let index = 1; index <= 20; index++) {
    stream.piece(` word ${index}`);
    await app.settle();
    // One commit, and in it one op, which carries the piece and not the reply.
    expect(app.realm.batches.slice(before + index - 1)).toMatchObject([
      { ops: [{ op: "append_text", id: growing, text: ` word ${index}` }] },
    ]);
  }
  expect(app.rendered.filter((string) => string.startsWith("word"))).toEqual(
    Array.from(
      { length: 20 },
      (_, index) =>
        `word 0${Array.from({ length: index + 1 }, (_, word) => ` word ${word + 1}`).join("")}`,
    ),
  );
  // Neither another message nor a row of the sidebar.
  for (const other of ["Old question", "Old reply", "New question"])
    expect(app.rendered).not.toContain(other);
});

test("Stop closes the request, keeps what arrived and offers a retry", async () => {
  for (const stop of [
    (app: ChatApp) => app.press("Stop"),
    (app: ChatApp) => app.choose("Stop"),
  ]) {
    const app = await launch();
    const stream = await ask(app, "Hello");
    stream.piece("Half");
    await app.settle();
    const ops = await app.during(() => stop(app));
    expect(app.request().signal.aborted).toBe(true);
    expect(app.texts("Transcript")).toEqual([
      "Hello",
      "Half",
      "Stopped.",
      "Retry",
    ]);
    expect(ops).toContainEqual({
      op: "focus",
      id: app.labelled("Message"),
      focused: true,
    });
    expect(app.menuItem("Stop").disabled).toBe(true);
    expectQuiet(app.realm);
  }
});

test("a failure says why, and Retry asks the same again in its place", async () => {
  const app = await launch();
  const stream = await ask(app, "Hello");
  stream.piece("Half");
  stream.event("error", {
    error: { type: "overloaded_error", message: "Overloaded" },
  });
  await app.settle();
  expect(app.texts("Transcript")).toEqual([
    "Hello",
    "Half",
    "Overloaded",
    "Retry",
  ]);
  const { body } = app.request();
  const ops = await app.during(() => app.press("Retry"));
  expect(ops).toContainEqual({
    op: "focus",
    id: app.labelled("Message"),
    focused: true,
  });
  expect(app.requests).toHaveLength(2);
  expect(app.request().body).toEqual(body);
  expect(app.texts("Transcript")).toEqual(["Hello"]);
  const again = app.request().stream();
  again.piece("Whole");
  again.finish();
  await app.settle();
  expect(app.texts("Transcript")).toEqual(["Hello", "Whole"]);
  expectQuiet(app.realm);
});

test("a server that is not there and a connection that breaks are failures too", async () => {
  const app = await launch();
  await app.type("Message", "Hello");
  await app.enter("Message");
  app.request().fail(refusedConnection());
  await app.settle();
  expect(app.texts("Transcript")).toContain(
    "There is no connection to http://127.0.0.1:4117. Is the demo server running?",
  );
  for (const end of ["close", "break"] as const) {
    await app.press("Retry");
    const stream = app.request().stream();
    stream.piece("Half");
    await app.settle();
    stream[end]();
    await app.settle();
    expect(app.texts("Transcript")).toEqual([
      "Hello",
      "Half",
      "The reply was cut off: the connection closed before it was complete.",
      "Retry",
    ]);
  }
});

test("a reply goes on in its conversation while another one is on screen", async () => {
  const app = await launch();
  const first = await ask(app, "One");
  const ops = await app.during(() => app.choose("New Chat"));
  expect(app.page().textsUnder(0)).toContain("Ask something to start.");
  expect(app.has("Transcript")).toBe(false);
  expect(ops).toContainEqual({
    op: "focus",
    id: app.labelled("Message"),
    focused: true,
  });
  const second = await ask(app, "Two");
  first.piece("First");
  first.finish();
  second.piece("Second");
  await app.settle();
  expect(app.texts("Transcript")).toEqual(["Two", "Second"]);
  await app.choose("Stop");
  expect(app.requests.map(({ signal }) => signal.aborted)).toEqual([
    false,
    true,
  ]);
  await app.click("One");
  expect(app.texts("Transcript")).toEqual(["One", "First"]);
});

test("the main action of the window and of each sheet is its accent button, and the others are the Mac's grey", async () => {
  const app = await launch();
  await app.type("Message", "Hello");
  expect(app.face("Send")).toBe("accent");
  expect(app.face("New Chat")).toBe("fill");
  await app.press("Send");
  expect(app.face("Stop")).toBe("fill");
  await app.press("Stop");
  expect(app.face("Retry")).toBe("fill");
  await app.choose("Settings…");
  expect(app.face("Done")).toBe("accent");
  expect(app.face("Show API key")).toBe("fill");
  await app.press("Done");
  await app.dismissed("Settings");
  await app.doubleClick("Hello");
  expect(app.face("Rename")).toBe("accent");
  expect(app.face("Cancel")).toBe("fill");
});

test("every colour of a conversation is a name or a pair", async () => {
  const app = await launch({ persistent: false });
  await converse(app, "Hello", "Hi");
  const stream = await ask(app, "Again");
  stream.event("error", { error: { message: "Overloaded" } });
  await app.settle();
  const { kinds, nodes, under } = app.page();
  // What a Button draws in each state is its own matter.
  const buttons = new Set(
    nodes
      .filter((id) => kinds.get(id)?.view?.accessibility?.role === "button")
      .flatMap(under),
  );
  const looks = nodes.flatMap((id) => {
    if (buttons.has(id)) return [];
    const kind = kinds.get(id);
    const { background, color } = kind?.view?.style ?? kind?.text?.style ?? {};
    return [background, color].filter((value) => value !== undefined);
  });
  // A pair has eight members and a plain colour four: the sidebar's and the notice's.
  const written = looks.filter((value) => typeof value !== "string");
  expect(written.map(({ length }) => length)).toEqual([8, 8]);
  expect(looks).toEqual(expect.arrayContaining(["fill", "destructive"]));
});

test("a message, its failure and an empty conversation are named by what they are", async () => {
  const app = await launch();
  const style = (text: string) => {
    const { kinds, nodes, children } = app.page();
    const raw = nodes.find((id) => kinds.get(id)?.raw === text);
    const found = nodes.find((id) => raw && children(id).includes(raw));
    return kinds.get(found ?? -1)?.text?.style;
  };
  expect(style("Ask something to start.")?.color).toBe("secondary_label");
  const stream = await ask(app, "Hello");
  expect(app.page().kinds.get(app.labelled("You"))?.view?.style).toMatchObject({
    background: "fill",
  });
  stream.event("error", { error: { message: "Overloaded" } });
  await app.settle();
  expect(style("Overloaded")?.color).toBe("destructive");
  await app.press("Retry");
  await app.press("Stop");
  expect(style("Stopped.")?.color).toBe("secondary_label");
});

test("Return closes the settings from each of their fields, and does nothing while a name is blank", async () => {
  const app = await launch();
  await converse(app, "Hello", "Hi");
  for (const field of ["Address", "Model", "API key"]) {
    await app.choose("Settings…");
    await app.enter(field);
    // Throws unless the sheet has closed.
    await app.choose("Rename…");
    await app.press("Cancel");
  }
  await app.choose("Rename…");
  await app.type("Name", " ");
  await expect(app.enter("Name")).rejects.toThrow("Enter does nothing in Name");
  // Declared also while disabled, so that Return presses no other button instead.
  expect(
    app.page().kinds.get(app.labelled("Rename"))?.view?.default_action,
  ).toBe(true);
});

test("every field draws the Mac's frame and has no box of its own", async () => {
  const app = await launch();
  await converse(app, "Hello", "Hi");
  const framed = (label: string) =>
    app.page().kinds.get(app.labelled(label))?.text_input?.frame;
  expect(framed("Message")).toBe(true);
  await app.choose("Settings…");
  for (const label of ["Address", "Model", "API key"])
    expect(framed(label)).toBe(true);
  await app.press("Done");
  await app.choose("Rename…");
  expect(framed("Name")).toBe(true);
});

test("the sidebar holds its width, so the chat takes what the window gains and loses", async () => {
  const app = await launch();
  const panes = [...app.page().kinds.values()].flatMap(
    (kind) => kind.view?.split_pane ?? [],
  );
  // 250 is what a pane without a priority has, and its wire leaves out.
  expect(panes.map(({ priority }) => priority ?? 250)).toEqual([260, 250]);
});

test("the title of the selected conversation is white on its blue row", async () => {
  const app = await launch();
  await converse(app, "Hello", "Hi");
  const { kinds, under } = app.page();
  const titles = under(app.labelled("Conversations")).flatMap(
    (id) => kinds.get(id)?.text ?? [],
  );
  expect(titles.map(({ selected_style }) => selected_style)).toEqual([
    { color: "selected_label" },
  ]);
});

test("away from the end, Jump to latest appears and goes there", async () => {
  const app = await launch();
  await converse(app, "Hello", "Hi");
  expect(app.has("Jump to latest")).toBe(false);
  const atEnd = async (at_end: boolean) => {
    app.realm.event({
      node: app.labelled("Transcript"),
      kind: "at_end_change",
      at_end,
      priority: "continuous",
    });
    await app.settle();
  };
  await atEnd(false);
  expect(app.face("Jump to latest")).toBe("accent");
  // That face is translucent while the window is not key, and it floats over text.
  expect(app.behind("Jump to latest")).toEqual({
    background: "window_background",
    border_radius: 6,
  });
  await app.press("Jump to latest");
  expect(app.realm.batches.at(-1)?.ops).toEqual([
    { op: "scroll_list", id: app.labelled("Transcript"), end: true },
  ]);
  await atEnd(true);
  expect(app.has("Jump to latest")).toBe(false);
});

test("a long conversation mounts its last messages and no other", async () => {
  const messages = Array.from({ length: 400 }, (_, index) => ({
    id: `message-${index}`,
    role: index % 2 === 0 ? "user" : "assistant",
    text: `Message ${index}`,
    status: "done",
    note: "",
  }));
  const chat = JSON.stringify({ title: "Long", asked: 1, messages });
  const app = await launch({ store: new Map([["chat/long", chat]]) });
  const ops = await app.during(() => app.click("Long"));
  expect(app.texts("Transcript")).toEqual(
    messages.slice(-10).map(({ text }) => text),
  );
  expect(ops.length).toBeLessThan(150);
  expectQuiet(app.realm);
});

test("a new question shows the end of the transcript", async () => {
  const app = await launch();
  await converse(app, "Hello", "Hi");
  const ops = await app.during(() => ask(app, "Again"));
  expect(ops).toContainEqual({
    op: "scroll_list",
    id: app.labelled("Transcript"),
    end: true,
  });
});

test("a conversation is renamed in a sheet, from the menu bar, a double-click or a right click", async () => {
  const app = await launch();
  await converse(app, "Hello", "Hi");
  const ways: [string, () => Promise<void>][] = [
    ["One", () => app.choose("Rename…")],
    ["Two", () => app.doubleClick("One")],
    [
      "Three",
      async () => {
        await app.rightClick("Two");
        await app.press("Rename…");
      },
    ],
  ];
  for (const [title, open] of ways) {
    await open();
    expect(app.focused()).toBe("Name");
    await app.type("Name", title);
    await app.enter("Name");
    expect(app.titles()).toEqual([title]);
    expect(app.focused()).toBe("Message");
    expect([...app.store.values()].join()).toContain(`"title":"${title}"`);
    await app.dismissed("Rename Conversation");
  }
  await app.choose("Rename…");
  await app.press("Cancel");
  expect(app.titles()).toEqual(["Three"]);
  expectQuiet(app.realm);
});

test("a conversation is deleted only once the alert is confirmed, and its reply is stopped", async () => {
  const app = await launch();
  await ask(app, "Hello");
  await app.choose("Delete…");
  expect(app.alerts.at(-1)?.request).toMatchObject({
    title: "Delete “Hello”?",
    buttons: [
      { text: "Cancel", style: "cancel" },
      { text: "Delete", style: "destructive" },
    ],
  });
  await app.answerAlert("Cancel");
  expect(app.titles()).toEqual(["Hello"]);
  await app.choose("Delete…");
  await app.answerAlert("Delete");
  expect(app.titles()).toEqual([]);
  expect(app.request().signal.aborted).toBe(true);
  expect(app.store.size).toBe(0);
  expectQuiet(app.realm);
});

test("conversations and settings are there after a restart, and a reply that was arriving has stopped", async () => {
  const app = await launch();
  await converse(app, "Hello", "Hi");
  await app.choose("Settings…");
  await app.type("Model", "another-model");
  await app.press("Done");
  expect(app.focused()).toBe("Message");
  await app.choose("New Chat");
  const stream = await ask(app, "Two");
  stream.piece("Lost");
  await app.settle();

  const next = await launch({ store: app.store });
  expect(next.titles()).toEqual(["Two", "Hello"]);
  expect(next.has("Transcript")).toBe(false);
  await next.click("Two");
  expect(next.texts("Transcript")).toEqual(["Two", "Stopped.", "Retry"]);
  await next.choose("New Chat");
  await ask(next, "Three");
  expect(field(next.request().body, "model")).toBe("another-model");

  const stored = JSON.parse(
    [...app.store].find(([, value]) => value.includes("Two"))?.[1] ?? "{}",
  );
  expect(field(stored, "messages")).toMatchObject([
    { text: "Two" },
    { text: "", status: "arriving" },
  ]);
});

test("storage is written when a reply starts and ends, not for each piece", async () => {
  const app = await launch();
  const stream = await ask(app, "Hello");
  const started = [...app.store];
  stream.piece("Half");
  await app.settle();
  expect([...app.store]).toEqual(started);
  stream.finish();
  await app.settle();
  expect([...app.store.values()].join()).toContain("Half");
});

test("a store that refuses a change says so, and takes it at the next one", async () => {
  const app = await launch();
  app.refuseStorage(Object.assign(new Error("full"), { code: "storage_full" }));
  await converse(app, "Hello", "Hi");
  const notice =
    "The app’s storage is full, so the latest changes are not kept. Delete a conversation to make room.";
  const shown = () => app.page().textsUnder(0);
  expect(shown()).toContain(notice);
  app.refuseStorage(undefined);
  await converse(app, "Again", "Sure");
  expect(shown()).not.toContain(notice);
  expect([...app.store.values()].join()).toContain("Sure");
  expectQuiet(app.realm);
});

test("a store that does not reach the disk is announced from the start", async () => {
  const notice =
    "Conversations are not kept after you quit: another copy of this app may be open.";
  const shown = async (persistent: boolean) =>
    (await launch({ persistent })).page().textsUnder(0).includes(notice);
  expect(await shown(false)).toBe(true);
  expect(await shown(true)).toBe(false);
});

test("what storage holds that the app did not write is passed over", async () => {
  const store = new Map([
    ["chat/a", "not JSON"],
    ["chat/b", "{}"],
    ["settings", "[]"],
    ["chat/c", JSON.stringify({ title: "Kept", asked: 1, messages: [7] })],
  ]);
  const app = await launch({ store });
  expect(app.titles()).toEqual(["Kept"]);
  expectQuiet(app.realm);
});

test("quitting asks only while a reply arrives, and Quit keeps what came until the answer", async () => {
  const app = await launch();
  expect(app.quit.listening()).toBe(false);
  const stream = await ask(app, "Hello");
  stream.piece("One");
  await app.settle();
  expect(app.quit.listening()).toBe(true);

  const refused = await app.askToQuit();
  await app.answerAlert("Cancel");
  expect(refused.answer).toEqual({ quit: false });

  const agreed = await app.askToQuit();
  stream.piece(" two");
  await app.settle();
  await app.answerAlert("Quit");
  expect(agreed.answer).toEqual({ quit: true });
  const next = await launch({ store: app.store });
  expect([...next.store.values()].join()).toContain("One two");

  stream.finish();
  await app.settle();
  expect(app.quit.listening()).toBe(false);
});

test("the API key goes into the request's header and nowhere else", async () => {
  const app = await launch();
  const key = "sk-secret";
  await app.choose("Settings…");
  expect(app.texts("Settings").join()).toContain("kept in memory only");
  await app.type("API key", key);
  // The key is in the same sheet, and this is stored.
  await app.type("Model", "another-model");
  await app.press("Done");
  await app.type("Message", "Hello");
  await app.enter("Message");
  expect(app.request().headers.get("x-api-key")).toBe(key);
  app.request().respond(
    new Response(
      JSON.stringify({
        type: "error",
        error: { type: "authentication_error", message: "invalid x-api-key" },
      }),
      { status: 401 },
    ),
  );
  await app.settle();
  expect(app.texts("Transcript")).toContain("invalid x-api-key (HTTP 401)");
  expect(JSON.stringify(app.request().body)).not.toContain(key);
  expect(JSON.stringify([...app.store])).not.toContain(key);
  const { errors, warnings, caught } = app.realm;
  expect([errors, warnings, caught]).toEqual([[], [], []]);
});

test("the key is hidden until Show, and hidden again when the sheet opens next", async () => {
  const app = await launch();
  const secure = () =>
    app.page().kinds.get(app.labelled("API key"))?.text_input?.secure === true;
  await app.choose("Settings…");
  expect(secure()).toBe(true);
  const ops = await app.during(() => app.press("Show API key"));
  expect(secure()).toBe(false);
  // The click left the focus in the field, so the app asks for none.
  expect(ops.filter(({ op }) => op === "focus")).toEqual([]);
  await app.press("Done");
  await app.dismissed("Settings");
  await app.choose("Settings…");
  expect(secure()).toBe(true);
});

test("a change between Light and Dark is native's alone: the app sends nothing", async () => {
  const app = await launch({ persistent: false });
  const stream = await ask(app, "Hello");
  stream.piece("Half");
  stream.close();
  await app.settle();
  await app.choose("Settings…");
  const ops = await app.during(async () => {
    app.realm.publish({ color_scheme: "dark" });
    await app.settle();
    app.realm.publish({ color_scheme: "light" });
    await app.settle();
  });
  expect(ops).toEqual([]);
  expectQuiet(app.realm);
});
