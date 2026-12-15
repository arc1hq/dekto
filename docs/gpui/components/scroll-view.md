# ScrollView: scroll requests

A View that scrolls one axis can be asked to move: to an offset, or to its end
(`scroll_list`, [CTL-1](../../decisions/CTL-1.md)). Rust carries a request out, at once or
with a 250 ms animation, and JS takes no part in it after the commit. The code is
`retained/scroll_motion.rs`; its state (`Motions`) is owned by
`retained::animation::Animations`. Lists carry out their own requests
([list.md](list.md)).

## From commit to frame

1. `Renderer::apply` calls `record_scroll_requests` after it has settled focus. It keeps the
   requests for Views and leaves those for lists to `prepare_list_scrolls`. A View has at
   most one waiting request, the newest.
2. Every layout calls `settle_scrollers`: `clamp_scrollers` clamps each offset into the
   layout just made, then `carry_out_scroll_requests` moves the Views that have a request.
   So a batch that adds content and asks for the end lands on the new end in the frame that
   first draws the content, in whatever order the ops came.
3. The destination is the requested offset or the end, limited to what the View can reach.
   A View that is there already does nothing. Otherwise it jumps, or starts to travel if
   the request is animated.

A request waits, and asks for no frame, while its View is hidden, in a closed modal or
sheet, detached, in a list row that is not mounted natively, or in a measured row whose
layout is still owed. The first layout that places the View carries it out. A popover
without its anchor is laid out though not drawn, so a request in it does not wait.

## Animation

A travel eases out over 250 ms (`TRAVEL`, GPUI `ease_out_quint`) whatever the distance.
Its time starts with the frame that first draws it. Each frame computes the position from
the frame's clock and reads the destination again, so `scrollToEnd` follows an end that
moves and arrives at the end there is then. The frame that arrives asks for no other.

Reduce Motion turns an animated request into a jump. Switching it on lands a travel in the
next frame.

| What happens during a travel                                             | Result                                       |
| ------------------------------------------------------------------------ | -------------------------------------------- |
| A wheel or trackpad moves the View                                       | it ends where it is                          |
| A drag held at an edge (text selection, reorder) scrolls it              | it ends where it is                          |
| A newer reveal (focus, caret, assistive technology) moves it             | it ends; the reveal decides the offset       |
| A wheel, drag or reveal that cannot or need not move it                  | it goes on                                   |
| A new request                                                            | replaces it, from where it is                |
| The View is hidden, its layer closes, its row leaves, or it is destroyed | it is dropped; showing again does not resume |
| The View becomes a list, or scrolls no axis, two axes or the other       | it is dropped                                |
| Content or viewport changes                                              | it goes on, to the destination's new place   |

Dekto's scroll indicators cannot be dragged ([scroll-indicator.md](scroll-indicator.md)),
and its styles have no reversed or right-to-left direction, so neither has a rule here. An
offset always counts from the top or the left.

## Requests and reveals

The newer of the two decides. Within one commit the request counts as the newer, whichever
op comes first: `scrollTo` beside `focus()`, or beside the first focus of a modal that the
commit opens, leaves the View where `scrollTo` puts it (`Outranked`). The app named the
position, while the reveal is only a side effect of the focus. Scroll containers around
that View still bring into view the place where the reveal would have shown the element.

Lists differ: there a `focus` request in the same commit wins over the scroll
([list.md](list.md)).

## What moved a View

`Renderer::scrolled` hears every movement of a View that its own layout did not cause:
wheel, autoscroll, reveals and requests. It takes the offset before the movement and a
`Mover`, which is `Native` or `Request`. It shows the indicator and ends a travel that
something else interrupted. `Native` includes the reveal that a `focus` request asks for.

Three things do not pass through it: a clamp into a new layout, a request that finds its
View already there, and the scrolling that lists and text areas do for themselves.

## Cost

With no request waiting or travelling, a commit and a layout each test that two maps are
empty and do nothing per View. Otherwise a layout costs the requests plus the ancestors of
their Views, each visited once however many Views share it (`Counters::scroll_requests`).
Core takes one request per View and batch, so a bundle cannot queue more than it has Views.

## Known limits

- A jump is made once. Content that grows after that frame, such as an image that loads,
  leaves the View where it is.
- A waiting request costs a lookup and its ancestor walk in every frame that something else
  draws.

Stage ID: CTL-1
