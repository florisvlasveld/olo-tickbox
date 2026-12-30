# Building and testing

How Tickbox is built and tested, and what was learned on the way.
[DESIGN.md](DESIGN.md) says how the app works inside, [UX.md](UX.md) what each
window does.

## Where things are

- `engine/`: the crate `tickbox-core`. The copy of the tasks, the queue of
  changes, the sync, the date and Quick Add readers, and the stand-in
  Todoist. It draws nothing.
- `app/`: the crate `tickbox`. The windows, the reminder service, the command
  line and the word catalogs (`app/words`).
- `data/`: the desktop entries and the icon, which `tools/icon` draws. Olo has
  simpler drawings for its own icons' small sizes (the classes `upto32` and
  `from48`). It doesn't do that for another program's icon: that one shows
  everything in the file at every size, and a scalable icon goes before any
  picture of a set size. So ours is one drawing with thick circles and lines.
- `tools/`: building, packing, installing and the tests of the whole program.
- `ci/`, `.github/workflows/build.yml`: the build for GitHub.
- `work/`: ignored by Git. The Olo checkout, logs and pictures go there.

## Building

`tools/build v2026.12.29` checks Olo out at that tag in `work/olo-v2026.12.29`,
copies `engine/` and `app/` into it and builds them with Olo's toolchain. It
patches nothing in Olo. `--test` and `--clippy` run the tests and clippy for
these two crates, `--release` makes the program to install.

- With `OLO_SRC=~/some/clone` the checkout is a shared clone of that one and
  copies no objects.
  A tag that clone doesn't have comes from GitHub, and the clone stays as it is.
- For the next Olo release, rename the checkout to `work/olo-NEWTAG` and run
  `tools/build NEWTAG`. It keeps what cargo built of other people's crates.
- `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0` keeps the tree small. Use the
  same values each time, also for a `cargo` command of your own in the checkout, or
  everything is built again. The first debug build
  took 3 minutes 45 seconds on an M1 Pro.
- To see a new test fail without its fix, build a copy of the older sources with
  the same tree: `tools/build TAG --tree work/olo-TAG` from the copy's folder.
  A copy that differs gets the time of the build. With the times the files had,
  cargo took older ones for built and tested the program before them.
- The sources are formatted with this repository's `rustfmt.toml`, edition
  2024.
- `TICKBOX_RELEASE` is the release that About and `--version` name. Without
  it they name the Olo tag and "dev".

`tools/package BIN TREE RELEASE ARCH OUT` makes the archive of a release.
`tools/install.sh PREFIX` and `tools/uninstall.sh PREFIX`, run from an unpacked
archive, can be tried on an empty folder as the prefix. Give them a `HOME` of
their own as well, because the login item is in the home folder.

## Tests

| What | How |
| --- | --- |
| The engine against the stand-in, the readers, the catalogs | `tools/build TAG --test` |
| The whole program on test desktops | `tools/app-test`, or `tools/app-test NAME` for one |
| The layout of the windows | `tools/ui-lint --review --screen 2560x1600 --scales 1,1.25,1.5,1.75,2` |
| The tiled layouts | `tools/ui-lint --tiles --screen 2560x1600 --scales 2` |

`tools/app-test` and `tools/ui-lint` need some of Olo's own programs, built in
the same checkout: `cargo build -p app_server -p olo-bus -p olo-session
-p olo-notifications`, and for the lint `-p olo-fakesound`. GitHub runs the
first two rows, the second with the x86_64 Tickbox it just built and the
programs of Olo's release (`TSESSION_PROFILE=release` takes them from the
checkout's `target/release`). Nothing is published when one fails. The layout is
checked by hand before a release.

A Tickbox can be tried on another Olo than the one it was built in, such as an
Olo with changes of its own. Make a folder with that Olo's `tools` and `data`, and
in `target/release` copies of `olo-app-server`, `olo-session`, `olo-bus`,
`olo-notifications`, `olo-deskbar` and `olo-palette`, the `tickbox` to try, and
`examples/standin` and `examples/github` from a checkout of `tools/build`. Then run
`tools/app-test` with `OLO_TREE` naming the folder and `TSESSION_PROFILE=release`.
Two runs at once need a `TSESSION_DIR` each: a test's desk is a folder with the
test's name in there. Make that folder with mode 0700, or no test starts, and keep its
path short, because the sockets are in it.

Don't ask `olo-session` for its version. It takes no `--version` and starts a
session instead, on the next free display. `git describe` in its checkout tells
which Olo it is.

