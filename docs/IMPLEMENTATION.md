# Implementation and quality record

Updated 25 December 2026 · Readero 0.1.1 personal preview

## Notebook pane review · 25 December 2026

This review covers the pane in which the reader writes: the text, the saved
passages, and what connects the two. The editing rules had been reviewed on
9 December, the pane around them never. It was 2,600 lines of methods on the shell
with 47 loose fields, so any part of the window could change any of it.

- `shell/notebook.rs` is a closed module now. It knows nothing about documents. It
  tells the shell what the reader wants of one, and is told what can be saved from
  it. Under it are the text (`text.rs`), the marks beside connected notes
  (`connections.rs`), the list of passages (`list.rs`) and the place in the window
  (`layout.rs`). Its fixed parts are declared in `window.ui`.
- `shell/passages.rs` is the conversation with the document: which words are
  selected, and where saved ones are. At most one question is open. Four counters
  kept by hand did this before. Two of them always changed together, so the message
  that a selection had changed could never appear.
- `notebook/session.rs` in the core library decides which input belongs together: a
  key typed over a selection, a composition, a paste that arrives late. These rules
  were six flags in signal handlers. They could not be tested without a window.
- What the reader has begun with a passage, connecting or relinking, is one value.
  Two flags allowed both at once.

Each defect below was reproduced with real input before it was fixed:

- **A confirmed deletion did nothing** if the Markdown file was read again while the
  question was open. The same went for connecting a passage from the chooser.
- **Opening the sidebar once made the notebook narrower for good,** 265 instead of 340
  pixels. GTK moves the handle of a split by itself, and each move was taken for a
  wish of the reader. Now only what moves the handle once it has come to rest is.
- **The line being written disappeared** when the caret entered connected notes near
  the bottom: a second list of passages took its place. The passages of the section
  are the first ones of the one list now, and nothing moves.
- **The application could abort when another notebook took the place of one on
  screen.** GTK 4.22 keeps the layout of some lines of the text before, and ends the
  program when it meets them again. This was found by a crash in the native checks,
  and shown to have been possible before with 20 lines of Python. Changing the margin
  makes GTK forget those lines.
- The left margin of the notes did not scroll and had no menu.
- Scrolling, or moving the caret, said "Unsaved changes" and then "Saved". Only what
  the reader writes does so now. The place is saved in silence.
- Following a passage with the keyboard, or deleting one, lost the focus, for the list
  was built anew each time. A passage keeps its row now, and rows have names for
  assistive technology.
- Saving a passage again said that it had been saved.
- A passage that is known to need relinking said so only in its details.
- A pending connection or relink could be ended only by Escape, and only a passing
  notice said so.
- The last paragraph showed none of its connections if they were on its second line or
  below.
- Text that assistive technology inserts was taken for typing, and could join a
  connected section.
- In a narrow window, one line of the notes was visible below six rows of controls.
  The passages are beside the notes there. The window cannot be made so low any more
  that a part of the pane lies outside it, and the arrangement follows the size of
  the system's text.
- A notebook that the reader had made wider than half of the window was cut back to
  half of it whenever it was shown again. It may take all but 320 pixels beside the
  document now, or all but 200 below it. The document could not be made narrower than
  437 pixels, and with a large font the pane was pushed out of the window: that was
  how wide Home had to be, which was out of sight in the same stack.
- Notes that were cut and pasted, also into the notebook of another document, kept the
  line of a connection that they did not have.

A name is changed as a whole now, when the details of a passage are closed, and is one
step of Undo. The history no longer has to join single letters. Saved data is
unchanged.

The 23 native flows, with 4,160 checks, ran in an isolated Ubuntu 26.04 container as
described below. The flow for commands now also writes in the notebook with real keys,
among them dead keys, which had been checked only outside the application until now.
There are 127 Rust tests, with strict Clippy, and the installer tests. The
accessibility script passes, and a real Orca with a silent voice read the rows of the
list, the details of a passage and what is pending; nobody has listened to it. Typing
and saving take as long as before, with 1 MB of notes and with 1,000 connections.

The changes were broken again on purpose in some three dozen ways, one at a time.
Eight were not noticed at first. Six checks were sharpened until they were, and in
the other two cases the code turned out to be unnecessary and is gone.

The design was discussed with a second model before the work began. The independent
review took five passes, most of them with its own native probes. Among its points were
two crashes in the first step, a name that was lost when a deletion was cancelled, and
buttons outside a low window. One point was declined: assistive technology that moves
the handle within 45 ms of the notebook being opened is overruled, because GTK is still
placing it then. Nothing blocks at the end.

Not tried: Wayland, touch and a real touchpad.

## Shell review · 25 December 2026

This review covers the window around the document: commands and their keys,
menus, the sidebar, Back and Forward, Home, and how documents replace each other.
None of it had been reviewed as a whole. One command was spelled out in up to
seven places: a key handler, a list of keys to hold back, a button, a tooltip, the
help text and two lists of buttons to hide or disable. No check ever pressed a key.

- `shell/commands.rs` has one table. Each command is an action of the window with
  its keys, its button and its line in the shortcut help. What can be used now is
  derived in one place, `update_controls`.
- `shell/sidebar.rs` and `shell/home.rs` own their widgets and tell the shell what
  the reader chose. The sidebar keeps contents, bookmarks and matches, so nothing
  that arrives late is lost and nothing has to be asked for again.
- `history.rs` in the core library is Back and Forward, without a window. The same
  pushing and popping had been written three times, only once with a limit.
- Menus, popovers and choices are declared in `window.ui`. Following a changed file
  (`reload.rs`), closing (`closing.rs`) and messages (`feedback.rs`) have left the
  module that opens documents.

Each defect below was reproduced natively with real input before it was fixed:

- **No shortcut with a letter worked while the keyboard was set to Greek,** nor did
  Undo in the notebook. The keys were compared with Latin letters. GTK finds
  `Ctrl+F` by its place on the keyboard, but not a combination with Shift, because
  it looks for the small letter where Shift gives the capital; those are found here.
- **Opening a PDF with links could crash the application,** about once in ten
  times when nothing of it was in the disk cache yet, as after a restart. Poppler
  lists the annotations of a page, links among them, when it is first asked for
  them, without a lock, and Papers asks from several threads as soon as a document
  is shown. One job now lists them all first, which takes about 10 ms for 1,200
  pages.
- Papers drops the callback of a job on the thread that ran it, although it belongs
  to the thread of the window. An opening that was given up could damage memory.
  `pdf/job.rs` disconnects it first. This was found by the review and shown by
  recording the thread, not by a crash.
- **The menu of the page was the menu of a browser.** Its first choice was Reload,
  which left the document blank for good. It now offers to copy and to save the
  selected passage.
- **Alt+Left on Home opened the last document at an old place,** and saved that place
  over the one where the reader had stopped.
- **One emoji could keep a search from ever finishing.** The words shown with a match
  were cut at a fixed length, and the application refused the whole answer when that
  cut a character in two. They are now cut between words, and no message can carry
  half a character.
- **Words typed into the notebook while the file was reloaded were lost,** as was the
  keyboard focus of a search. Typing goes on now.
- **A document that was just opened did not take any keys** until it was clicked: they
  went to the button that had opened it. The document has the focus now, also when
  it was opened behind a dialog, and so has the first choice of Home and of a failed
  opening.
- A file dropped on a document was ignored, and one dropped on the notebook left its
  path in the notes. A file can be dropped anywhere, as Home has always said.
- Ctrl+F and F8 opened the sidebar on Home, beside no document.
- A search outlived its document. It ran again, unseen, in the next one, and marked
  its matches there. It now ends with its document, and Escape also ends one whose
  sidebar is closed.
- Escape in a search in Focus closed the search and left Focus. It closes one thing
  at a time. A sidebar that was opened in Focus stays when Focus is left.
- Every step to another match was a step for Back, and took the keyboard focus out
  of the notebook. Going through matches is one journey now: Back returns to where
  it began, or to where the reader read on. The match in use is marked in the list,
  and Enter in the search goes to the first one, also when it is not found yet.
- Home greeted every reader as new for a moment, until it knew what was read, and
  for good if the storage could not be used just then.
- A document that could not be opened left a page without a way on.
- After the first bookmark, the list went on asking for one.
- Messages were read as markup, so one that quoted a `<` or `&` was not shown.
- The appearance menu did not show what was in use. The shortcut help was a single
  paragraph and had left out two keys. F10 did not open the menu.

