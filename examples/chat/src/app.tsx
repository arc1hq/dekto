import {
  Alert,
  type ListHandle,
  SplitView,
  Storage,
  StyleSheet,
  Text,
  useMenuBar,
  useQuitRequest,
  useWindowTitle,
  View,
  type ViewHandle,
} from "@dekto/core";
import {
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
} from "react";
import { Composer } from "./composer.js";
import { RenameSheet } from "./rename.js";
import { useReplies } from "./replies.js";
import { SettingsSheet } from "./settings.js";
import { Sidebar } from "./sidebar.js";
import {
  arriving,
  type Message,
  NO_MESSAGES,
  reduce,
  turnsOf,
  withoutLastReply,
} from "./state.js";
import { load, Saver } from "./store.js";
import { Transcript } from "./transcript.js";

const NOT_KEPT =
  "Conversations are not kept after you quit: another copy of this app may be open.";

/**
 * Where the two alerts have the button that goes ahead. Return presses Quit and never
 * Delete, which is destructive; Escape cancels in both.
 */
const DELETE = 1;
const QUIT = 0;

const styles = StyleSheet.create({
  window: { flex: 1 },
  split: { flex: 1, minWidth: 0, minHeight: 0 },
  notice: {
    paddingHorizontal: 20,
    paddingVertical: 8,
    fontSize: 12,
    backgroundColor: { light: "#fff4ce", dark: "#4a3d12" },
  },
});

