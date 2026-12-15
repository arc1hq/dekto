import type { Turn } from "./messages.js";

export interface Message {
  readonly id: string;
  readonly role: Turn["role"];
  readonly text: string;
  readonly status: "done" | "arriving" | "stopped" | "failed";
  /** Why a reply failed, or what else to know about it; "" for nothing. */
  readonly note: string;
}

export interface Chat {
  readonly id: string;
  readonly title: string;
  /** When its last question was asked, in milliseconds since 1970. */
  readonly asked: number;
}

/** What is kept between launches beside the conversations. */
export interface Settings {
  readonly address: string;
  readonly model: string;
}

export interface State {
  /** The newest question first. */
  readonly chats: readonly Chat[];
  /** Apart from `chats`, so that a piece of a reply changes nothing the sidebar shows. */
  readonly messages: Readonly<Record<string, readonly Message[]>>;
  /** What is typed but not sent, by conversation. */
  readonly drafts: Readonly<Record<string, string>>;
  /** The conversation on screen; "" is a new one, which its first question creates. */
  readonly selected: string;
  readonly settings: Settings;
  /** In memory only: Dekto has no keychain API, and its storage is a plain file. */
  readonly apiKey: string;
  readonly sheet: "settings" | "rename" | null;
  /** The conversation the rename sheet is for. It stays while the sheet fades out. */
  readonly renaming: { readonly chat: string; readonly title: string };
}

export type Action =
  | {
      readonly type: "send";
      readonly chat: string;
      readonly question: Message;
      readonly reply: string;
      readonly now: number;
    }
  | { readonly type: "retry"; readonly chat: string; readonly reply: string }
  | {
      readonly type: "piece";
      readonly chat: string;
      readonly reply: string;
      readonly text: string;
    }
  | {
      readonly type: "finish";
      readonly chat: string;
      readonly reply: string;
      readonly status: "done" | "stopped" | "failed";
      readonly note: string;
    }
  | { readonly type: "select"; readonly chat: string }
  | { readonly type: "draft"; readonly text: string }
  | { readonly type: "delete"; readonly chat: string }
  | { readonly type: "askName"; readonly chat: string }
  | { readonly type: "typeName"; readonly title: string }
  | { readonly type: "rename" }
  | { readonly type: "showSettings" }
  | { readonly type: "closeSheet" }
  | { readonly type: "settings"; readonly change: Partial<Settings> }
  | { readonly type: "apiKey"; readonly apiKey: string };

/** How many conversations are kept. One more drops the oldest. */
export const MAX_CHATS = 100;

/** The most characters of a first question that name its conversation. */
const MAX_TITLE = 60;

export const DEFAULT_SETTINGS: Settings = {
  address: "http://127.0.0.1:4117",
  model: "claude-opus-5-5",
};

export const NO_MESSAGES: readonly Message[] = [];

/** The reply still arriving in `messages`, if there is one. It is always the last message. */
export function arriving(messages: readonly Message[]): Message | undefined {
  const last = messages.at(-1);
  return last?.status === "arriving" ? last : undefined;
}

/** What the API is told was said. It refuses an empty turn, as a reply stopped early is. */
export function turnsOf(messages: readonly Message[]): Turn[] {
  return messages
    .filter(({ text }) => text.trim() !== "")
    .map(({ role, text }) => ({ role, content: text }));
}

/** `messages` without the failed or stopped reply at their end, which a retry replaces. */
export function withoutLastReply(
  messages: readonly Message[],
): readonly Message[] {
  return messages.at(-1)?.role === "assistant"
    ? messages.slice(0, -1)
    : messages;
}

const titleOf = (question: string) =>
  Array.from(question.split("\n", 1)[0] ?? "")
    .slice(0, MAX_TITLE)
    .join("");

const newReply = (id: string): Message => ({
  id,
  role: "assistant",
  text: "",
  status: "arriving",
  note: "",
});

const without = <Value>(
  record: Readonly<Record<string, Value>>,
  dropped: string,
): Record<string, Value> =>
  Object.fromEntries(Object.entries(record).filter(([key]) => key !== dropped));

function withoutChat(state: State, chat: string): State {
  return {
    ...state,
    chats: state.chats.filter(({ id }) => id !== chat),
    messages: without(state.messages, chat),
    drafts: without(state.drafts, chat),
    selected: state.selected === chat ? "" : state.selected,
  };
}

/** `state` with its last message changed, or as it is once `reply` is no longer that one. */
function withReply(
  state: State,
  { chat, reply }: { readonly chat: string; readonly reply: string },
  change: (message: Message) => Message,
): State {
  const messages = state.messages[chat] ?? NO_MESSAGES;
  const last = arriving(messages);
  // The conversation was deleted, or the reply was stopped and asked for again.
  if (last?.id !== reply) return state;
  return {
    ...state,
    messages: {
      ...state.messages,
      [chat]: [...messages.slice(0, -1), change(last)],
    },
  };
}

export function reduce(state: State, action: Action): State {
  switch (action.type) {
    case "send": {
      const { chat, question, reply, now } = action;
      const known = state.chats.find(({ id }) => id === chat);
      const next: State = {
        ...state,
        chats: [
          {
            id: chat,
            title: known?.title ?? titleOf(question.text),
            asked: now,
          },
          ...state.chats.filter(({ id }) => id !== chat),
        ],
        messages: {
          ...state.messages,
          [chat]: [
            ...(state.messages[chat] ?? NO_MESSAGES),
            question,
            newReply(reply),
          ],
        },
        drafts: without(state.drafts, state.selected),
        selected: chat,
      };
      const oldest = next.chats
        .filter(({ id }) => !arriving(next.messages[id] ?? NO_MESSAGES))
        .at(-1);
      return next.chats.length > MAX_CHATS && oldest
        ? withoutChat(next, oldest.id)
        : next;
    }
    case "retry": {
      const messages = state.messages[action.chat] ?? NO_MESSAGES;
      return {
        ...state,
        messages: {
          ...state.messages,
          [action.chat]: [
            ...withoutLastReply(messages),
            newReply(action.reply),
          ],
        },
      };
    }
    case "piece":
      return withReply(state, action, (message) => ({
        ...message,
        text: message.text + action.text,
      }));
    case "finish":
      return withReply(state, action, (message) => ({
        ...message,
        status: action.status,
        note: action.note,
      }));
    case "select":
      return { ...state, selected: action.chat };
    case "draft":
      return {
        ...state,
        drafts: { ...state.drafts, [state.selected]: action.text },
      };
    case "delete":
      return withoutChat(state, action.chat);
    case "askName": {
      const chat = state.chats.find(({ id }) => id === action.chat);
      return chat
        ? {
            ...state,
            sheet: "rename",
            renaming: { chat: chat.id, title: chat.title },
          }
        : state;
    }
    case "typeName":
      return { ...state, renaming: { ...state.renaming, title: action.title } };
    case "rename": {
      const title = state.renaming.title.trim();
      return {
        ...state,
        sheet: null,
        chats: state.chats.map((chat) =>
          chat.id === state.renaming.chat && title !== ""
            ? { ...chat, title }
            : chat,
        ),
      };
    }
    case "showSettings":
      return { ...state, sheet: "settings" };
    case "closeSheet":
      return { ...state, sheet: null };
    case "settings":
      return { ...state, settings: { ...state.settings, ...action.change } };
    case "apiKey":
      return { ...state, apiKey: action.apiKey };
  }
}