New are Ctrl+plus, Ctrl+minus and Ctrl+0 for the size of the page or the text,
Ctrl+W and Ctrl+Q to close, and Ctrl+? for the shortcut help. The help needs
libadwaita 1.8, which is part of the same GNOME release as the Papers version that
was already required.

Saved data is unchanged.

The 21 native flows ran in an isolated Ubuntu 26.04 container with synthetic data
and private Xvfb and D-Bus sessions, with WebKit's user-namespace sandbox disabled
only there; this is not sandbox qualification. The new flow for commands runs for
four documents. It presses real keys under a Latin and a Greek layout, clicks, and
drops a file. Opening a PDF with cold caches crashed 11 of 125 times before and
never in 200 times after, which is an observation, not a proof. There are 115 Rust tests,
with strict Clippy, and 10 installer tests. The accessibility script failed in 11 of
16 runs on the previous code, because it did not wait long enough; it now waits for
what it needs. The changes were broken again on purpose in 37 ways, one at a time.
Seven were not noticed at first. Five checks were sharpened until they were, and in
the other two cases the code turned out to be unnecessary and is gone.

The design was discussed with a second model before the work began. The independent
review took four passes. It raised 17 points, most of them by its own native probes,
among them the callback on the wrong thread and a list that had lost its names for
assistive technology. Nothing blocks at the end.

Not tried: Wayland, a real touchpad, a Greek input method with dead keys, and speech
output. Shift+F10 in an EPUB or Markdown document opens a text menu of WebKitGTK's own
that is of no use there.

## PDF reader review · 24 December 2026

This review covers reading a PDF, and the seam between the shell and the two
readers. The PDF part had never been reviewed on its own. Its engine objects were
public, about 200 lines of engine wiring lived in the shell's opening and notebook
modules, and some 30 places in the shell asked which reader was active.

- `surface.rs` is now the one place that knows there are two readers. The shell
  sends a `Target` and hears `Event`s, the same ones for every format. The
  messages of the web page are private to `reflow.rs`.
- `pdf.rs` keeps every Papers type to itself. `loading.rs` opens a file and
  retries passwords, `links.rs` has links and contents, `search.rs` has search,
  `passages.rs` has selected passages, `position.rs` has the reading position, and
  `geometry.rs` says where a point of a page is in the view.

Each defect below was reproduced natively against Papers 50.2 before it was fixed.
Several had been on record as working, because the checks asked the engine for the
position and shared its mistakes. The new checks look for a colored square on each
page of the fixture in the rendered window instead.

- **The place moved whenever the view changed shape.** Papers keeps its scroll
  offset in proportion, which shows other words, and the reader then recorded
  those as the new place. Opening the sidebar or the notebook could end on another
  page. Every movement is now sorted by its cause. When the layout moved, the view
  is brought back within the same layout, so that no other place is painted. When
  the reader moved, the place follows at once, also a long way with the scrollbar.
  A page turned with Papers' own keys, or shown by going on with Tab, and a zoom
  with the wheel are followed with the next frame.
- **A slow start showed the top of the page.** Restoring relied on two timers of
  80 ms, which can run before the window is first laid out. The next scroll then
  saved the wrong place. There are no timers now.
- **Places were about 200 pixels off in turned documents with pages of several
  sizes.** Papers turns a point upright with the size of its current page, not of
  the page it found. The same mistake misplaced the marks of saved passages.
- Contents listed page labels where the titles belong.
- Searching never said that there were no matches, lost its results when the list
  was left and opened again, and added a step to Back while it emptied Forward,
  although searching goes nowhere. Choosing a match a second time did nothing, and
  a match low on a page stayed out of view in Pages. A match is now a place of its
  own, shown a third of the way down and kept through changes of mode and zoom.
  Results show the page label and the words around the match. Next goes on from
  the match that was clicked, and Escape ends a search.
- **Selections with separately written accents could not be saved.** Papers
  normalizes the text of a selection, but not the text of a page, and the two were
  compared. A quotation now consists of the words of its pages, with a line break
  between pages, which used to run into each other.
- Entering the document with Tab went to its first page. Going on with Tab in
  Pages showed one page and remembered another.
- Links that say next, previous, first or last page work. A link to another file
  says that it is not followed. An unknown page label is reported.
- Zoom changes by a fifth at every step instead of by a fixed amount, and a large
  sheet can be shown at less than a quarter of its size. Zooming with the wheel or
  a pinch was forgotten when the document was closed.
- Contents and matches that arrived while another document was being prepared were
  lost if that opening was cancelled.

Saved data is unchanged. Saved quotations keep their words; the location of a new
one is the top of the words instead of the end at which the selection began.

The 18 native flows ran in an isolated Ubuntu 26.04 container with synthetic data
and private Xvfb and D-Bus sessions, with WebKit's user-namespace sandbox disabled
only there; this is not sandbox qualification. The new PDF flow has 104 checks. The
flow for protected documents had stopped returning to its own document after a
notebook check, so it tested another one; it passes again. There are 108 Rust tests,
with strict Clippy, and 10 installer tests. The fixes were broken again on purpose
in 19 ways, one at a time, and every one was noticed. The independent review took
five passes. It raised 42 points, many of them by its own native probes, and nothing
that blocks at the end.

One gap is known and accepted: going on with Tab in Pages is followed with the next
frame, so something done within the same frame still sees the page before. Real
touchpads, pinching and Wayland were not tried.

## Reading surface review · 22 December 2026

This review covers the web part of EPUB and Markdown reading: how a publication
is loaded, laid out, moved through and remembered. It had grown inside one
400-line function with about ten shared variables, and nothing in it had been
reviewed on its own. It is now four parts:

- `publication.js` is the only user of the EPUB engine. It fetches, sanitizes,
  resolves names and links, and gives sections that can always be displayed.
- `styles.js` decides how the publisher's styles and the reader's appearance
  combine.
- `continuous.js` and the new `paged.js` are two views behind one contract,
  described at the top of `continuous.js`. Movement by the person is an event;
  layout changes and arrivals are not.
- `surface.js` owns the reading position, a queue of navigation and layout
  steps, passages, search and links. `reader.js` is only the bridge.

Each defect below was reproduced in real WebKitGTK 2.52 with the unmodified
code before it was fixed:

- **Changing from Pages to Scroll went back to the start of the chapter**
  whenever the page began exactly at a paragraph. The position was recorded
  correctly, as a place between two elements, but Scroll measured the
  element around it, usually the whole chapter. The checks that a passage is
  visible measured it the same way and passed. The new test finds the quoted
  words in the page instead. For the same reason Pages opened a position at white
  space that is not drawn on the chapter's first page. Both views now share one
  answer to what is drawn at a place.
- **Publisher stylesheets never applied.** The engine serves them as blobs, and
  the web view's own policy did not allow blobs as styles. Every linked
  stylesheet of every EPUB was dropped, in both modes, so Publisher style had
  nothing to show. Allowing them made the next three points necessary.
- **A chapter could grow without end.** A frame is as tall as its content, so a
  height in viewport units grew with the frame: past a million pixels within
  three seconds for one inline `100vh`. Such units in declarations now become
  the pixels they stood for when the chapter loaded, and a chapter that still
  keeps growing with its frame is stopped after a few steps.
- The reader's styles form the first cascade layer of each chapter. Ordinary
  declarations in it yield to any publisher rule and important ones prevail over
  any, however specific. The palette replaces all publisher colors, except in
  Publisher style on light or warm paper, where both halves of the publisher's
  pairs are kept. Absolute type sizes are scaled by the size setting and stay
  exact in Publisher style and in artwork.
- **Scroll could not leave short front matter.** Five chapters were loaded, and
  the window moved only when the chapter at the top changed. A cover, title,
  copyright page, dedication and epigraph fill less than that, so the first
  chapter could not be reached. Now chapters are loaded until there is a screen
  to scroll to beyond both edges, and at least two on each side. Long chapters
  still keep at most five frames.
- **One unreadable chapter could keep a book from opening.** In Scroll, a file
  missing from the archive stalled for 15 seconds and then failed the opening.
  Pages showed the previous chapter in its place and saved that as the position.
  A short page now stands in for such a chapter, and it is tried again whenever
  it is loaded. A position, bookmark or passage saved in it is left untouched.
- **A spine entry that names nothing shifted every later link** by one chapter,
  because the engine drops the entry and still counts it. After the last link,
  closing the window reported that changes were not saved.
