# Chat

A small AI chat app for the Messages API of Claude, written only with what `@dekto/core` exports.

## Run

From the root of the repository, in two terminals:

```sh
node examples/chat/demo-server.mjs  # canned replies on http://127.0.0.1:4117, no account needed
pnpm chat                           # or pnpm dev:chat, which reloads on every save
```

Send anything to the demo server and its reply lists the words that make it answer slowly, at
length, with an error, or with a broken connection.

## Your own key

Open Settings (Cmd+,), set the address to `https://api.anthropic.com` and enter an API key from
the Claude Console. The key is kept in memory only, so enter it again after a restart: Dekto has
no keychain API, and its storage is a plain file. Each message you send is billed to that key.

## Where things are

| File in `src`                      | What it does                                      |
| ---------------------------------- | ------------------------------------------------- |
| `state.ts`                         | All state and every change to it, in one reducer  |
| `sse.ts`, `messages.ts`            | The streaming client, from bytes to text          |
| `replies.ts`                       | The running requests, as actions for the reducer  |
| `store.ts`                         | Up to 100 conversations and the settings, on disk |
| `app.tsx`                          | The window, its menus, the alerts and quitting    |
| `sidebar.tsx`, `transcript.tsx`, … | One component each                                |

There is no theme file. Each component has one `StyleSheet.create` with the names of macOS's own
colours, so Light, Dark and the accent colour are native's work
([appearance.md](../../docs/appearance.md)).

A piece of a reply is one commit with one op, for the message that grows. `app.test.ts` counts
them.
