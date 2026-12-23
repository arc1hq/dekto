import { isDektoError, Storage } from "@dekto/core";
import { at, textAt } from "./json.js";
import {
  type Chat,
  DEFAULT_SETTINGS,
  type Message,
  NO_MESSAGES,
  type State,
} from "./state.js";

// One key for each conversation, so that a change writes one of them and not all.
const CHAT = "chat/";
const SETTINGS = "settings";

/** The JSON under `key`, or undefined when there is none or it is not JSON. */
function read(key: string): unknown {
  try {
    return JSON.parse(Storage.getItem(key) ?? "null");
  } catch {
    return undefined;
  }
}

function readMessage(value: unknown): Message[] {
  const id = textAt(value, "id");
  const role = at(value, "role");
  const status = at(value, "status");
  if (id === "" || (role !== "user" && role !== "assistant")) return [];
  return [
    {
      id,
      role,
      text: textAt(value, "text"),
      // A reply that was arriving when the app ended has stopped.
      status: status === "done" || status === "failed" ? status : "stopped",
      note: textAt(value, "note"),
    },
  ];
}

/** The state of a launch: what was stored, with a new conversation on screen. */
export function load(): State {
  const chats: Chat[] = [];
  const messages: Record<string, readonly Message[]> = {};
  for (const key of Storage.getAllKeys()) {
    if (!key.startsWith(CHAT)) continue;
    const stored = read(key);
    const list = at(stored, "messages");
    const asked = at(stored, "asked");
    // Not what this app writes. It stays in the store and is not shown.
    if (!Array.isArray(list) || typeof asked !== "number") continue;
    const id = key.slice(CHAT.length);
    chats.push({ id, title: textAt(stored, "title"), asked });
    messages[id] = list.flatMap(readMessage);
  }
  const settings = read(SETTINGS);
  return {
    chats: chats.sort((one, other) => other.asked - one.asked),
    messages,
    drafts: {},
    selected: "",
    settings: {
      address: textAt(settings, "address") || DEFAULT_SETTINGS.address,
      model: textAt(settings, "model") || DEFAULT_SETTINGS.model,
    },
    apiKey: "",
    sheet: null,
    renaming: { chat: "", title: "" },
  };
}

/** What the store holds of one conversation: the very objects that were written. */
interface Saved {
  readonly chat: Chat;
  readonly messages: readonly Message[];
}

/** Writes what changed since the last call. */
export class Saver {
  readonly #saved = new Map<string, Saved>();
  #settings: State["settings"];

  /** `state` is what `load` gave, so nothing of it needs writing. */
  constructor(state: State) {
    this.#settings = state.settings;
    for (const chat of state.chats)
      this.#saved.set(chat.id, {
        chat,
        messages: state.messages[chat.id] ?? NO_MESSAGES,
      });
  }

  /**
   * Makes the store hold `state`. A reply is written when it starts and when it ends, and
   * with `pieces` also what has arrived of it. Returns why it could not, "" when it could;
   * the next call tries again.
   */
  save(state: State, pieces = false): string {
    try {
      for (const chat of state.chats) {
        const messages = state.messages[chat.id] ?? NO_MESSAGES;
        const saved = this.#saved.get(chat.id);
        const last = messages.at(-1);
        const grew =
          last?.status === "arriving" && saved?.messages.at(-1)?.id === last.id;
        if (
          saved?.chat === chat &&
          (saved.messages === messages || (grew && !pieces))
        )
          continue;
        Storage.setItem(CHAT + chat.id, JSON.stringify({ ...chat, messages }));
        this.#saved.set(chat.id, { chat, messages });
      }
      const kept = new Set(state.chats.map(({ id }) => id));
      for (const id of [...this.#saved.keys()])
        if (!kept.has(id)) {
          Storage.removeItem(CHAT + id);
          this.#saved.delete(id);
        }
      if (state.settings !== this.#settings) {
        Storage.setItem(SETTINGS, JSON.stringify(state.settings));
        this.#settings = state.settings;
      }
      return "";
    } catch (error) {
      return isDektoError(error) && error.code === "storage_full"
        ? "The app’s storage is full, so the latest changes are not kept. Delete a conversation to make room."
        : `The latest changes are not kept: ${textAt(error, "message")}`;
    }
  }
}
