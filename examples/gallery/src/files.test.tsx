import { expect, test } from "vitest";
import type {
  DialogMember,
  FilesMember,
  HostApiErrorCode,
} from "../../../packages/dekto/src/host.js";
import type { Batch } from "../../../packages/dekto/src/protocol.js";
import {
  cardBody,
  compileGallery,
  createGalleryRealm,
  creates,
  expectQuiet,
  galleryCard,
  pressCardButton,
  settleGallery,
  windowOps,
} from "./gallery.test-helper.js";

// Card 49 drives the production `Dialogs`, `useDialogs` and `Files` facades; native is
// the host's `dialog` and `files` members, faked here, so every request below is the one
// the facades really send. No panel shows and no file is touched.
const script = await compileGallery();

const TITLE = "49 · Files";
/** The heading of the card's secondary window, which `galleryCard` reads as a card. */
const WINDOW = "Files window";
const TEXT_OPEN = {
  op: "open",
  files: true,
  folders: false,
  multiple: false,
  types: ["txt", "md", "dekto"],
  writable: false,
};
const SAVE = { op: "save", defaultName: "Gallery note", types: ["txt"] };
const NOTE_1 =
  "Dekto gallery note, save 1.\nCard 49 wrote this file; Save again replaces it.\n";
const NOTE_2 = NOTE_1.replace("save 1", "save 2");

/** How native answers one request: a value, a refusal with a code, or not yet. */
type Answer =
  | { readonly resolve: unknown }
  | { readonly reject: HostApiErrorCode }
  | "hold";

/** A held request's settlement, which the test performs. */
interface Held {
  resolve(value: unknown): void;
  reject(code: HostApiErrorCode): void;
}

interface HostOptions {
  /** Whether the host has the members; a runner before host interface 9 has neither. */
  readonly members?: boolean;
  /** Native's answers to the dialog requests, in order. */
  readonly dialog?: readonly Answer[];
  /** Native's answers to the files requests, in order. */
  readonly files?: readonly Answer[];
}

/** A rejection as native makes one: an Error with its own `code`. */
const refusal = (code: HostApiErrorCode) =>
  Object.assign(new Error(`native: ${code}`), { code });

/** A file entry as native reports picks and listed entries. */
const entry = (handle: number, name: string, kind = "file") => ({
  handle,
  name,
  kind,
  path: null,
});

/**
 * The production gallery on a host whose `dialog` and `files` members record each
 * request and answer the next of `options`' answers for that member. A request with no
 * answer left fails the test.
 */
async function gallery(options: HostOptions = {}) {
  const dialogs: unknown[] = [];
  const files: unknown[] = [];
  const held: Held[] = [];
  const answerer = (log: unknown[], answers: readonly Answer[] = []) => {
    const queue = [...answers];
    return (request: unknown) => {
      log.push(request);
      const answer = queue.shift();
      if (answer === undefined) throw new Error("No answer left for request");
      if (answer === "hold")
        return new Promise((resolve, reject) => {
          held.push({ resolve, reject: (code) => reject(refusal(code)) });
        });
      if ("reject" in answer) return Promise.reject(refusal(answer.reject));
      return Promise.resolve(answer.resolve);
    };
  };
  const realm = createGalleryRealm(script, {
    services: () =>
      options.members === false
        ? {}
        : {
            // One implementation serves every overload of each member's signature.
            dialog: answerer(dialogs, options.dialog) as DialogMember,
            files: answerer(files, options.files) as FilesMember,
          },
  });
  await settleGallery(realm);
  const settle = () => settleGallery(realm);
  return {
    realm,
    dialogs,
    files,
    held,
    /** The card's texts below its title and caption. */
    shown: () => cardBody(realm.batches, TITLE),
    /** Presses `label` in the card, or in the secondary window with `inWindow`. */
    async press(label: string, inWindow = false) {
      pressCardButton(realm, inWindow ? WINDOW : TITLE, label);
      await settle();
    },
    settle,
  };
}

/** The card's lines before anything was asked. */
const NOTHING_YET = [
  "Text file: none",
  "Images: none",
  "Saved: none",
  "Folder: none",
  "Files window: closed",
  "Last result: none",
  "Last error: none",
];

