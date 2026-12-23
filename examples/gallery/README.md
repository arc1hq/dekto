# Gallery

A browser for every component `@dekto/core` has, laid out like a Mac app: topics in a sidebar,
one page at a time on the right, and Light, Dark or the system's look from the toolbar. Each page
shows its components in something you might really build, so the code is worth copying.

## Run

From the root of the repository:

```sh
pnpm gallery      # or pnpm dev:gallery, which reloads on every save
```

Arrow keys move through the topics and Cmd+F searches them.

## Where things are

| File in `src`  | What it does                                                        |
| -------------- | ------------------------------------------------------------------- |
| `app.tsx`      | The window: menu bar, toolbar, and the split view                   |
| `sidebar.tsx`  | The search field and the list of topics                             |
| `topics.ts`    | The topics, their groups, and the words search matches              |
| `kit.tsx`      | `Page`, `Example` and `Row`, the few pieces every page shares       |
| `topics/*.tsx` | One page per topic; each one imports only `react` and `@dekto/core` |
| `app.test.ts`  | Every page mounts in Light and Dark, and every component is shown   |

The photo in `assets/lake.png` was drawn for this example.

## Looks

The pages use the system's colour names only, so they are right in both appearances. The accent
and red, for something that destroys data, are the only colours. The one exception is the
sidebar's grey, which macOS has no name for. Spacing is 4, 8, 12, 16 or 24 points, and a page's
text stops at 680 points wide.