The test desktops don't repeat a held key. On a busy computer a key is let go
late, and "the" was typed as "tthe".

Olo moves a column past one other at each move of the pointer that it hears,
and a busy computer hears fewer. So a test holds the title until the column is
where it should be.

The tests can run in parts at the same time, such as three commands with a third of
`--list` each. Every test needs a name of its own for its desktop, and `app-test` stops
at the start when two have the same.

Run `tools/app-test --jobs 8` a few times before a release. On a busy computer
things happen in another order. Two faults of Tickbox showed only there: a
snooze that was lost, and a token said to be refused that wasn't.

A busy computer can be had in one test without any load: stop Tickbox with
SIGSTOP, type, and let it go on with SIGCONT. All the keys then wait for it
together (`what_is_typed_behind_a_letter_is_for_what_it_opens`). A command
through the socket goes another way than a key and can come before it, so wait
for what the key does and then give the command.

A window that opens has the keyboard only after Olo's display server gave it,
and until then the keys still come to the window behind it. What opens a window
by a single letter goes through `Main::by_letter`, and the field that is typed in
takes what came too early with `panel::catch_up` in `window_activated`. A new
panel with a field needs that line too.

The other way round, a panel that closes gives the keyboard back a moment later. A
command that is chosen in Quick Find comes before that, and a panel that it opens would
then be a dialog in place of one that hangs at its task. So it waits for
`window_activated` (`Msg::Found`), or for half a second when the keyboard went
elsewhere.

`tools/ui-lint` is Olo's lint with Tickbox's windows. In a new build tree it
needs `cargo build -p olo-fakesound` first: without that it lints nothing, and
says so for every window. It leaves out:

- "not in the keyboard profile": Olo's profiles know only Olo's own apps, so
  every key of ours would be reported. `tsession review` still prints these
  lines, under "menus".
- What the card has in common with the list under it, while a card is open.
  The two are layers, and the lint reads them as one.
- The room between the last subtask's circle and New Subtask, which are two
  lines of one list.

`--text 11..16` and `--spacing compact|standard|roomy` open every window in
those sizes. After a change to a row, run the lint for the two ends, 11 with
Compact and 16 with Roomy, and compare a picture of the usual sizes with the
release before.

On a busy computer the lint can look at a panel before it has grown to its
height. It then says that the lowest field "runs past the window", at the first
look alone (`light 2×`, and nothing at `dark 2×`). Run that entry a few times on
its own before looking for a fault in the panel.

An entry in `THEN` gets commands after its window opened, such as
`layout:calendar`. With `--language de --check-words` the lint runs in German
and names the words that stayed English. Olo's own print panel is English in
every language.

`tools/pictures` makes every picture in `docs/` again, against the stand-in. Run
it after a change that can be seen, and look at them.

## A test desktop

`tools/desk` starts the app on a desktop without a screen, with a home, a bus
and a stand-in Todoist of its own. `tools/desk` alone says what it can do. For
example:

```
tools/desk start a 2560x1600 --dark --scale 2
tools/desk app a
tools/desk do a "show:#Kitchen"
tools/desk shot a /var/tmp/kitchen.png
tools/desk stop a
```

The stand-in's accounts are `empty`, `ordinary`, `dutch`, `full`, `huge`, `free`,
`over` (more projects than its plan allows) and `shared`.
`tools/desk tell` makes it refuse, stumble, hang or change something as
another device would.

What helps to know about it:

- `TICKBOX_SERVER` and `TICKBOX_SECRETS` go together. With only one of them
  the app refuses to start, so a test can't reach the real keyring and a
  real token can't reach a test server.
- `TICKBOX_NOW=2026-12-23T14:20:00+01:00[Europe/Amsterdam]` sets the clock of
  the app and of the stand-in, and it runs on from there. Read the time with
  `sync::now()` or `hub::now()`, never from the system, or a test on a set
  clock is wrong around midnight.
- Olo's language is a setting (`set_settings` on its socket), and `LANG`
  changes nothing. An open window takes a new language at once.
- A menu that is open is a window of its own in the tree. Its rows are
  `MenuItem`s, and Down and Return choose one.
- Olo answers a command it doesn't know with `"type": "error"` and nothing else
  happens. `tools/desk ipc` and the tests' `ts` fail on that answer. Two tests
  and `tools/pictures` sent `maximize` for a while, which doesn't exist, and
  looked at a window that had kept its size. The command is `toggle_zoom`. The window
  gets there in steps, over a third of a second, so a test waits until Olo says
  `zoomed` (`T.zoom`) before it measures anything.