/** `NOTHING_YET` with the lines that start like the given ones replaced. */
function shownWith(...lines: string[]): string[] {
  const shown = [...NOTHING_YET];
  for (const line of lines) {
    const label = line.slice(0, line.indexOf(":") + 1);
    const at = shown.findIndex((each) => each.startsWith(label));
    if (at < 0) throw new Error(`No line ${label}`);
    shown[at] = line;
  }
  return shown;
}

/** The dropped-file handles of the Images created in `batches`, in creation order. */
function imageHandles(batches: readonly Batch[]): (number | undefined)[] {
  return creates({ batches }).flatMap((op) =>
    op.kind.image ? [op.kind.image.source.value.dropped] : [],
  );
}

test("on mount the card asks native for nothing and every line says none", async () => {
  const runtime = await gallery();
  expect(runtime.dialogs).toEqual([]);
  expect(runtime.files).toEqual([]);
  expect(runtime.shown()).toEqual(NOTHING_YET);
  expectQuiet(runtime.realm);
});

test("Open text file asks the main window for one text file, reads it as text and shows its first lines", async () => {
  const runtime = await gallery({
    dialog: [{ resolve: [entry(3, "notes.md")] }],
    files: [{ resolve: "one\ntwo\nthree\nfour\n" }],
  });
  await runtime.press("Open text file…");
  expect(runtime.dialogs).toEqual([{ root: 0, ...TEXT_OPEN }]);
  expect(runtime.files).toEqual([{ op: "read", handle: 3, text: true }]);
  expect(runtime.shown()).toEqual([
    "Text file: notes.md · 19 characters",
    "one\ntwo\nthree",
    ...shownWith("Last result: opened notes.md").slice(1),
  ]);
  expectQuiet(runtime.realm);
});

test.each([
  "Open text file…",
  "Open images…",
  "Save As…",
  "Save again",
  "Open folder…",
])("%s cancelled shows cancelled and touches no file", async (label) => {
  const runtime = await gallery({ dialog: [{ resolve: null }] });
  await runtime.press(label);
  expect(runtime.dialogs).toHaveLength(1);
  expect(runtime.files).toEqual([]);
  expect(runtime.shown()).toEqual(shownWith("Last result: cancelled"));
  expectQuiet(runtime.realm);
});

test("the preview of a one-line file stops at 300 characters, never halving a character at the cut", async () => {
  const line = `${"x".repeat(299)}\u{1F600}${"y".repeat(2_000_000)}`;
  const runtime = await gallery({
    dialog: [
      { resolve: [entry(3, "long.txt")] },
      { resolve: [entry(4, "long.txt")] },
    ],
    files: [{ resolve: line }, { resolve: `${"z".repeat(400)}\nnext` }],
  });
  await runtime.press("Open text file…");
  expect(runtime.shown().slice(0, 2)).toEqual([
    "Text file: long.txt · 2000301 characters",
    "x".repeat(299),
  ]);
  await runtime.press("Open text file…");
  expect(runtime.shown()[1]).toBe("z".repeat(300));
  expectQuiet(runtime.realm);
});

test("a text file native cannot decode shows invalid_utf8 and no preview", async () => {
  const runtime = await gallery({
    dialog: [{ resolve: [entry(3, "photo.dekto")] }],
    files: [{ reject: "invalid_utf8" }],
  });
  await runtime.press("Open text file…");
  expect(runtime.shown()).toEqual(shownWith("Last error: invalid_utf8"));
  expectQuiet(runtime.realm);
});

test("Open images asks for several images and shows each pick as an Image of its handle", async () => {
  const runtime = await gallery({
    dialog: [{ resolve: [entry(5, "a.png"), entry(6, "b.jpg")] }],
  });
  const before = runtime.realm.batches.length;
  await runtime.press("Open images…");
  expect(runtime.dialogs).toEqual([
    {
      root: 0,
      op: "open",
      files: true,
      folders: false,
      multiple: true,
      types: ["png", "jpg", "jpeg"],
      writable: false,
    },
  ]);
  expect(imageHandles(runtime.realm.batches.slice(before))).toEqual([5, 6]);
  expect(runtime.shown()).toEqual(
    shownWith("Images: a.png, b.jpg", "Last result: picked 2 images"),
  );
  expectQuiet(runtime.realm);
});