- **A `%` in a file name removed the table of contents,** since names were
  decoded up to three times. Names with an encoded reserved character, such as
  `Q%26A.xhtml`, were never found.
- **A failed navigation left the position unsettled for good,** so it was no
  longer saved. A step that fails is now reported and changes nothing, and
  closing waits at most 1.5 seconds before it saves the last known place.
- Changing the appearance reloaded every chapter; it now restyles them in place.
  A jump within loaded chapters reloaded them too. It now takes about 25 ms
  instead of 125 ms in a small synthetic book, and a chapter is shown before its
  neighbors load.
- Following a link into the last screen of a book, or reopening an edited file
  there, saved the passage at the top of the screen instead of the target, which
  cannot be scrolled that far. The place asked for is now what is saved.
- Pages of pictures had no position in Scroll. Their height within the chapter
  is now saved. Where no words are on screen because of a picture, the picture is
  the place, instead of the words below it.
- Moving the keyboard focus to another page in Pages now counts as moving there.

Saved data is unchanged. Positions, bookmarks and quotations keep their format
and meaning, and section names stay the same for books that opened before.

Coordinates of PDF positions now read back exactly as they were written; the
JSON library rounded the last digit of some, which one native check rejected.

The native side sends typed commands, as it already received typed events.
Messages no longer carry a generation, which the shell overwrote, and the list
of archive entries sent to the page is gone, because nothing read it.

For the first time since October the native flows were run again, in an isolated
Ubuntu 26.04 container with synthetic data and private Xvfb and D-Bus sessions.
WebKit's user-namespace sandbox was disabled only there; this is not sandbox
qualification. All 2,486 native checks pass across Markdown, EPUB, PDF, passage,
notebook and startup-recovery flows. The new irregular EPUB fixture combines
short front matter, a missing chapter, unusual names and viewport-sized styles.
The same traversal check compiled into the previous code finds no contents in it
and gets stuck while scrolling.

The core suite has 100 Rust tests and the desktop build 104, with strict Clippy,
10 installer tests and 204 checks in the reader's own scripts. The view tests
now use only the public contract. Most fixes were broken again on purpose, one
at a time, to confirm that a test notices. The independent review took five
passes and found 23 defects, several of them in the previous code as well; all
but one are fixed, and the last, an unbalanced load while the whole page is
being closed, has no effect.

Twelve public sample books were read in Pages and Scroll, changing between them
and looking for the quoted words on screen. The previous code lost the place in 16
of 149 changes, the new code in none of 147. In the test harness, opening a long
novel in Scroll took about 290 ms instead of 410 ms. These are observations on one
machine, not performance qualification.

Limits that remain: viewport units keep the size of the window in which the
chapter was loaded. A publisher rule that depends on the height of the window
through a media query sees the height of the frame. A stylesheet that turns the
text vertical is followed in Pages and set horizontally in Scroll.

## Notebook editing review · 9 December 2026

This review covers how notebook text, saved passages and connections change
while a notebook is open. `notebook::Editor` now owns a loaded notebook
together with its undo history. The pane reads the notebook through it and
changes it only through its operations: text splices inside user actions,
saving a location or a quotation, renaming, retargeting after recovery or
relink, connecting, disconnecting and removing. The history is private to the
module. Previously the pane held the notebook and the history in two cells that
every caller had to pair, and metadata changes were closures given the whole
notebook, so nothing but a comment kept them from changing text outside the
history. A smoke-only fixture hook keeps that closure form for native checks
that need states the reader cannot create, and it refuses to change text.

Three defects were reproduced against the previous code before they were
fixed:

- Every keystroke was its own undo step, and the history keeps 100 steps, so
  Undo stepped back one character at a time and could not reach text typed
  more than 100 keys earlier. Typing now coalesces as GTK's own text history
  does, without a timer: typed text, Backspace runs and Delete runs chain while
  the caret stays where the previous edit left it; whitespace after a word,
  the word before it (for Backspace) or the next word (for Delete) starts a
  new step, and a new line is always its own step. Moving the caret (even away
  and back), replacing a selection, Undo, Redo and any passage or connection
  operation end the step, including one that changes nothing or is refused;
  the step Undo exposes never absorbs new typing. Coalescing stops at 100
  characters so that scripts without spaces still undo in pieces; a single
  paste of any length remains one step. A run that
  would reach a section it did not start in begins a new step, which keeps
  each step's recorded section bounds exact.
- Typing over a whole connected section removed its connection. GTK deletes
  the selection and inserts the key as two user actions within one key press;
  an input method that shows composition deletes it when composition starts
  and commits the composed text events later. The deletion removed the whole
  section first, so the rule that a replacement keeps its connection held
  only for paste. Even as one action, the second key landed at the section's
  end, where insertion stays outside, leaving the connection on one
  character. The pane now tells the editor when an action continues the
  input that ended the previous one: an action begun before GTK finishes the
  same event, or a commit while a composition that began in that event is
  showing or as it ends. The editor then joins a deletion of the selection
  with an insertion where it was into one replacement, provided nothing
  happened in between. Cut, Delete, Backspace, a drag, a cancelled
  composition, or any other input followed by typing are not continuations,
  so the connection stays removed. A paste is input of its own: requesting
  one (Ctrl+V, Shift+Insert, the menu or a middle click) ends the typing step
  even if nothing arrives, and when GTK reports a delivered paste right after
  its action, the editor makes that action a step of its own again, keeping
  any interruption within it. It then no longer joins a typed word, a retyped
  section or a composition's deletion. A paste that arrives while a connected
  section is still selected replaces it in one action like any paste over a
  selection, and keeps the connection on all of the pasted text, also when
  GTK inserts it in pieces split at the copied text's formatting; this holds
  even if the reader starts composing after requesting it. When the pane
  cannot tell whether an insertion continues a deletion, it does not join
  them, so the connection is dropped, as before. The keys that follow a
  whole-section replacement extend it while the caret stays at the end of
  the typed text. A new line, moving the caret or any other action ends the
  replacement, so a following paragraph still does not acquire the
  connection. Within one action, an interruption also keeps a deletion and a
  later insertion apart.
- Typing a passage name recorded one undo step per keystroke and re-validated
  the whole notebook each time. Consecutive renames of the same passage are
  now one step until another action, and a rename records only the label.

The pane learns of caret movement from GTK's `mark-set` signal outside user
actions, of the end of an event from a high-priority idle that runs before GTK
dispatches the next one, and of composition from the text view's
`preedit-changed` signal; focus loss, caret movement and Undo end a
continuation, and focus loss ends the typing step as caret movement does. Under GTK 4.14's Python bindings, typing, Backspace and Delete
emit no `mark-set` while navigation and selection do. The editor was also
driven by X11 key events through a script that mirrors the pane's signal
handling, with GTK's built-in input method and with the system's IBus module
falling back without a daemon. Typing over a connected section, and composing
a character over it with Ctrl+Shift+U or a dead key, kept the connection on
the new text. Cut, Delete, Backspace, GTK's `selection.delete`, a drag to
another widget, a cancelled composition, and a paste delivered late by an X11
clipboard owner during a composition, each followed by typing, left it
removed. A paste after retyping, also of formatted text that GTK inserts in
pieces, and Ctrl+V with an empty clipboard did not extend the retyped section; with no composition shown, the cancelled sequence left the selection
for the key to replace. Retyping a section, leaving the editor and typing on
returning did not extend the section. The native app was not run.

Undo and Redo now report whether passages or connections changed, and the
saved-passage list is rebuilt only then; a text-only Undo used to rebuild every
row. Recovery and relink share one retarget operation that refuses a passage
whose quotation or location changed since it was read; relink previously
compared the quotation only.

The independent review found that a caret moved away and back, and operations
that changed nothing, left a typing step or a retyped section open, and that a
refused smoke fixture could leave the editing context invalid. All three were
reproduced and fixed, with regression tests. Its re-check found the same gap
for a rename followed by a caret moved away and back, and for a caret moved
within an action; any change of caret or selection that an edit did not cause
now ends the step, the rename group and the retyped section. The second
to fourth re-checks observed GTK's two-action replacement with real key
events, for a key press and for an input-method composition, and found that
recognising explicit deletions instead let a drag or a cancelled composition
revive a connection; that led to the design above. The fifth found that
focus loss did not end retyping and that a late paste during a composition
was joined. The sixth found that a paste after retyping joined the typed word
and the section, and that a paste GTK inserts in pieces escaped separation.
The seventh found that a refused paste could separate the action before it,
that a separated step kept the wrong caret for Redo, and that a section kept
growing within an action after an interruption. The eighth found that
separation forgot such interruptions and that a deletion and an insertion
could pair across one. All are fixed.