- A panel that hangs (Display…, the date) is in Olo's list of windows only as a
  frame in the `popups` of the window under it. The app's own tree has it by its
  title, without its place. In a test, `T.panel` finds it, `T.nodes(title)` reads
  it, and `T.click` and `T.press` find its place by its size.
- It is Olo's `tools/dev/tsession` underneath, which runs programs from the
  checkout's `target/debug`. `TSESSION_DIR` must be a folder of our own with
  mode 0700.
- Its display can be called `wayland-1`, like the person's. It isn't the same
  one, because `XDG_RUNTIME_DIR` differs. Never load a test desktop's
  environment into your own shell.
- Olo remembers a window's size for each app ID and title. A picture at
  another size needs a new desktop.
- Desktops with different names run side by side.
- A notification that is still sliding in takes no clicks.
- A notification that follows another one needs a number of its own
  (`notes.new_id()`). The end of the first can be heard after the second
  shows, and with one number between them it ends both.
- A window answers on its socket before its first picture is on the screen.
  A click then goes past it, and `list_windows` says that it is 0 points wide.
  Ask `{"window_picture": SURFACE}` until it says `ready`, as the tests' `drawn`
  does.
  A command is lost the same way: Olo waits 0.4 seconds for the window's answer,
  then says `"ok": false`, and the first picture has taken 2 seconds with nine
  desktops at once. So `T.app` waits for it too.
- Olo's palette lists other programs under Other Apps, after Ctrl is tapped
  a second time.

## Night Light

Olo sends it to the screen as a colour matrix (`crates/app_server/src/night.rs`),
so a screenshot never has it. To judge a colour at night, multiply the
picture's red, green and blue by what `white_point(3600)` gives there: 1,
0.769 and 0.585.

## Olo's kit

- `style::hline_above` draws a line whose lower side is on an edge. A line
  drawn at `bottom - 1` leaves a gap at 1.75×.
- A bar that touches the window's edge paints its own ground.
- A program can't add to Olo's word catalogs. `words::w`, `say!` and `count`
  look in ours first, then in Olo's.
- An update in place: when the program's file is replaced, Olo's kit starts
  the new one in the same process and the window comes back as it was
  (`win::Kept`). It waits while a form is open. It starts when the process gets
  SIGURG, which olo-session sends for Olo's own programs only. So Tickbox
  watches its own file and sends itself that signal (`update::follow`). The
  reminder service sees the new file too. Up to 2026.12.25-4 a window didn't: there
  it takes `kill -URG` or a restart.
- The same new start follows when Olo starts its display server again, which an
  upgrade of Olo does. The windows are gone by then, so what holds an upgrade up
  (`upgrade_waits_while`) must let go once `olo_kit::compositor_lost()` says so.
  Tickbox waited for a form there. It had no window left, and it took every
  launch that came after. `tsession reload` does this to a desktop that was
  started with `--session`.
- A handle's `is_open` asks whether the window's looper runs. A panel that hangs
  is on the looper of the window under it, so for a panel that was closed it
  says yes as long as that window is there. `panel::Here` counts such panels.
- Olo's keyboard profiles list Olo's own apps. Our menu keys work, but they
  can't be changed in Preferences and Keyboard Shortcuts… doesn't list the
  single ones. That is why Tasks ▸ Single Keys… exists. `SINGLE` and `AFTER_G` in
  `win.rs` say what each one does, and Quick Find shows them from there. The list of
  Single Keys… is `LETTERS` in `panel.rs`.
- `ScrollView` with `auto_hide` gives its bar 14 points of what it holds. Text
  that was broken for the full width is then cut, line by line. A column of the
  board has a set width and its bar beside it (`app/src/more.rs`).
- `SlimScrollBar` is told where the view is when it is made, so it has to be made
  again for each step. `more::Bar` is a small view that does only that. It hears
  of the scroller with `on_scroll_of`, and the window around it isn't laid out
  again.
- What scrolls only up and down takes a sweep to the side as well, and scrolls up
  or down by it. Olo does this on the display thread, before a view hears of the
  sweep. So the board stood still when two fingers went sideways over a long
  column. What is to leave such a sweep to its surroundings has
  `overflow_scroll` (both ways) and nothing to scroll to at the side
  (`more::upright`, and the columns of the board).