export function App(): ReactNode {
  const [state, dispatch] = useReducer(reduce, undefined, load);
  const [saver] = useState(() => new Saver(state));
  const [problem, setProblem] = useState("");
  const [persistent] = useState(() => Storage.persistent);
  const replies = useReplies(dispatch);
  const composer = useRef<ViewHandle>(null);
  const transcript = useRef<ListHandle>(null);

  // What handlers that outlive a render read: an alert's answer, for one, comes after
  // more pieces have arrived.
  const latest = useRef(state);
  useLayoutEffect(() => {
    latest.current = state;
  }, [state]);

  useEffect(() => setProblem(saver.save(state)), [saver, state]);

  const { selected, sheet } = state;
  const messages = state.messages[selected] ?? NO_MESSAGES;
  const reply = arriving(messages);
  const draft = state.drafts[selected] ?? "";
  const title = state.chats.find(({ id }) => id === selected)?.title;
  useWindowTitle(title || "New Chat");

  const ask = (chat: string, id: string, earlier: readonly Message[]) =>
    replies.start({
      chat,
      reply: id,
      turns: turnsOf(earlier),
      settings: state.settings,
      apiKey: state.apiKey,
    });

  // A click on Send, Stop or Retry leaves the focus in the field by itself. One reached with
  // Tab would lose it: Send and Stop are one button, which ends up disabled, and Retry goes
  // away. So each of them gives the focus back to the field.
  const send = () => {
    const text = draft.trim();
    if (text === "" || reply) return;
    composer.current?.focus();
    const question: Message = {
      id: crypto.randomUUID(),
      role: "user",
      text,
      status: "done",
      note: "",
    };
    const chat = selected || crypto.randomUUID();
    const id = crypto.randomUUID();
    dispatch({ type: "send", chat, question, reply: id, now: Date.now() });
    ask(chat, id, [...messages, question]);
    transcript.current?.scrollToEnd();
  };

  const retry = () => {
    composer.current?.focus();
    const id = crypto.randomUUID();
    dispatch({ type: "retry", chat: selected, reply: id });
    ask(selected, id, withoutLastReply(messages));
  };

  const stop = () => {
    composer.current?.focus();
    if (!reply) return;
    replies.stop(selected);
    dispatch({
      type: "finish",
      chat: selected,
      reply: reply.id,
      status: "stopped",
      note: "",
    });
  };

  const select = useCallback((chat: string) => {
    dispatch({ type: "select", chat });
    if (chat === "") composer.current?.focus();
  }, []);

  const askName = useCallback(
    (chat: string) => dispatch({ type: "askName", chat }),
    [],
  );

  const askDelete = useCallback(
    async (chat: string) => {
      const found = latest.current.chats.find(({ id }) => id === chat);
      if (!found) return;
      const answer = await Alert.show(
        `Delete “${found.title}”?`,
        "You cannot undo this.",
        [
          { text: "Cancel", style: "cancel" },
          { text: "Delete", style: "destructive" },
        ],
        { level: "warning" },
      );
      if (answer.kind !== "button" || answer.index !== DELETE) return;
      replies.stop(chat);
      dispatch({ type: "delete", chat });
      composer.current?.focus();
    },
    [replies],
  );
  const onDelete = useCallback(
    (chat: string) => void askDelete(chat),
    [askDelete],
  );

  const closeSheet = () => {
    dispatch({ type: "closeSheet" });
    composer.current?.focus();
  };

  const replying = Object.values(state.messages).some(arriving);
  useQuitRequest(
    replying
      ? async () => {
          const answer = await Alert.show(
            "Quit while a reply arrives?",
            "The reply stops, and what has arrived of it is kept.",
            [{ text: "Quit" }, { text: "Cancel", style: "cancel" }],
          );
          if (answer.kind !== "button" || answer.index !== QUIT) return false;
          saver.save(latest.current, true);
          return true;
        }
      : null,
  );

  useMenuBar({
    appItems: [
      {
        label: "Settings…",
        shortcut: "cmd+,",
        disabled: sheet !== null,
        onSelect: () => dispatch({ type: "showSettings" }),
      },
    ],
    menus: [
      {
        label: "Conversation",
        items: [
          {
            label: "New Chat",
            shortcut: "cmd+n",
            disabled: sheet !== null,
            onSelect: () => select(""),
          },
          {
            label: "Stop",
            shortcut: "cmd+.",
            disabled: !reply,
            onSelect: stop,
          },
          { type: "separator" },
          {
            label: "Rename…",
            disabled: selected === "" || sheet !== null,
            onSelect: () => askName(selected),
          },
          {
            label: "Delete…",
            disabled: selected === "" || sheet !== null,
            onSelect: () => onDelete(selected),
          },
        ],
      },
      "edit",
      "window",
    ],
  });

  const notice = problem || (persistent ? "" : NOT_KEPT);
  return (
    <View style={styles.window}>
      <SplitView style={styles.split}>
        <SplitView.Pane
          id="sidebar"
          defaultSize={220}
          minSize={160}
          maxSize={360}
          // A Mac sidebar's: the chat takes what the window gains and loses.
          holdingPriority={260}
        >
          <Sidebar
            chats={state.chats}
            selected={selected}
            onSelect={select}
            onRename={askName}
            onDelete={onDelete}
          />
        </SplitView.Pane>
        <SplitView.Pane id="chat" minSize={320}>
          {notice !== "" && (
            <Text accessibilityLiveRegion="polite" style={styles.notice}>
              {notice}
            </Text>
          )}
          <Transcript
            key={selected}
            scroll={transcript}
            messages={messages}
            onRetry={retry}
          />
          <Composer
            ref={composer}
            draft={draft}
            replying={reply !== undefined}
            onDraft={(text) => dispatch({ type: "draft", text })}
            onSend={send}
            onStop={stop}
          />
        </SplitView.Pane>
      </SplitView>
      <SettingsSheet
        visible={sheet === "settings"}
        settings={state.settings}
        apiKey={state.apiKey}
        onSettings={(change) => dispatch({ type: "settings", change })}
        onApiKey={(apiKey) => dispatch({ type: "apiKey", apiKey })}
        onClose={closeSheet}
      />
      <RenameSheet
        visible={sheet === "rename"}
        title={state.renaming.title}
        onTitle={(name) => dispatch({ type: "typeName", title: name })}
        onRename={() => {
          dispatch({ type: "rename" });
          composer.current?.focus();
        }}
        onClose={closeSheet}
      />
    </View>
  );
}