The core suite passes with 99 tests. The history tests moved to
`tests/notebook_editor.rs` and now drive the editor, typing over a selection
as GTK does. Sixteen are new, including
a model-based test that applies random typing, Backspace and Delete runs,
selection replacement, retyping of sections, connections and renames over 60
seeds, validating after every action, and checks that each Undo lands on a
state seen after some action, in reverse order, and that Redo returns to the
end. Removing the section guard on coalescing, or recording the second splice's
sections for a merged step, makes it fail. Formatting and strict Clippy pass
for all targets with the smoke feature. The desktop executable was
type-checked only; the native smoke flows, which drive these code paths
through GTK, were not run for this change.

Code names now follow the glossary in CONTEXT.md: a notebook's
`SavedPassage`s (previously `Reference`), each with an optional `Quotation`
(previously `Passage`), and the sections connected to them. Stored notebooks
and the reader script keep the payload v2 keys `references` and `passage`; a
test pins them. Labels shown in the app are unchanged, because the
accessibility checks find controls by them.

## Publication pipeline review · 10 November 2026

This review covers how an EPUB or Markdown file becomes the resources the
reader loads. `markdown.rs` now owns the whole synthetic publication that
Markdown is read through: its content, outline, container and package
documents, their names, and the address of a heading. `resource.rs` keeps what
needs the file system: bounded reads, archive inspection and the folder that
sidecars load from. Its representation is private. Opening is no longer one
function that inspected archives and assembled package XML inline, and
rendering is no longer one loop that mixed block identity, headings and link
policy.

The restructuring changed no block identity, heading fragment or revision,
because saved positions, bookmarks and quotations name them. The restructured
renderer and the previous one produced identical documents for the Markdown
files in this repository and an edge-case set, and the independent review
repeated the comparison over several thousand generated inputs.

Each defect below was reproduced before it was fixed. Those that involve the
reader were reproduced in the unmodified reader script under WebKitGTK 6:

- A byte-order mark turned the first heading into literal text.
- Front matter rendered as a rule and a heading, and entered the outline. It
  is now hidden when the file opens with a `---` line, the next line is a
  `key:` line, and every line after it up to a closing `---` or `...` is a
  `key:` line, a list item or an indented line. Any other line leaves the
  block to be read as Markdown, because hiding prose is worse than showing
  metadata. That deliberately leaves some valid YAML visible: blank lines,
  comments, quoted keys, keys with spaces and flow mappings. A file that opens
  with a rule, only such lines and another rule is read as front matter, as
  other Markdown tools read it.
- The outline was flat. It now nests by heading level, headings without text
  no longer appear as "Untitled", and a heading written across two lines keeps
  the space between them in the outline.
- HTML comments were displayed. A well-formed comment standing alone is hidden,
  as a block or within a line; whatever surrounds it, such as a quotation or a
  list item, is rendered as it would be around nothing. Other raw HTML is still
  shown as text. So is a comment that is never closed, since it runs to the end
  of the file, and one a browser would end early, such as `<!-->`.
- A link to a heading in another Markdown file opened that file at its start
  when the heading held non-ASCII text: the fragment was passed on
  percent-encoded.
- An image above the document's folder, such as `../figure.png`, displayed a
  different file of that name inside the folder. It is now refused like any
  other image outside the folder, judged by the URL rules the reader resolves
  it with, on the destination as it is written into the document.
- An unreadable Markdown file was reported as not being valid UTF-8.
- A pipe among the sidecars blocked the worker that serves resources while it
  held the publication. Sidecars are now opened without waiting and judged by
  the opened file instead of its name. The independent review showed that the
  name could otherwise be pointed elsewhere between the check and the open.

Two things were removed. Nothing read the `data-source-*` attributes on each
block. The 2000:1 expansion check on EPUB entries could not fire for the stored
and deflated entries the reader accepts, and an archive can understate a size
in any case; the limit that holds is the bounded read, which a test now pins
with a falsified header. Generated resources are now listed in a fixed order
instead of hash order. `libc` becomes a direct dependency for one open flag; it
was already part of the build.

Hiding front matter and comments moves the content that follows them, while
the revision deliberately stays the hash of the file so that existing documents
are not treated as edited. Positions and quotations captured against the
previous rendering were restored in the new one, in Scroll and Pages. A
position in the body restored without a notice through its block identity, and
a quotation through its surrounding text. The exceptions are narrow:

- A position saved on text that is now hidden, such as the top of a file with
  front matter, restores at the nearest passage with the usual one-time notice
  that the document changed.
- A saved quotation within 128 characters of hidden text carries that text in
  its stored context and asks to be relinked.
- Hidden front matter no longer counts toward identities. A later block
  identical to what it used to render, or a later heading with the same words,
  moves up one occurrence, so a fragment such as `title-1` becomes `title`.
- A file that shows nothing is reported as empty. That now includes a file
  holding only front matter, comments or link definitions; the last of these
  used to open as a blank page.
- A file with a byte-order mark is parsed from its first line as it would be
  without the mark, which can change the identities of its opening blocks and
  lets its first heading claim its fragment.

Heading fragments are otherwise untouched. A heading written across two lines
keeps the fragment it had, without the space, so that no existing link changes.

The core suite passes with 84 tests. Eighteen are new; three of the four new
resource tests fail against the previous code, and the fourth pins the read
limit that already held. A generated set of 600,000 sources, built from rules,
keys, comments in every malformed shape and mixed line endings, lost no word
of prose that the previous renderer showed. Formatting and strict Clippy pass for all targets with
the smoke feature. The desktop executable was type-checked only, and its one
change is `related()` asking `markdown.rs` for a heading's address. The WebKit
checks served the generated publication to `assets/reader.js` through a
temporary harness outside the repository; the native smoke flows were not run
for this change.

## Reading-state persistence review · 10 November 2026

The SQLite store is now a stateless repository. The reading-state worker owns
the only map from provisional sessions to stored identities and reconciles
every retained snapshot before it reaches the store; the store's duplicate
session map, which a store reopen or a notebook Locate could leave stale, is
gone. Write transactions take the database lock up front, and migrations run
through one ordered list. Schema 3 remains the compatibility fence and its
comment records that any payload change must bump it.

The review fixed four defects. A document opened through a symlink while the
database was locked kept a non-canonical path, so its later save created a
second document and detached new bookmarks from the original. Bookmarks created
within the same second came back in random order. A stored row with an
unreadable position or payload made the document open as if storage had failed,
showing a persistent "not being saved" banner; it now opens at the beginning
with its identity, bookmarks and notebook intact, and a one-time notice says
what was reset. Locate onto a file the reader had already opened from its new
place failed with a raw SQLite constraint message. Locate now merges that
duplicate when it holds no bookmarks and no notebook content, keeping whichever
progress was opened most recently, and otherwise explains why the two cannot be
combined.

The core suite passes with 66 tests. Eleven are new: eight fail against the
previous code, two cover the new repair notice, and one moves the store-level
provisional-relink test to the worker, which now owns that behaviour. Formatting and strict Clippy pass for all
targets with the smoke feature. This machine runs Ubuntu 24.04 without the
Papers and WebKitGTK 6 runtimes, so the desktop executable was type-checked
only; the native smoke flows were not run for this change.

## Review follow-up · 13 October 2026

Saved passages now display the source location separately from their editable
name, including an explicit no-quotation indication for location-only references.
Single-source gutter controls expose the passage name and location in their
tooltip and accessible name. Capturing the same source range again selects and
reveals the existing saved passage without changing the notebook editing state
at capture time. Reflow whitespace-only selections keep Save disabled without
materializing the full quotation on each selection event.

The independent review also found that native PDF keyboard scrolling retained
the previous selection and quotation indication. Papers scroll actions now
invalidate capture and pending navigation before their normal handler runs.
Eight focused native checks cover keyboard movement, stale capture rejection,
highlight clearing, and preserved programmatic passage restoration.