test("an image that fails to load shows its code", async () => {
  const runtime = await gallery({ dialog: [{ resolve: [entry(5, "a.png")] }] });
  await runtime.press("Open images…");
  const image = creates(runtime.realm).find(
    (op) => op.kind.image?.source.value.dropped === 5,
  );
  if (!image?.kind.image) throw new Error("No image for handle 5");
  runtime.realm.event({
    node: image.id,
    kind: "image_error",
    request: image.kind.image.source.request,
    code: "unsupported_format",
    priority: "default",
  });
  expect(runtime.shown().at(-1)).toBe("Last error: unsupported_format");
  expectQuiet(runtime.realm);
});

test("Save As writes a note to the target, reads it back, and Save again writes the next note to the same target", async () => {
  const target = { handle: 9, name: "Gallery note.txt", path: null };
  const runtime = await gallery({
    dialog: [{ resolve: target }],
    files: [
      { resolve: undefined },
      { resolve: NOTE_1 },
      { resolve: undefined },
      { resolve: NOTE_2 },
    ],
  });
  await runtime.press("Save As…");
  expect(runtime.dialogs).toEqual([{ root: 0, ...SAVE }]);
  expect(runtime.files).toEqual([
    { op: "write", handle: 9, text: NOTE_1 },
    { op: "read", handle: 9, text: true },
  ]);
  expect(runtime.shown()).toEqual(
    shownWith(
      'Saved: Gallery note.txt · save 1 · read back "Dekto gallery note, save 1."',
      "Last result: saved Gallery note.txt",
    ),
  );
  await runtime.press("Save again");
  expect(runtime.dialogs).toHaveLength(1);
  expect(runtime.files.slice(2)).toEqual([
    { op: "write", handle: 9, text: NOTE_2 },
    { op: "read", handle: 9, text: true },
  ]);
  expect(runtime.shown()[2]).toBe(
    'Saved: Gallery note.txt · save 2 · read back "Dekto gallery note, save 2."',
  );
  expectQuiet(runtime.realm);
});

test("Save again with no target yet asks where to save first", async () => {
  const runtime = await gallery({
    dialog: [{ resolve: { handle: 4, name: "x.txt", path: null } }],
    files: [{ resolve: undefined }, { resolve: NOTE_1 }],
  });
  await runtime.press("Save again");
  expect(runtime.dialogs).toEqual([{ root: 0, ...SAVE }]);
  expect(runtime.files[0]).toEqual({ op: "write", handle: 4, text: NOTE_1 });
  expect(runtime.shown().at(-2)).toBe("Last result: saved x.txt");
  expectQuiet(runtime.realm);
});

test("a write native refuses shows its code and reads nothing back", async () => {
  const runtime = await gallery({
    dialog: [{ resolve: { handle: 4, name: "x.txt", path: null } }],
    files: [{ reject: "io_failed" }],
  });
  await runtime.press("Save As…");
  expect(runtime.files).toEqual([{ op: "write", handle: 4, text: NOTE_1 }]);
  expect(runtime.shown()).toEqual(shownWith("Last error: io_failed"));
  expectQuiet(runtime.realm);
});

test("Open folder picks one folder, lists it, shows its total and the first four of its images", async () => {
  const runtime = await gallery({
    dialog: [{ resolve: [entry(11, "Pictures", "directory")] }],
    files: [
      {
        resolve: {
          total: 40,
          entries: [
            entry(12, "a.png"),
            entry(13, "b.JPG"),
            entry(14, "c.txt"),
            entry(15, "d.jpeg"),
            entry(16, "e.png", "directory"),
            entry(17, "f.png"),
            entry(18, "g.jpg"),
          ],
        },
      },
    ],
  });
  const before = runtime.realm.batches.length;
  await runtime.press("Open folder…");
  expect(runtime.dialogs).toEqual([
    {
      root: 0,
      op: "open",
      files: false,
      folders: true,
      multiple: false,
      types: [],
      writable: false,
    },
  ]);
  expect(runtime.files).toEqual([{ op: "list", handle: 11 }]);
  expect(imageHandles(runtime.realm.batches.slice(before))).toEqual([
    12, 13, 15, 17,
  ]);
  expect(runtime.shown()).toEqual(
    shownWith(
      "Folder: Pictures · 40 entries · 5 images",
      "Last result: listed Pictures",
    ),
  );
  expectQuiet(runtime.realm);
});