- `app/src/sweep.rs` makes one step of a sweep, with the glide after it. A
  notch of the wheel comes in over some frames, and how far it goes is a
  setting of Olo's, so its first points count and the rest is let go.
- A new `ListModel` or `ScrollHandle` needs a new element ID too, or the list
  keeps drawing the old one's rows.
- A list draws a row again only when the row's key changed. Whatever it shows
  belongs in the key, also a person's picture that arrives later
  (`faces::turn()`).
- A canvas with a `paint_key` isn't drawn again while its key stays the same.
  A click handler that reads a place noted while drawing then has nothing to
  read, because the handler is new and the drawing is old. Ask
  `cx.listener_bounds()` instead. Links in an open task failed that way.
- A small window uses `panel::form`, which has no ground of its own, and
  opens with `panel::small`, so that it fits its content.
- A panel that belongs to something in the window opens with `panel::hang`,
  which makes a popup, as a menu is. `view::does_here` tells it what was
  pressed, and `Main::place_for_panel` finds the task for a key. It needs a
  window that is active. Without one, or without a place, it is a dialog.
- A window in which nothing has the keyboard doesn't hear Escape. `panel::form`
  therefore takes the keyboard while no field in it has it. Reminders had no such
  field, and Escape did nothing there.
- A change is in `book.shown` only once it is on the disk, a moment after it was
  made. A field that waited for that before it emptied kept the old title, and
  who typed on wrote behind it. So a line empties at Return and gets its text
  back when the disk refuses it, and the next task finds its place in a world
  with the unsaved ones in it (`Main::enter`). A test can hold the disk with
  `BEGIN IMMEDIATE` on the copy.
- One task can stand in a list or on a board twice: under the task it belongs to
  and for itself. `Main::on` is the task with the keyboard and `Main::on_row` says
  which of its rows. Whoever looks for a row by its task asks
  `row_with_keyboard`, or the arrows go round between the two.
- Olo hands a program the presses beside its own popup, and closes nothing. The
  window under it calls `panel::press_in` for every press.
- `stop_propagation` in `on_window_mouse_down` doesn't keep a press from the
  frontmost element, and the click that follows starts afresh. A press beside a
  panel opened the row under it that way. So a window with panels ends with
  `panel::guard`, a clear layer that takes both.
- Olo puts a popup on the other side of its anchor when there is no room, and
  when that has none either, slides it over the anchor. It doesn't tell the app
  where the popup went. So `panel::hang` takes about how high a panel gets, and
  opens it beside its anchor unless it surely fits below or above.
- A popup has none of what Olo's frame does for a window: ⌘W, the tips of text
  that is cut, and a second press that closes a field's menu. `Hung` does the
  first and the last itself.
- `Para::new(…, Some(1))` leaves out the word that doesn't fit, all of it. An
  address in a title was gone that way. `Rich::one_line` cuts inside the word.
- A text field says `Typed` for characters that were typed and `Changed` for
  every change by a person, so also for Backspace, a paste and Undo. Listen to
  `Changed`: the date and the reminder panel went on with a text that had been
  deleted. `set_text` says neither.
- Return in a field is the default button's, and the field's own `Entered`
  comes only when there is no such button or it is disabled. The reminder panel
  closed on Return and lost the time in its field, because “Done” was the
  default. Now “Add” is, while there is text.
- `TextField::no_controls` leaves out line breaks as well, because they are
  control characters. A field of several lines never has it. Nor has a field
  that wraps and holds a title: a paste over two lines made one word of the two
  at the break. `lit::keep_unbroken` puts a space there. `engine/src/edit.rs`
  takes the other control characters out of descriptions and comments.
- `TextField::set_colors` does nothing in a field of several lines. So
  `app/src/lit.rs` draws a ground under the words that were understood, and the
  field draws its text over it. It breaks the text at the same width as the
  field does. A field of one line that is wider than its box scrolls sideways,
  and the kit doesn't tell how far, so there the words are coloured instead.
  While an input method composes, the field says nothing to its owner, and the
  grounds stay where they were until it is done.
- A field's own `is_focused()` says what its last picture said. The view that
  holds it asks the `Child` (`self.about.is_focused(cx)`), and draws again with
  `on_focus_changed` when it paints the keyboard's frame itself.

## What agents read

