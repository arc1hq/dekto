# Layout events: telling JS an element's frame

A View, Text, TextInput or Image that declares `layout_change` is told its frame when a layout
changes it. JS declares it while an element has `onLayout`. The decisions are in
[CTL-1](../../decisions/CTL-1.md). All of it runs in Rust; JS takes no part after the commit.

| Code                        | Does                                           | State                         |
| --------------------------- | ---------------------------------------------- | ----------------------------- |
| `retained/layout_events.rs` | knows who asks, compares, posts                | `Observers` in each window    |
| `retained/layout_events.rs` | remembers what JS was told                     | `ToldFrames` in `SessionCore` |
| `retained/layout.rs`        | counts layouts, of the tree and of list rows   | `LayoutTree`                  |
| `retained/animation.rs`     | says whether a layout is on its way to another | `Animations::moves_layout`    |

## The frame

The frame is the element's border box relative to its parent's border box. Each of its four
numbers is rounded to a whole device pixel on its own and divided by the window's scale, so at
scale 2 it is a multiple of half a point. The place on screen rounds edges instead, so the two
can differ by one device pixel.

A number beyond 2^24 points is reported as 2^24, with its sign. No event can carry a larger one.

| Element                   | What it is told                                                                    |
| ------------------------- | ---------------------------------------------------------------------------------- |
| A child of a View         | its place in the parent's border box, padding and border included                  |
| A child of a ScrollView   | its place in the content. Scrolling changes nothing                                |
| A row of a List           | its size, at 0, 0. A row only has a place in the viewport, which scrolling changes |
| An element inside a row   | its place in its own parent, as anywhere else                                      |
| A modal, sheet or popover | its size, at 0, 0. Where it is drawn is not part of its layout                     |
| A Text inside a Text      | nothing, for it has no box                                                         |
| A window's direct child   | its place in the window                                                            |

## When it is told

`Renderer::post_layout_changes` runs once per drawn frame, when the surface has painted, because
hover can lay the frame out a second time during paint. An element is told its frame if that
differs from the last one it was told.

| What happens                                                  | The event                                                            |
| ------------------------------------------------------------- | -------------------------------------------------------------------- |
| The element is first laid out, or starts to ask               | one, once                                                            |
| It stops asking and asks again in a later commit              | one for each time it starts                                          |
| One commit takes the interest away and gives it back          | none, for nothing changed                                            |
| The frame stays the same, whatever else changed               | none                                                                 |
| The scale changes                                             | one if the rounded frame changed                                     |
| The window is resized, or a divider is dragged                | one per drawn frame for each element whose frame changed             |
| It is hidden, in a closed modal or sheet, or detached         | none. When it shows again: one if the frame is not the last one told |
| It is in a List row that is not in the list's window          | none. When the row comes back: the same                              |
| It is in a popover without its anchor                         | as if the popover were drawn, for it is laid out                     |
| It moves to another window                                    | one if the frame there is not the last one told                      |
| A commit retires its event channels                           | one, whatever its frame is, because JS may never have read the last  |
| A layout transition runs in the window                        | none for any element until the transition's last frame               |
| It is destroyed, its window closes or its session is replaced | none, and nothing of it is kept                                      |

An element whose parent is not laid out is one that does not show: something above it is
hidden, closed or detached, or the row it is in has no layout yet.

A transition holds the window's events, because every step of it moves what comes after the
element. Only a margin can do that; a transition of a colour or of opacity holds nothing. The
wait ends in the frame that has the final layout: the transition's last one, the first one after
a commit ended it, or the one after a frame that did not draw it. A commit that restarts a
transition again and again keeps the window waiting as long as that goes on.

The event is latest-value and continuous: while JS is blocked, only an element's newest frame
waits for it.

## At most 1,024 in a frame

A window posts at most 1,024 events (`MAX_LAYOUT_EVENTS_PER_FRAME`) in one frame and asks for one
more frame if any are left. It goes through its elements by node id and starts the next frame
behind the last one it told, so elements that move in every frame cannot starve the others. Input
is handled between these frames as between any others.

What was not posted yet is not queued. If an element moves again before its turn, it is told only
the newer frame.

## Cost

- A window in which nothing asks does one test per frame, and one per commit for each node whose
  props are read anyway. A session that told nothing does one more test per commit.
- While something asks, a frame compares four numbers (`Stamp`): the layouts of the tree, the
  layouts of list rows, the scale, and how often a retirement took back what had been told. If
  none changed since every element was found to be told, that is all. Scrolling changes none of
  them, unless it brings a new row into a list's window.
- Otherwise the frame looks at every element of the window that asks, until it has 1,024 to tell,
  and walks up the ancestors of those once. `Counters::layout_events` counts the comparisons.

The interest is read where a node's derived state is made or refreshed, so it costs no pass of
its own over what a commit created.

## Known limits

- A layout that moves one element compares all of the window that ask. Taffy does not say which
  boxes it moved.
- The frames of a window that the system does not draw (a minimised one) are told when it is
  drawn again.
- The first frame of an element below a running transition waits for that too.

Stage ID: CTL-1