test("Open two at once: native refuses the second as busy while the first panel is up, and the first still lands", async () => {
  const runtime = await gallery({
    dialog: ["hold", { reject: "busy" }],
    files: [{ resolve: "first" }],
  });
  await runtime.press("Open two at once");
  expect(runtime.dialogs).toEqual([
    { root: 0, ...TEXT_OPEN },
    { root: 0, ...TEXT_OPEN },
  ]);
  expect(runtime.shown()).toEqual(shownWith("Last error: busy"));
  runtime.held[0]?.resolve([entry(3, "first.txt")]);
  await runtime.settle();
  expect(runtime.shown()).toEqual([
    "Text file: first.txt · 5 characters",
    "first",
    ...shownWith("Last result: opened first.txt", "Last error: busy").slice(1),
  ]);
  expectQuiet(runtime.realm);
});

test("on a runner without the members Open text file, Save As and Open folder each show unavailable", async () => {
  for (const label of ["Open text file…", "Save As…", "Open folder…"]) {
    const runtime = await gallery({ members: false });
    await runtime.press(label);
    expect(runtime.shown()).toEqual(shownWith("Last error: unavailable"));
    expectQuiet(runtime.realm);
  }
});

test("the files window's buttons sheet their panels on it, and the card's on the main window", async () => {
  const runtime = await gallery({
    dialog: [
      { resolve: [entry(3, "here.txt")] },
      { resolve: null },
      { resolve: null },
    ],
    files: [{ resolve: "here\n" }],
  });
  const before = runtime.realm.batches.length;
  await runtime.press("Show or close files window");
  expect(windowOps(...runtime.realm.batches.slice(before))).toEqual([
    {
      op: "open_window",
      root: 1,
      window: expect.objectContaining({ width: 380, height: 180 }),
    },
  ]);
  expect(runtime.shown()).toEqual(shownWith("Files window: open"));
  await runtime.press("Open text file here…", true);
  await runtime.press("Save As here…", true);
  await runtime.press("Open text file…");
  expect(runtime.dialogs).toEqual([
    { root: 1, ...TEXT_OPEN },
    { root: 1, ...SAVE },
    { root: 0, ...TEXT_OPEN },
  ]);
  expect(runtime.shown()[0]).toBe("Text file: here.txt · 5 characters");
  expectQuiet(runtime.realm);
});

test("closing the files window with its panel up shows window_closed in the card", async () => {
  const runtime = await gallery({ dialog: ["hold"] });
  await runtime.press("Show or close files window");
  await runtime.press("Open text file here…", true);
  expect(runtime.dialogs).toEqual([{ root: 1, ...TEXT_OPEN }]);
  const before = runtime.realm.batches.length;
  await runtime.press("Show or close files window");
  expect(windowOps(...runtime.realm.batches.slice(before))).toEqual([
    { op: "close_window", root: 1 },
  ]);
  // Native ends the panel of a window that closed and rejects its request.
  runtime.held[0]?.reject("window_closed");
  await runtime.settle();
  expect(runtime.shown()).toEqual(shownWith("Last error: window_closed"));
  expect(runtime.files).toEqual([]);
  expectQuiet(runtime.realm);
});

test("the files window's close button closes it", async () => {
  const runtime = await gallery();
  await runtime.press("Show or close files window");
  const before = runtime.realm.batches.length;
  runtime.realm.event({ node: 1, kind: "request_close", priority: "discrete" });
  expect(windowOps(...runtime.realm.batches.slice(before))).toEqual([
    { op: "close_window", root: 1 },
  ]);
  expect(galleryCard(runtime.realm.batches, TITLE).texts).toContain(
    "Files window: closed",
  );
  expectQuiet(runtime.realm);
});