- `olo-screen click --name` takes the first thing that has exactly that name and
  can be used, in the order of the tree, and clicks its middle
  (`apps/screen/src/find.rs`). Tickbox told of a task's circle before its row,
  so a click by name completed the task. In a table the middle of a row was the
  date. The views tell of a row first now, and `told::rows` gives each row a
  middle that opens it, once the window has told what it has. `by_name` in
  `tools/app-test` picks as Olo does.
- The kit's column list names a row by the words of all its cells, and tells of
  it after them. `told` gives it the title as its name and the rest as its value.
  A cell of the app's own has to record itself (`table::says`).
- `UiNode` has no word for "folded". A heading says it in its value, and an arrow
  is a `ToggleButton`.
- A test that measures a card or a row by its node measures what an agent is
  told, which can be less than what is drawn. That goes for the names under a
  New Task line too, where they lie over a circle. And the tree has what is cut
  off by the part that holds it: whether something can be seen is a question for
  the picture.
- `layout:` is a change that is saved first. `do` returns before the view is
  another, so a test looks for a thing's place after that, and not once.

## New versions

- `olo-app-update` does the work, from its own repository. `APP_UPDATE` in
  `tools/build` is the commit of it. `OLO_APP_UPDATE_SRC` names a clone on this
  computer to take it from, and is needed only for a commit that
  `work/olo-app-update` doesn't have yet.
- `TICKBOX_AS=2026.12.25-4` gives a build a number, so that there can be a newer
  one. It works only while `TICKBOX_SERVER` points to this computer. Without it a
  build from source is `-dev` and never asks.
- `TICKBOX_UPDATES_FROM` has the address of the stand-in for GitHub
  (`target/debug/examples/github FOLDER`). In a test without it Tickbox has no
  updates at all, so that a finished release can be tested without asking GitHub.
- The Olo it finds is the one whose `olo-session` is first on PATH. The class
  `Updates` in `tools/app-test` makes one that says any release, one that was
  built in a clone with a release in it (`source`), and one that tells nothing. It
  makes the releases that GitHub has, too.
