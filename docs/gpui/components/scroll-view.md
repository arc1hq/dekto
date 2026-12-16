# ScrollView: scroll requests and the end

A View that scrolls one axis can be asked to move, to an offset or to its end
(`scroll_list`), can stay at its end (`stick_to_end`), and can say when it leaves its end and
when it is back (`at_end_change`). The decisions are in [CTL-1](../../decisions/CTL-1.md).
A list carries out its requests itself ([list.md](list.md)). The other two mean the same for a
list as for a View, and [Lists](#lists) says what is special about its end.
All of it runs in Rust; JS takes no part after the commit.

| Code                        | Does                                         | State, by node id          |
| --------------------------- | -------------------------------------------- | -------------------------- |
| `retained/scroll_motion.rs` | carries requests out, at once or over 250 ms | `Motions`                  |
| `retained/stick_to_end.rs`  | keeps a View or a list at its end            | `Followers`                |
| `retained/at_end_change.rs` | tells JS                                     | `end_watchers`, `ToldEnds` |

`retained::animation::Animations` owns a window's state. `ToldEnds`, what JS was told, belongs
to the session (`SessionCore`).

## From commit to frame

1. `Renderer::apply` calls `record_scroll_requests` after it has settled focus. It keeps the
   requests for Views and leaves those for lists to `prepare_list_scrolls`. A View has at
   most one waiting request, the newest.
2. Every layout calls `settle_scrollers`: `clamp_scrollers` clamps each offset into the
   layout just made and puts a View that follows its end there, then
   `carry_out_scroll_requests` moves the Views that have a request.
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

## Staying at the end

A View that declares `stick_to_end` has one flag: it follows its end or it does not. Every
layout puts a View that follows at the end it has just measured. So content that grows is
drawn at its end in the frame that first draws it, the first frame included, and the same
holds when a viewport changes or a hidden View shows again.

"At its end" has one meaning here: at most 1 pt before it (`ScrollState::at_end`). Content
that fits is at its end.

| What happens                                                     | The flag afterwards                                       |
| ---------------------------------------------------------------- | --------------------------------------------------------- |
| The View is created, or another window takes it over             | follows                                                   |
| The person or a reveal moves it towards the start, by any amount | does not follow                                           |
| The person or a reveal moves it towards the end                  | follows if that leaves it at its end                      |
| A request jumps, arrives, or finds the View there already        | follows if the View is at its end                         |
| An animated request starts to travel                             | follows if it asked for the end; nothing pulls on the way |
| A wheel, drag or reveal ends a travel                            | as for that movement                                      |
| Its content or viewport changes                                  | stays as it was                                           |
| The prop is added later                                          | follows if the last layout left the View at its end       |
| The prop is removed                                              | gone; the offset stays                                    |
| The View scrolls both axes or none, and comes back               | judged again, as if the prop was added then               |
| The View becomes a list, or the reverse                          | follows if it declares the prop, like a new one           |
| It turns from one axis to the other                              | stays as it was                                           |

The direction matters because a slow trackpad moves less than a point per event. Judged by
its place alone, a View would be pulled back on every frame and nobody could leave its end.

When the flag begins to follow, the View is put exactly at its end at once. A layout that
does so later shows no scroll indicator, since nobody scrolled.

The flag is kept by node id and not in the row's derived state, so a View in a list row that
is not mounted natively keeps it. If the prop is added to such a row, the first layout that
places the View judges it.

### Lists

A list declares `stick_to_end` in its config and `at_end_change` on its View. The flag and its
rules above hold for it, except that its requests never travel. Its end is harder to know,
because it adds up rows that are only estimated or not mounted:

- The offset is the end again after everything that moves it: a commit's row splices
  (`place_windowed_offset`), every pass that measures rows, and the clamp after layout. So a
  wrong estimate never shows.
- While a list keeps its end (`Renderer::keeps_end`), it measures its last row first and then
  upwards from it, in place of the leading row and downwards. From the top, estimates that are
  far too small would spend the frame's 32 measurements on rows that then leave the viewport.
- A windowed list that measures its rows repeats the pass while one measured something, within
  the frame's 32 measurements, since rows that turn out short let others into view.
- The range request that follows is for the rows at the end. Until JS answers, placeholders
  stand there, and the list is at its end all the same.
- A `scrollToIndex` decides by where it lands, and again in each pass while it settles, since
  measured rows move its place. A `scrollTo` offset does so too for as long as it is at the
  end: rows estimated too short make every place look like it, and so does the old size of a
  list whose measured row the same commit resizes. The latter holds for lists of fixed rows
  as well. A settling `scrollToEnd` keeps the end without the prop.
- A list that stopped short of its end, after a request or a movement towards the end, is
  judged once more when its rows have settled (`Renderer::judge_landed`): nothing waits for a
  measurement, and JS has mounted every row from the viewport to the far edge of the layout
  window. If it shows its end then, it follows it. A movement towards the start in between
  frees it for good. A list that gets the prop while its row is away is judged by the first
  layout that places it, and again likewise.
- JS mounts the last rows first (`initialWindow`), and while its window reaches the last row it
  takes in rows that are added there, in the commit that adds them (`mapFilledWindow`).

## Telling JS about the end

A View that declares `at_end_change` is judged once per drawn frame, after everything that
moves it (`post_at_end_changes`, called when the surface has painted). The test is the same 1 pt
one, and `stick_to_end` is not needed. Native remembers what it last told JS and posts the
answer only if it is another. So content that a View follows posts nothing, and an animated
request posts once when it leaves the end and once when it reaches it.

- JS takes a new View to be at its end, so a first answer is posted only if it is false.
- A View that does not show is not judged, for its extent is an old layout's. It is judged in
  the frame that shows it again.
- A commit that retires a node's event channels may drop an answer that JS has not read yet
  (`ChangeSet::retired_channels`). If native had posted one, it posts the answer of that
  commit's frame whatever it is.
- What JS was told goes with the View to another window, which posts only another answer.
- The memory ends with the interest. A View that declares it again is a new one to JS.

The event is latest-value: while JS is blocked, only the newest answer waits for it.

## What moved a View

`Renderer::scrolled` hears every movement of a View that its own layout did not cause:
wheel, autoscroll, reveals and requests. It takes the offset before the movement and a
`Mover`, which is `Native` or `Request`. It shows the indicator and ends a travel that
something else interrupted. `Native` includes the reveal that a `focus` request asks for. A
`Native` movement also decides whether the View follows its end; a request does so where it
lands.

Five things do not pass through it: a clamp into a new layout, the move of a View that
follows its end, a request that finds its View already there, a list's requests
(`place_list_scroll`, which settles the flag itself), and the scrolling that text areas do for
themselves.

## Cost

With no request waiting or travelling, a commit and a layout each test that two maps are
empty and do nothing per View. Otherwise a layout costs the requests plus the ancestors of
their Views, each visited once however many Views share it (`Counters::scroll_requests`).
Core takes one request per View and batch, so a bundle cannot queue more than it has Views.

A commit tests each changed node once for the two props. While any View declares
`stick_to_end`, a layout looks each scroll container up once; while any declares
`at_end_change`, a drawn frame does the same. Otherwise each is one test of an empty map.

## Known limits

- A jump is made once. Content that grows after that frame, such as an image that loads,
  leaves the View where it is, unless it declares `stick_to_end` and the jump was to the end.
- A layout never makes a View follow. If content shrinks until a View that does not follow is
  at its end, it still does not, and a wheel that pushes on at the end moves nothing and
  changes nothing. Scrolling up and down again, or `scrollToEnd()`, makes it follow. A list
  whose rows are still being measured is the exception: where it landed is judged by its
  measured rows.
- A View that does not follow has no scroll anchoring: content added above what it shows moves
  that down. A list anchors its rows.
- A viewport with more than 512 rows in view (`MAX_ADMITTED_ROWS`) shows the last 512 of them
  while it keeps its end.
- A waiting request costs a lookup and its ancestor walk in every frame that something else
  draws.

Stage ID: CTL-1