Hosted review follow-up clears stale capture/highlight state when the user
deselects or selects whitespace in another reflow chapter, while preserving a
newer selection when a background chapter reports delayed deselection. Saved PDF
quotations are validated against their ordered page fragments, permitting only
whitespace between them. The original notebook design now labels its location-only
description as historical and identifies F02a as delivered. Recovery scans now abort
when navigation or a newer request supersedes them, including during document
loading. Paged PDF navigation preserves the announced page immediately for saves,
bookmarks and appearance changes while deferring coordinate sampling. Unix storage
now restricts the app directory to 0700 and database to 0600 before SQLite opens,
including existing stores. Permission repair failures abort opening. Two Rust
regressions and 12 isolated filesystem checks cover creation, repair, preserved
notes, another user being denied access, and repair failures without data writes.

Further navigation review makes repeated PDF quotation scans count Unicode offsets
incrementally. Both scrollbar axes invalidate old selections and passage indications
while programmatic restoration preserves them. The notebook shortcut opens the
notebook when leaving Focus regardless of its prior visibility, and entering Focus
flushes notebook edits through the existing save/retry path.

The control review also covers continuous scrollbars, paginated touch movement,
and queued internal links. Manual navigation invalidates stale capture and
highlight state while renderer-owned compensation/restoration preserves verified
passages. Capture requests bind their original relink intent and retire correctly
after failed close. Cancelling the relink dialog returns to ordinary capture.
Saved PDF passage navigation invalidates any earlier source selection.

Passage-name keyboard and context-menu Undo/Redo now use the shared notebook
history and preserve name focus. Notebook document switches install a fresh
TextBuffer; native deferred clipboard delivery cannot edit the next document or
a retired buffer. Native GtkText delegates also reject deferred entry edits while
closing, behind a modal, or after their reference row has been rebuilt.

Pending connection and relink targets are now reconciled after metadata edits
and Undo/Redo, including both deletion paths. Removing a target retires its
pending capture; restoring a reference does not resurrect an old mode. Reflow
matching failures carry an explicit bridge tag. Timeout, transport, malformed
results and temporary chapter-load failures instead offer retry feedback without
marking the quotation unresolved or changing its saved content.

Contextual recovery now updates saved targets and fallback locations through the
shared notebook history and save path for every format, preserving the original
quotation and connections. PDF stores unrotated selection geometry independently
of the display rotation. Needs-relink feedback follows an exact failed target,
so Undo restores its warning while Redo and later verification retain their own
status. This bounded session cache is reset on source reload.

The [fresh review evidence](qa/review-validation.json) records 55 core and 59
desktop Rust tests, 10 installer tests, strict Clippy, 682 native assertions across
Markdown/EPUB/PDF passage flows, the notebook flow and mixed-size PDF navigation,
and 25 AT-SPI assertions.
All pass in an isolated Ubuntu 26.04 container with synthetic data, private Xvfb,
and private D-Bus sessions. The host disallows WebKit's user-namespace sandbox,
so it was disabled only for these container runs; this is not sandbox
qualification. No installation or user desktop/database was touched. Historical
September measurements below remain historical. The human, ordinary-reading,
and complete performance qualification gates remain open.

## Responsiveness and opening recovery · 21 September 2026

Follow-up diagnosis reproduced the large connected-notebook delay and isolated
it to GLib scheduling. GTK's incremental offscreen text validation runs before
default-idle callbacks. A debugger caught the main thread in Pango/HarfBuzz
layout while Readero's already queued connection update waited behind it.
Connection updates now run after visible layout/paint and before background text
validation, using GTK's published priority constant. The existing coalesced,
one-shot update remains; there is no frame poll or new rendering abstraction.
A native regression fails with the old priority and passes with the new one.
The final optimized X11/Cairo run records an 8.01 ms maximum for insertion plus
connection updates in a 1.24 MB notebook with 1,000 connections (20 samples,
including the first update). Cursor relocation is measured separately and stays
within 1.12 ms in that case. Disconnect/undo plus decoration peaks at 22.73 ms.
After 40 reading turns, 20 mode changes and notebook edits, the eight-process app
tree averaged 0.49% of one CPU core over 119.8 idle seconds. Proportional memory
fell from 184.6 to 183.7 MiB, within the existing growth budget. These measurements
ran without another Readero test or build workload.

The benchmark now separates cursor relocation from insertion, and records the
first sample as well as steady-state work. A minimal GTK TextView independently
reproduces expensive layout for enormous unbroken paragraphs. That native limit
remains; operation measurements do not establish physical input/frame latency.

The two previously recorded isolated startup stalls did not recur in 100 trials:
30 X11 launches, 40 ordinary file-open launches inspected through AT-SPI, and
30 Wayland 200% Home/open/snapshot/close sequences. Their original cause remains
unproven. Inspection found an independent failure mode: a silent WebKit renderer
could leave an opening candidate pending forever. A 30-second renderer deadline
now uses the existing recovery path to preserve the previous reader and notes,
restore controls, and explain how to retry. Parsing and PDF password entry are
outside that deadline. Successful, cancelled, superseded, and closing candidates
dispose their timers. This does not claim to recover a blocked native main thread
or a graphics-driver hang.

The native startup regression deliberately delays WebKit beyond the deadline,
both from Home and during replacement. The old build fails eight assertions;
the fixed build passes all 20 checks, including preserved notes, successful retry,
and cancelled deadlines remaining harmless after their expiry time. Repeatable
`--startup-only` and `--startup-recovery` modes keep the fault injection and
synthetic data out of the ordinary application.

The [follow-up evidence](qa/responsiveness-validation.json) records the red/green
checks, final cross-format runs, optimized measurements, and installed build.
All 404 native assertions pass, along with 52 Rust tests both with and without
desktop features, 10 installer tests, strict Clippy, and package formatting.
The ordinary release was rebuilt and installed under `~/.local`; its checksum
matches the build and it excludes the smoke driver. All 39 keyboard/AT-SPI/Orca
checks also pass against that installed executable, using private test data and
silent synthesis. No user reading database was opened by validation.

## Selected quotations and notebook connections · 20 September 2026

F02a implements the [approved design](PASSAGE_CONNECTIONS.md). PDF, EPUB and
Markdown selections become immutable saved quotations with precise range targets.
Save current location remains an explicit separate action. Selected notebook text
can connect to one or several passages; passages can support several sections.
The adjacent arrow opens a source (or a chooser), while ordinary clicks edit and
Ctrl+click follows. Sections sharing a displayed line share one chooser button.
Missing or ambiguous text offers explicit relinking and a preview before replacing
a quotation. Deleting a connected passage asks before disconnecting it.

The pure passage and notebook modules own validation, Unicode offset rules,
range transforms, and a single bounded undo history for text and connections.
GTK user actions group paste, replacement, and composition; ordinary typing uses
GTK's action boundaries, without a speculative word-coalescing timer. Text history
stores splices and affected sections; semantic history retains changed records.
The existing state worker saves the complete notebook atomically. Database schema
3 fences older executables; legacy payloads upgrade losslessly on load without
inventing quotations or connections or rewriting every notebook at startup.

Renderer adapters capture and verify source ranges. Reflow uses DOM UTF-16 ranges,
CFIs, exact quotations and bounded context. PDF uses native Papers selections and
selection regions in unrotated coordinates. Recovery searches only the original
resource/pages and rejects ambiguity. New selections in rotated PDFs are disabled
by Papers 50.2; the UI offers Rotate upright to select. Saved passages still open
and highlight correctly at 0°, 90°, 180°, and 270°. This adds temporary navigation
indicators, not persistent PDF annotations or a parallel rendering engine.

Only visible notebook underlines and source controls are materialized. A queued
idle coalesces updates; controls are reused, quotations open lazily, and no frame
poll runs while idle. This removes the reproduced multi-second decoration work on
every edit with 1,000 connections. GTK still has expensive initial layout and
pathological single-paragraph cases; measurements retain those outliers rather
than presenting operation timings as physical input latency.

The [safe evidence record](qa/passage-validation.json) contains fresh synthetic
native checks, core and desktop tests, keyboard/AT-SPI/Orca checks, 125% and 200%
Wayland coverage, and optimized operation/idle measurements. Functional checks
cover exact capture, deduplication, note edits and undo, shared connections,
missing-text recovery, confirmed relinking/deletion, Back, stale completions,
small windows and real process restart. Accessibility testing also fixed source
menus whose announced names changed to their popover contents; names are now
explicit and stable. Automated Orca announcements use silent synthesis and do
not replace human listening or reading-usability assessment.