- Olo looks up the title, the words and the buttons of an alert as if they were
  English (`of_text` in the kit's `alert.rs`), also what `w` has translated. A
  translation that is another English word there comes out wrong: French
  “Installer” became “Programme d'installation”. So Install goes there in English.
- Olo finds the button for Escape by the English "Cancel", and takes the first
  button where there is none. An alert whose first button does something needs
  "Cancel" in English. One that is closed from its tab answers `None`.
- After a release, the one before it can be tried for real: install its download
  with `install.sh` in a folder under `/var/tmp`, and run `tickbox --check-update`
  and `tickbox --update` there with `env -i`, a home of its own and that `olo-session`
  first on PATH. It needs no window and no account. `--update` restarts only what
  runs from the file that it replaces.
- The build for aarch64 can be fetched from the running workflow (`gh run download RUN -n
  tickbox-aarch64`) about 20 minutes before it is published. So it can be tried on
  another Olo first, and the run cancelled when that fails.
- `BUILT-FOR` in the archive is read by every Tickbox that updates itself, and
  its `bin` and `share` are placed as they are. What `install.sh` does beyond that
  an update doesn't do. A test compares the two.

## The command key

⌘ comes to an app as the right Ctrl. `Modifiers::platform` is never set, so ask
`win::with_command`.

On a Mac's keyboard `app_server` sends some keys as others to every app whose ID
doesn't begin with `olo.`, and Tickbox is one of those
(`crates/app_server/src/keymap.rs`):

| Pressed | What Tickbox gets |
| --- | --- |
| ⌘↑, ⌘↓ | ⌘ with Home, ⌘ with End |
| ⌘←, ⌘→ | Home, End |
| ⌘⌫ | ⇧Home, then ⌫ |

So ⇧Home may do nothing in a list: ⌘⌫ once went to the first row and asked to
delete that task. The test `the-command-key-is-heard` has all of this.

## Text size and spacing

`app/src/sizes.rs` has the person's two choices and every measure that follows
from them. Whoever draws a task, the sidebar or a day asks `sized()` for the
text's size and a row's height, and never writes `PLAIN_SIZE` or a number.

- A height goes through `line()` if a sign of 16 or 18 points stands in its
  middle. `line()` gives even numbers. In an odd row the sign is half a point
  off, which shows at 1×.
- Text stands on a whole device pixel, and a sign centred on the row can be
  one off its name at 1.25× or 1.75×. `marks::level` gives the middle of the
  capitals as they are drawn.
- Smaller text beside a title goes on the title's baseline. Centred on its
  own it can be a pixel higher.
- `TextField::font_size` is for a field that is being made. `refit_field` in
  `win.rs` takes an open field out of its view and puts it back with the size,
  so it stays the same field. A new one in its place has no keyboard until its
  first picture, and on a busy computer a letter typed after ⌘+ was lost.
- A list that is drawn again in another size goes through `sizes::stays`, which
  keeps the row that is looked at in its place. The header grows with the text
  when it has a description, and the list goes down with it. `view::lower` says
  how far, and `list::refit` and `board::refit` count it in.

All windows share one copy of the settings (`Settings::shared`), and
`Told::Settings` tells them of a change. Each window had its own, and saving
wrote the whole of it, so a window that had been open longer could put an old
choice back.

## What moves

`app/src/motion.rs` has it, and `docs/UX.md` says what moves and what doesn't.

- A list is laid out as it will stand, and `Slide` has where each row is on its
  way there. What draws or finds a row asks the slide (`span`, `line_at`,
  `Column::stands`). What scrolls to one asks where it will stand (`rest`).
- How far a movement is follows from when it began. A frame that doesn't come
  delays nothing, and a second edit goes on from where the rows are.
- `Main::go_on` runs before a window is laid out. It asks for the next frame
  only while something is on its way. How far a tick, a light or the sparks are
  is part of the key of their drawing, so only what moves is drawn anew.
- Don't use Olo's `paint_again_within` for a movement. A window has one clock
  for it, which is set for the first that asks, and a later one that asks for
  less waits for that. In the calendar the line of the present hour asks for the
  next minute, and a circle stayed empty until then.
- `Main::here` says that an edit was made in this window a moment ago. An edit
  that should move sets it. Without it a list changes at once, which is what the
  sync needs.
- Rows are matched by `keys`, which ask `Book::now`: a new task gets its real ID
  while its row is still moving.
- `partly` fades a row by covering it with the ground. Fading its pieces shows
  the ring through the pale middle of a circle.

Olo's Reduce motion is read at each frame (`motion::moves`), and Olo draws every
window anew when it changes. So what is on its way ends there at once.
`olo_kit::reduce_motion` came with Olo 2026.12.29, which is the oldest that
Tickbox builds for now.

`TICKBOX_MOTION=300` makes everything 300 times slower, the wait of a completed
row too, so that a test or a picture finds a movement under way. With
0 nothing moves, and with `300,1` the wait stays what it is. In `tools/app-test`
that is `T(name, motion=300)`. `t.frames()` counts what was drawn and `t.wakes()`
how often the window woke up: Olo draws no frame that looks like the last one,
so a movement that never ends shows in the second alone.

A movement that stops halfway is harder to see. A sync or another movement draws
the window once more, and then the end is there after all. So count the frames,
or give the movement nothing beside it that lasts longer
(`a-circle-fills-beside-the-line-of-the-hour`, `sparks-fly-to-their-end`).

On a busy computer the first picture of a movement can stand for longer than two
looks of `t.still`. The test then clicked 14 points below the comment field, and
the letters it typed were commands. A card rises by 8 points since, and the whole
bar of the comment takes a click.

To try a deliberate fault, change the copy under `work/` and `touch` its files
after you put them back. Cargo goes by their dates, and would keep the faulty
program.

`app/src/cheer.rs` has the goals. `Stats::reached` says whether the tasks that
were just completed are the ones that reached a goal, so nothing has to be known
of the count before. Todoist may count a task a moment after it took it: when
the last ones are missing from the answer, it is asked once more after three
seconds.

Look at a movement at its real speed too. Slowed down, nobody saw that a
completed row went as an open one.

## Words

Each word a person reads is an English literal in `w("…")`, `say!("…")` or
`count(n, "…", "…")`. To add one, write its translation in each of the twelve
files in `app/words`. `app/src/words.rs` has the format. The app's tests
name every word that a language lacks, and every translation that lost a
`{}`. They read the code, so they miss a word that comes from a list. The
window test `every-menu-is-in-every-language` looks up what the menus show.

Look at a new window in German, Russian and Japanese before it is done. German
and Russian have the longest words. Japanese puts the month before the day, so
a date or a range comes from `words::span` and its neighbours, never from
pieces put together in the window. A column that holds a word takes its width
from the word.

The Dutch follows Todoist's own app where that has a word for the same thing:
Aankomend, Over tijd, Herplannen, Omschrijving, Weergave, Verantwoordelijke.
Olo's catalog has other words for some of them, so those have a line of their
own. The way a person is addressed stays Olo's (“u”).

Olo's catalogs write Monday, Saturday and Sunday with a capital in languages that
have none for a weekday (“Zaterdag” beside “dinsdag”). `words::weekday_in_line`
writes all seven alike, and `words::begun` gives the capital that starts a line.

Tickbox is called Tickbox in every language and every script. A test keeps the
name in each sentence that has it. It also fails when Olo's own catalogs get a
word "Tickbox", because Olo looks up the title of a window there.

An open window takes another language at once. Olo draws it anew, and
`Main::respeak` lays its lists out again, because their headings and dates are
laid out as text. A field that is made once has to get its name and hint there.
A small window, such as Quick Add, keeps its title and hints until it is closed.

A word that Olo's catalog has with another meaning needs a line of its own.
Olo's "Complete" is an adjective in most languages, for example, and ours is
what you do to a task.

## Reading dates

The forms are the ones in Todoist's help centre, in English, Dutch, German
and Spanish. The account's language is tried first, then the desktop's, then
English. `engine/tests/words.rs` has every form with the day it gives. Where
the help centre doesn't say, we chose:

- "Friday" on a Friday is a week later.
- "Later this week" is two days from now and Friday at the latest. From
  Friday on it is the next day.

- "voor" before an amount is a length in Dutch: the help centre has "Vandaag
  21:00 voor 2u". So "voor 1 uur" is an hour long, and "voor 17 uur" is 17 hours
  long. A click on the marked words makes them ordinary text. "voor 17:00" is a
  time.

A repeat goes to Todoist in the person's words. Tickbox works out the next
date only to show something while there is no network, and takes Todoist's
date when it comes.

## Filters

`engine/src/filter` reads a query into a tree and tries it on the kept copy.
The words come from Doist's SDK, in 19 languages. `tools/filter-words SDK` writes
`words.txt` and the test rows again from a newer checkout of it.

The help centre says what each query means, but not always exactly. There we
chose:

- `7 days` is today and the six days after it. `-7 days` is the seven days
  before today.
- `overdue` looks at the day only. A task from this morning isn't overdue
  tonight.
- `due` and a bare date look at the date, and at the deadline of a task
  without a date. `date:` looks at the date only.
- `no date` is a task without a date. `no due date` has no deadline either.
- `no time` has a day and no time. Such a task is neither before nor after a
  time on its own day.
- `first day` is the first of next month.
- A name matches whole, whatever its capitals. `*` stands for any letters.
- `assigned by: me` is what I gave to others.
- `search:` finds its words anywhere in the title or the description.
- `##` with a folder's name takes the projects in that folder.
- `workspace: My Projects` takes the projects that are in no team.

A query about dates is sorted by date, then priority. Another is sorted by
priority, then date. Each part between commas is a list with its own heading.
The calendar shows the parts as one.

`GET /tasks/filter` takes a query and could settle most of these on a real
account by reading only. Nobody has done that yet.

## A copy an older Tickbox made

Todoist sends only what changed since the last sync. When the copy starts to
keep something it left out before, raise `READS` in `engine/src/sync.rs`. An
older copy is then read in full, once.

## Views that aren't sent

A layout, an order or a hidden column is a command to Todoist, like any other
edit. While Read-Only is on it goes to `Hub::look`, which shows it and queues
nothing. A new kind of view command belongs in `Command::is_look`, or Read-Only
greys it out without a reason.

## A title that is changed

`quick::Typed` keeps which letters of a title were typed since it was opened. The
field tells only its text and its cursor, so each change is compared with the text
before it. A word that was there looks like the same word typed again, and only the
cursor tells which of two is new. After ⌘Z the letters come back as what they were:
the field has a step to redo then, and `Typed` looks the text up among those it saw.

`quick::reread` reads the line with every other word masked by as many bytes. So
the marks stand where the words stand, and `within` cuts them out of the real line.

## Texts that are too long

Todoist takes 500 characters for a title, 16,383 for a description and 15,000
for a comment. Over that the field says "12 too many", Return waits, and the
card stays open until the text fits or the person throws it away.

## Push

`engine/src/push.rs` listens on Todoist's undocumented push address.
`"push": true` in `~/.config/tickbox/settings.json` turns it on. No window has a
switch, because Todoist doesn't let us in: on 2026-12-25 the address answered
403 to a real account, with and without a `User-Agent`. Its web app may
pass because of where it says it comes from. Tickbox doesn't pose as another
app, so push stays off and the timers do the work.
`tools/first-look --listen` tries it once.

## What we assume about Todoist

The stand-in answers as Todoist's documentation says. Where the
documentation is silent, it does what we think Todoist does. If that is
wrong, the app and its tests are wrong together. `tools/first-look` reads a
real account once and says where Todoist differs. It asks for the token
itself, sends no change and prints no titles or names.

Read from a real account in Dutch, on the Pro plan, on 2026-12-24:

- Every field we read exists under the name we expect.
- A sync token that Todoist never gave gets a full answer with `full_sync`
  true, and no error.
- When nothing changed, the answer is empty. `completed_info` isn't in it.
- A full answer has `stats`, with today's and this week's count. Whether a later
  one brings them when they change isn't known, so the app doesn't rely on it
  and asks `tasks/completed/stats`.
- An ID that Todoist can't read gets 400. Whether a task that was deleted for
  good gets 404 isn't known yet. The app treats both the same: it keeps its
  copy, under No Longer in Todoist.
- The tasks of an archived project aren't in `/sync`, and neither is the
  project.
- All repeating dates but one were read. "elke 2 weken maandag" wasn't, and is
  now.

Learned by writing, on 2026-12-25, in a project made for it
(`tools/first-writes`). The stand-in does the same now:

- A command sent twice with the same `uuid` is carried out once, and the second
  answer names the same task. The same `temp_id` under another `uuid` makes a
  second task.
- An answer to commands holds the objects they changed. A refused command
  doesn't stop those after it, unless they need what it would have made.
- The words of a view (`view_type`, `view_mode`, `grouped_by`, `sorted_by`,
  `sort_order`) are taken in capitals alone, whatever the documentation shows.
  `Command::wire` writes them so. A project's `view_style` is in small letters.
- `sort_order` for a priority follows the API's numbers, where P1 is 4: `DESC`
  begins with P1. (Seen in Todoist for iOS on 2026-12-27, and in the help
  centre's "Default sorting order in Todoist".) Its apps choose `DESC` when a
  person sorts by priority, and `ASC` for everything else.
- `view_options_delete` hides a view's settings and keeps them: the next
  `view_options_set` brings back whatever it doesn't name. So the first change
  to a view names everything.
- `order_key` decides. A task without one gets a key after the others with a few
  letters of Todoist's own behind it, and `item_reorder` writes keys too. A task
  that is opened again goes to the end, so Undo sends its old key along.
- Deleting a task marks it and its subtasks as deleted, and deleting a section
  marks its tasks. Todoist says nothing of their comments and reminders.
- A task that was deleted gets 404 when it is asked for, as one that never was.
- "friday" on a Friday is today, until its time has gone. "next tuesday" is a
  week after the first Tuesday to come. "next month" and "next year" are the
  first day of it in some languages and not in others. The tests have a table
  of it for one Friday in four languages.
- Todoist refuses some words for repeats that Tickbox reads ("elke avond",
  "om de 3 dagen", "cada lunes por la mañana"). `when::taken` sends others
  that say the same. A single date always goes as a date, so there Tickbox may
  read more than Todoist does.

From the source of Doist's own command line (`comment-recipients.ts`), read on
2026-12-29: Todoist tells of a comment only whom the command names in
`uids_to_notify`, and works out nobody itself. Its apps name whoever the last
comment named, and who wrote that one. The first comment on a task goes to who
made the task, who is to do it and who gave it, and the first on a project to
nobody. `edit::told` and `edit::told_of_project` do the same.

Still not known:

1. Whether deleting a project marks its sections, tasks and comments as deleted.
2. The table's columns are `due`, `labels` and `added_date`, which we have seen
   or read about, and `deadline`, `priority`, `assignee`, `project` and
   `added_by`, which we guessed. Todoist keeps any name, so a write can't tell.
3. Labels, filters, projects and settings, which aren't in one project.
4. How Todoist's own apps write Display's filter for when a task was added.
   Tickbox writes `created after: -7 days` and the like into `filtered_by`, as
   the help centre has them for a filter. What it reads and has no menu for
   shows as it is written, with Remove beside it.

These need a second person or a team, which that account doesn't have:

1. Someone leaves another person's own project by sending
   `delete_collaborator` with their own address. The documentation has
   `project_leave` for teams only.
2. A notification is marked as read with its own command, and an invitation is
   answered with the secret that came in it.
3. The roles in a team allow what the help centre's table says.
