import { isDektoError } from "@dekto/core";
import { type Dispatch, useMemo, useRef } from "react";
import { textAt } from "./json.js";
import { readReply, type Turn } from "./messages.js";
import type { Action, Settings } from "./state.js";

/** One reply to ask for, with what the settings say at that moment. */
export interface Question {
  readonly chat: string;
  readonly reply: string;
  readonly turns: readonly Turn[];
  readonly settings: Settings;
  readonly apiKey: string;
}

export interface Replies {
  /** Asks for a reply and reports its pieces and its end as actions. */
  start(question: Question): void;
  /** Closes the connection of the reply that arrives in `chat`, if one does. */
  stop(chat: string): void;
}

/** What to tell the person about a reply that failed. */
function reasonOf(error: unknown, address: string): string {
  if (isDektoError(error) && error.code === "connect")
    return `There is no connection to ${address}. Is the demo server running?`;
  return textAt(error, "message") || "The reply failed.";
}

/** The requests that run, at most one for each conversation. */
export function useReplies(dispatch: Dispatch<Action>): Replies {
  const running = useRef(new Map<string, AbortController>());
  return useMemo(() => {
    const requests = running.current;
    async function read(question: Question, signal: AbortSignal) {
      const { chat, reply, turns, settings, apiKey } = question;
      try {
        const note = await readReply(
          { ...settings, apiKey, turns, signal },
          (text) => dispatch({ type: "piece", chat, reply, text }),
        );
        dispatch({ type: "finish", chat, reply, status: "done", note });
      } catch (error) {
        // After a `stop` the reply has ended already, and the reducer passes this over.
        const note = reasonOf(error, settings.address);
        dispatch({ type: "finish", chat, reply, status: "failed", note });
      }
    }
    return {
      start(question) {
        const request = new AbortController();
        requests.set(question.chat, request);
        void read(question, request.signal).finally(() => {
          // A retry may have put its own request in this one's place.
          if (requests.get(question.chat) === request)
            requests.delete(question.chat);
        });
      },
      stop(chat) {
        requests.get(chat)?.abort();
        requests.delete(chat);
      },
    };
  }, [dispatch]);
}