The completed runs record 629 native assertions, 308 assertions across six
format/scale cases, 39 accessibility/keyboard checks, 52 Rust tests both with
and without desktop features, and 10 installer tests. All pass, with clean
formatting and strict Clippy. One private Wayland startup/restart stalled before
opening the source; a fresh compositor completed the affected cases. An initial
optimized accessibility launch also stalled; its completed rerun passed. These
incomplete attempts remain recorded, without claiming an established root cause.

In the final optimized X11/Cairo probe, a 1.24 MB notebook with 1,000 connections
had an 8.68 ms edit-and-decoration p95 and a 15.72 ms disconnect/undo p95 (20 samples
each). The first edit after wholesale replacement and cursor relocation cost
879.57 ms; that maximum is retained. A single 278 KB paragraph had a 149.64 ms
native-edit p95. After 40 turns, 20 mode changes and editing with 1,000 connections,
the eight-process app tree used 0.192% of one CPU core over 119.7 idle seconds.
PSS fell from 211.8 to 207.6 MiB against a 199.2 MiB settled baseline, within the
existing growth budget. No concurrent Readero test/build workload ran during
these measurements; GPU memory and physical frame/input latency are unmeasured.

The ordinary optimized desktop executable was installed under `~/.local`, with
its checksum verified against the build and smoke-driver exclusion checked.
The installed executable also passes all 39 accessibility/keyboard checks using
private test data. A verified backup of the user's schema-2 database was created
before installation; validation never opened it for writing. The normal first
launch performs the tested transactional schema-3 upgrade.

## Document notebook and passage references · 18 September 2026

F01–F02 now provide one plain-text notebook per document with native undo/redo,
selection and clipboard support, named passage references, autosave, and restored
editing context. The [selected design](NOTEBOOK.md) records the editing format,
reference structure, persistence rules, layout decisions, and deliberate limits.
A resizable panel sits beside the reader or below it at narrow widths; the stacked
layout enforces a usable minimum window height. Focus hides and restores it.

The live TextView survives page turns, search, appearance changes and Markdown
reloads. GTK can collapse selection when unmapping and validates long text lazily;
the notebook captures context before hiding, restores selection on map, and uses
a text mark for deferred scrolling to the saved character. Its native behavior
was checked visually at wide, narrow and short window sizes.

Schema v2 adds a versioned notebook payload keyed by document UUID. Migration is
transactional and preserves existing documents and bookmarks. The existing state
worker retains failed drafts, reconciles provisional identities, and isolates
Locate from later reuse of an old path. Notebook saves do not overwrite reading
progress or resurrect removed recents. Failed loads remain read-only; failed
closes explain draft loss and offer Keep open. No new production dependencies or
rendering engine were needed.

The [validation record](qa/notebook-validation.json) records 40 passing Rust tests
with and without desktop features, 643 native assertions across the three formats
including encrypted PDF and real process restarts, 11 AT-SPI checks, 10 installer tests, and clean formatting
and strict Clippy. The ordinary release executable was rebuilt without smoke hooks.
Tests use synthetic documents and isolated databases;
manual Orca usability and the broader performance/release gates remain open.

A follow-up review reproduced and fixed two missed notebook cases: restoring a
passage within a soft-wrapped paragraph and hiding the panel before its asynchronous
load completes. Debug-build validation also exposed the existing Papers signal
binding rejecting a null passage origin; the callback now receives the notification
without decoding the unused arguments. Focused native checks and process restarts
pass across all three formats (125 assertions), including these regressions.
Strict Clippy and formatting pass, and the ordinary release was rebuilt.

The intermittent GTK signal-disconnect/frame-clock critical was subsequently
reproduced in a minimal reset sequence. Clearing text during an animated scroll
could make GTK finalize the animation twice during unmap. The pane now stops
scrolling before hiding and resetting; 100 minimal repetitions and the native
application regression verify the fix. Full native runs treat GTK criticals as fatal.

Performance review also removed a quadratic wrapped-line scan: saving a position
deep in a 278 KB paragraph previously spent 6–8 seconds finding its visible line.
The pane now uses native hit-testing and a bounded search over blank space, with
right-to-left and short-wrap regressions. Context capture no longer reads/copies
the complete text, and cursor-only changes reuse the text snapshot. Document
matching and notebook dimensions have one definition each. The repeatable
`notebook` and `notebook-idle` probes record large-note operation costs and idle
resources without introducing production instrumentation or new dependencies.
On the first optimized X11 run, the 278 KB paragraph's visible-line lookup had
a 6.2 ms median (7.2 ms maximum, ten samples). A 1.08 MB multiline notebook had
a 0.46 ms median native edit and 14.0 ms median save completion. A single paragraph
of 278 KB still costs GTK roughly 100 ms to edit/layout; the benchmark records that
limit explicitly. These are direct native operation measurements, not physical
typing or frame-time percentiles.
After 40 page turns, 20 mode changes, and notebook edits, the eight-process app
tree averaged 0.44% of one CPU core over 119.6 idle seconds. Proportional memory
fell from 207.9 to 206.9 MiB, within the existing growth budget. This observation
used X11/Cairo; GPU memory and Wayland behavior were not measured in this run.

Additional qualification uses a private GNOME Wayland compositor with the Vulkan
renderer and actual 100%, 125%, 150%, and 200% surface scales. It covers Markdown,
EPUB 2/NCX, and a 1,200-page PDF, including notebook layouts, selection, references,
save failures, and process restart. An 80-page, 21 MB image-only PDF also exercises
the full native regression flow. The [follow-up evidence](qa/notebook-qualification.json)
records the final binary, checks, and measurements without personal document data.

This caught a fractional-scale restoration defect: GTK could stop its scroll
animation partway while validating text. A single post-layout idle now completes
restoration at the saved text mark without animation. Hiding the notebook or
editing before the callback cancels it; no timer or frame polling remains active
while idle. The regression verifies saved selection and new input taking precedence.
The headless test supplies virtual keyboard input because Wayland requires valid
input serials for primary-selection ownership. It never changes the host display.

Visual review additionally found that a PDF search jump could leave the notebook's
current-passage label describing the preceding page. Papers emits its page-change
signal before the view's coordinates are updated; an ordinary idle can also run
before that allocation. The PDF adapter now refreshes position after a completed
layout frame. Native assertions compare saved references and current position
with the actual visible PDF page, rather than only comparing saved locators.
A separate scanned-PDF regression exposed focus traversal into Papers when a
focused sidebar closed. That traversal could show page 1 while the model retained
another page. Closing the focused sidebar or notebook now returns focus to its
toolbar button; entering Focus mode explicitly focuses the current reading page.
Adwaita's breakpoint transition also temporarily unmaps the reading area and
restores focus. The breakpoint notification captures the locator synchronously, before that
deferred focus restoration, and reuses the existing PDF restore path. Search release itself is unchanged. Regression checks start away
from page 1 and compare the actual visible page through closing, focus and resize.

The ordinary release also passes real Orca announcement generation and keyboard
typing, undo/redo, notebook toggling, and reference rename/follow/removal. The
isolated Speech Dispatcher uses a silent output module. This verifies integration;
it does not substitute for human listening or a reading-usability assessment.

The completed follow-up records 617 full-flow native assertions, 628 assertions
across 12 format/scale cases, and 26 Orca/keyboard checks. All pass, alongside
40 Rust tests with and without desktop features, strict Clippy, formatting and
syntax checks. The record distinguishes the shared-focus test artifact from the
final PDF-only synchronization fix, which has its own full PDF flows and scale
matrix. The ordinary release is rebuilt without the smoke feature.

The follow-up readiness measurements use an observed 1050 × 800 logical window,
125% Wayland scale, and Vulkan. Ten launches and 30 reopens per format gave
launch/reopen p95s of 2.028/0.649 seconds for Markdown, 1.576/0.455 for EPUB 2,
and 1.166/0.070 for PDF. The Markdown launch outlier exceeds the two-second
target and remains in the record. Launches include private D-Bus setup with the
OS cache retained; PDF readiness is a native-ready notification plus 32 ms,
not verified pixel delivery. These observations do not establish input or frame
latency. A repeat X11 notebook probe measured a 0.79 ms median edit for 1.08 MB
of multiline text, but roughly 300 ms for a single 278 KB paragraph. The latter
varied from roughly 100–300 ms across runs and remains a GTK layout limitation;
visible-line lookup is bounded and no longer takes seconds.

With the final optimized build and no concurrent test/build workloads, the
1050 × 800, 125% Wayland EPUB/notebook run averaged 0.134% of one CPU core over
119.6 idle seconds after 40 turns, 20 mode changes and editing. The eight-process
tree's PSS fell from 228.8 to 225.2 MiB, against a 220.5 MiB settled baseline.
CPU, EPUB memory and post-activity growth meet the stated investigation budgets
for this observation. GPU memory and physical frame delivery remain unmeasured.

## Document opening and reload ownership · 10 September 2026

Document opening now owns complete requests, candidate readers and password dialogs, readiness, cancellation, history commitment, directory monitoring, and deferred source changes in `desktop/shell/opening.rs`. Markdown reload retains the working reader until its replacement finishes native layout; startup failure restores that reader and reports the failure immediately. A newer edit during preparation is retained, and reopening the same document captures the latest position and appearance. Home and Close reject late completions; a failed close resumes deferred source changes only after Keep open is chosen.

The [validation record](qa/document-opening-validation.json) records a native red run reproducing loss of the working reader and available reading state after an injected WebKit startup failure, followed by 308 passing native assertions across Markdown source edits, EPUB with rapid replacement, encrypted PDF, and unavailable storage. The expanded checks cover edits during startup, stale readiness and password responses, navigation superseding an opening, and source changes during failed close. All 28 Rust tests pass with and without desktop features, formatting and strict Clippy pass, and the ordinary release executable was rebuilt without smoke hooks. The removed standalone SaveGate test is replaced by native opening-interface coverage. A final review also reproduced and fixed document actions bypassing the mapped-candidate guard and a failed close retaining an older in-memory position than its successful renderer checkpoint. These are functional checks using synthetic fixtures and private X11 displays, not new performance or Wayland qualification.

## Reading-state ownership · 9 September 2026

The reading-state module now owns retained saves, identity reconciliation, Locate, recents removal, and bookmark-save ordering on one worker. The shell supplies stable positions and presents the latest save status; delayed replies do not restore obsolete errors or discard newer progress. The database schema, locator format, debounce policy, and shutdown checkpoint behavior are preserved.

The [validation record](qa/reading-state-validation.json) records 29 passing Rust tests with and without desktop features, including 11 new reading-state scenarios using real temporary SQLite databases. Formatting, strict Clippy, 10 installer tests, and 284 native assertions passed across Markdown with source edits, EPUB, PDF, and unavailable-storage flows. These are functional regression checks, not a new performance or release qualification.

A follow-up review reproduced delayed bookmark and recents-removal failures whose feedback disappeared after a later successful save. Explicit action failures now produce their own high-priority toast while the save banner reflects current status. Native checks hold GTK callbacks until both operations finish, then verify visible failure feedback and unchanged stored outcomes.

## Local installation validation · 6 September 2026

The Make workflow adds dependency preflight, release builds, user-local installation, safe upstream updates, Debian packaging, and uninstall without removing reading data. The current [validation record](qa/local-install-validation.json) includes 19 desktop Rust tests, 18 core-only tests (a subset run without desktop features), 10 installer tests, formatting/Clippy/syntax checks, and 655 native assertions across nine synthetic-document flows. It also records AT-SPI, Wayland crash/database recovery, readiness timing, and idle-resource observations.

The package was rebuilt from ordinary desktop features, compared with the release executable, checked for resolved runtime libraries and a valid launcher, and accepted by an apt installation simulation. Staged installation, uninstall, and isolated build cleanup were exercised. Actual system package installation and dependency/toolchain setup were not applied to the host during this validation.

The accessibility test exposed a traversal race when WebKit replaced a loading tree. The test now skips null AT-SPI children, and the complete accessibility check passed after that correction. The broader manual and performance qualification gates below remain open.

## Delivered behavior

A working Rust/GTK4/libadwaita application opens PDF, EPUB, and Markdown directly. It has a quiet recent-documents home, per-document Scroll/Pages and reading appearance, versioned passage locators, transactional progress/bookmarks, contents/search, Back/Forward, focus, fullscreen, PDF zoom/rotation/page entry, image inspection, and source watching for Markdown. The optimized binary and Ubuntu package are built locally; no system packages or default document associations were changed.

The [PRD](MVP_PRD.md) remains the acceptance baseline. This preview is ready for owner evaluation, not a declaration that every release gate has passed. The linked notebook is delivered; highlights remain deferred.

## Module ownership

- `document.rs` defines durable identity, settings, locators, and validation.
- `notebook.rs` defines the versioned notebook, its saved passages and connected sections, and validation. `notebook/editor.rs` is the only way to change a loaded notebook; `notebook/history.rs` is its private, bounded undo history for text and connections, which coalesces typing by word. `passage.rs` defines quotations, their precise source ranges and exact contextual matching. `desktop/shell/notebook.rs` owns the live editor, responsive layout, asynchronous loading and save presentation; its editing and passages modules own native interaction. The existing reading-state worker retains and persists drafts.
- `desktop/shell/opening.rs` owns candidate preparation, native readiness and cancellation; `navigation.rs`, `reload.rs`, `home.rs` and `closing.rs` beside it own history and links, source watching and deferred reloads, Home, and Close. Active reading state remains saveable until a replacement is ready; candidate failure retains the working reader. Its private state replaces the standalone save gate and caller-managed pending fields.
- `reading_state.rs` owns save retries, provisional identity reconciliation, Locate, recents removal, and bookmark-save ordering on one worker. It holds the only session-to-identity map and reconciles every record before it reaches the store. Operations enter its queue before their replies are awaited, and retained snapshots are independent of reply delivery. The shell supplies stable positions, debounce timers, and presentation; it reads the latest save status instead of replaying status from delayed replies.
- `state.rs` owns schema v3 and the SQLite implementation: a stateless repository for transactional record updates, notebooks, bookmarks, recents, and relinking. Identity resolves from stored data only (an id match beats a path match, and the stored path wins); columns are authoritative over the JSON payload. Reading state uses this implementation directly, including real temporary SQLite databases in its tests.
- `resource.rs` validates archive/resource limits and serves only capability-scoped resources. Every file read is bounded regardless of the size an archive declares. Markdown sidecars resolve within the source directory after canonicalization and must be regular files, judged by the opened file; EPUBs are not extracted to disk.
- `markdown.rs` renders the defined dialect and owns the synthetic publication it is read through: content with stable content-block IDs, a nested outline, the package documents, and heading addresses.
- `desktop/surface.rs` is what the shell reads through: one `Surface` over both readers, the `Event`s they send, and the `Target`s they go to.
- `desktop/pdf.rs` and its modules adapt Papers: loading, links and contents, search, passages, and the reading position. `pdf/position.rs` alone moves the view, by the points `pdf/geometry.rs` finds; it tells the reader's movements from those of the layout. `pdf/job.rs` keeps callbacks off the threads of Papers. No Papers type leaves the module, except to the opt-in native checks.
- `desktop/reflow.rs` owns WebKit setup, local resource delivery, lifecycle cancellation, and the messages exchanged with the page. The native bridge exists only in a named script world.
- `desktop/shell.rs` coordinates a single active document. Beside it, `commands.rs` is the table of what the reader can ask for, `controls.rs` has settings, Focus and the keyboard focus, `navigation.rs` has places and Back, `sidebar.rs` and `home.rs` are components that report what was chosen, and `persistence.rs` and `feedback.rs` save and speak. `history.rs` in the core library is Back and Forward.
- `assets/surface.js` owns the reading position and the order of navigation and layout; `reader.js` connects it to the native side. `publication.js` loads and sanitizes sections and is the only user of the EPUB engine; `styles.js` combines publisher styles with the reader's appearance. `continuous.js` and `paged.js` are the two views behind one contract, `anchors.js` names and finds positions, and `passages.js` owns selected quotation capture, verification and indication. Continuous reading keeps at most five neighboring chapter frames, and more only while chapters are too short to fill a screen beyond each edge. The pinned foliate-js files have two local patches, listed in `vendor/README.md`. Papers' manual bindings add safe rectangle construction, selection-style access, and the rectangles of a match; generated bindings and the engine remain unchanged.

Native calls remain on the GTK thread except work dispatched through Papers' scheduler. ZIP/Markdown resource work uses background tasks. PDFs have a 64 MiB page cache; reflow resources are tied to the active document. Search is capped at 500 displayed matches; EPUB and Markdown show them as they are found, a PDF when it has been searched. Save events coalesce at 750 ms with a two-second maximum requested interval; closing awaits a renderer checkpoint and the final save, with a visible failure and a choice to keep the window open. The checkpoint returns the last known place when navigation takes longer than 1.5 seconds, and has a three-second deadline.

The resource boundary combines a per-document random host, canonical path checks, archive size/expansion limits, an ephemeral WebKit session, navigation policy, content sanitization, document CSP, disabled authored JavaScript markup, and a private native-message world. These are tested boundaries, not a claim that a general-purpose rendering engine has no security defects.

## Review passes and corrections

1. Compiled and linked the actual native engine graph using checksummed development packages extracted into `/tmp`. Initialized all Papers model/context dependencies.
2. Exercised all three native reading surfaces, reviewed screenshots, refined reading width, margins, toolbar placement, sidebar collapse, and focus behavior.
3. Checked location retention, intentional jumps, search/Back, bookmarks, reopening, generation cancellation, and continuous chapter unloading. Fixed passage capture over illustration/whitespace areas and cross-frame Range detection. Distinguished deliberate jumps from layout-only relocation.
4. Tested recovery and renderer boundaries. Fixed encrypted-PDF retry to reuse the original Papers load job. A native debugger traced a warning to an outline job on PDFs without an outline; the adapter now checks that precondition.
5. Built an optimized executable, checked native runtime dependencies, and generated package dependencies from the actual binary with `dpkg-shlibdeps`.
6. Reviewed the implementation again for everyday reliability. Save requests now enter the worker queue before a subsequent open can overtake them. Markdown locators retain UTF-16 character offsets; repairs use resource identity, stable blocks, or a unique context quote, and clearly identify an approximate fallback. Source reloads preserve focus and history, including atomic file replacement. Native restart checks cover a killed app, an interrupted database writer, and closing during layout.
7. Serialized continuous-chapter maintenance with intentional jumps, bounded frames during loading, and cancelled pending frame listeners on disposal. Real WebKit geometry checks cover delayed images, width changes, reverse traversal, and frame release. Added keyboard image inspection, a modal image view with focus return, independently scrollable code/table regions, useful Markdown progress, ordinary heading fragments, and related-file fragment navigation.
8. Retained the borrowed PDF undo context through widget disposal. PDF saving now retains the intended anchor when a layout change clamps its alignment at a page edge, and an entirely blank gutter keeps the last readable passage. Mixed-size PDF tests distinguish readable horizontal panning from empty space beside a narrower page.

One integration detail matters for maintenance: do not register `readero:` as a WebKit *local/file-like* scheme. A reduced native probe showed that classification prevents blob chapter frames from loading. It is registered as secure and CORS-enabled instead. Parent-owned frame handlers also require the sandbox script capability on this WebKit version; publication execution remains blocked by the settings/sanitization/CSP layers. See the documented upstream [WebKit event-handler issue](https://bugs.webkit.org/show_bug.cgi?id=218086).

## Executed checks

The current safe results are recorded in [hardening checks](qa/hardening.json), [build evidence](qa/build.json), and [performance observations](qa/performance-observations.json). The [original native checks](qa/native-checks.json), [original network check](qa/network-check.json), and [first Wayland idle observation](qa/wayland-idle.json) retain the 0.1.0 baseline. Full local screenshots/logs/locators stay under `/tmp`; private document contents and paths are excluded from deliverable evidence.

- **16 passing Rust unit/integration tests** cover state persistence and relinking, corrupt/newer databases, failed-save rollback, cancelled-open recents, versioned location validation, stale generations, Markdown escaping and block identities, directory/symlink escapes, malformed archives, excessive expansion, save-before-open ordering, original-locator compatibility, and unique Markdown heading fragments.
- Strict Clippy covers authored targets and the opt-in native smoke driver. Formatting checks cover authored Rust and renderer JavaScript/CSS; upstream code is kept intact.
- Native smoke flows exercise opening, Scroll, Pages, warm appearance, contents jumps and Back where an outline exists, search, bookmarks, focus, and reopening. Reflow assertions check that the referenced passage is actually in the viewport, in addition to comparing stored locators.
- The synthetic hostile EPUB includes scripts, event handlers, an external image, a file iframe, and a form. The native bridge is absent from its main world and authored execution stays disabled. A loopback test listener received **zero automatic requests** during the full hostile-publication reading flow.
- All three representative personal technical EPUBs passed 20 mode/font changes with visible passage anchors and at most five mounted chapter frames after settling.
- Actual Wayland checks passed Markdown reading/navigation/resume, watched source edits and atomic replacement, related-file headings and Back/Forward, and the restart recovery probes. Xvfb/Cairo is used for isolated reproducible runs; those screenshots are not evidence of GPU performance.
- The mixed portrait/landscape PDF fixture and encrypted fixture exercise mode changes and horizontal restoration at all four rotations in both modes. An empty gutter in a mixed-size document is not treated as a readable panning target.
- Actual WebKit checks preserve the exact Markdown character offset after insertion/deletion before a passage, repair an edited block by unique quote, avoid guessing duplicate quotes, and keep Unicode excerpts well formed. Delayed image loading and width changes keep the captured passage within three pixels in the dedicated geometry fixture.
- Forced process termination preserves committed position/settings/bookmarks. Killing a writer after dirty-page spill leaves a rollback journal; reopening recovers the preceding commit and passes SQLite integrity checking. Closing immediately after a layout request preserves the intended position and new settings.
- AT-SPI exposes the native controls, named reading modes/appearance action, semantic headings, and document text. This is a tree inspection, not an Orca usability session.
- An unavailable data directory leaves the document readable and shows a persistent saving-error banner. Password tests use an original encrypted fixture and never store a password in reading data.

## Performance observations

The new readiness probe uses the optimized native app on Wayland, with no smoke-navigation delays. For the original Markdown tour, **10 independent launches** had a readiness p95 of **1.493 s**, and **30 reopens** had a p95 of **0.482 s**. For representative technical **epub-02**, the corresponding values were **1.385 s** and **0.460 s**. Individual observations and probe binary hashes are retained in the safe JSON report. A launch includes private D-Bus setup; the OS file cache was not cleared. Reflow readiness requires a stable renderer and a visible passage, but input latency and frame delivery are not measured.

On **epub-02**, after **40 turns and 20 mode changes**, a valid **119.38-second** idle observation measured **0.302% of one logical CPU** across the **eight actual app processes**. Settled process-tree PSS was **194.56 MiB before activity**, **210.61 MiB at the start of idle**, and **216.29 MiB at its end**; the observed idle peak was **221.90 MiB**. Growth stayed below the stated investigation threshold. GPU memory was not measured. The first attempt incorrectly included private desktop helpers whose process set changed; it was rejected and replaced by actual descendant-tree sampling.

These are encouraging diagnostic observations, not full PRD performance qualification. The window was the application's default **1080 × 820 logical pixels**, rather than the PRD's proposed fixed test size, and refresh/scale/power settings were inherited without normalization. The observation does not establish battery behavior, frame-time percentiles, very large-document behavior, or comparative performance against Papers/Foliate. The earlier 0.1.0 one-minute Markdown observation remains available separately.

## Qualification still required

The complete PRD performance protocol remains open: controlled frame-time/input distributions, battery behavior, GPU memory, long-session profiling, the wider ordinary corpus, and comparison runs need further work. The new observations are explicitly scoped above; passing selected native flows does not establish all release gates.

Human Orca usability, the wider real-document corpus, and the complete move/upgrade
matrix still need broader qualification. Notebook checks now cover the 100–200%
Wayland scale matrix, synthetic large/scanned PDFs, and EPUB 2/NCX; that does not
establish compatibility with every publication. The owner should complete at least
five ordinary reading sessions across their actual formats and preferred modes
before declaring the MVP finished. This pass does not replace that daily-use assessment.

The package has been inspected and its dependency resolution checked without installing it into the user's system. Cross-distribution support is not promised. Markdown resources outside the source directory tree are currently refused; there is no broader folder-grant UI in this preview.

## Reproduction

See the build and smoke commands in [README](../README.md). Use `--edit`, `--protected-fixture`, `--storage-failure`, `--rapid PATH`, `--stress`, or `--wayland` for specific flows. The fixture generator creates original PDF/EPUB/adversarial inputs. The protected fixture is created with pypdf by encrypting that original PDF with the documented test-only password `readero-fixture-password`.

The native smoke driver, qualification probes, and resource logging are behind `--features smoke` and absent from normal builds. Read-only renderer diagnostic helpers remain in the private script world. Rebuild without that feature before packaging. Local test logs may contain resource names; retain only the boolean `checks.json` summary when sharing results from personal documents.
