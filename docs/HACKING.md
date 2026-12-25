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
- `data/`: the desktop entries and the icon, which `tools/icon` draws.
- `tools/`: building, packing, installing and the tests of the whole program.
- `ci/`, `.github/workflows/build.yml`: the build for GitHub.
- `work/`: ignored by Git. The Olo checkout, logs and pictures go there.

## Building

`tools/build v2026.12.23` checks Olo out at that tag in `work/olo-v2026.12.23`,
copies `engine/` and `app/` into it and builds them with Olo's toolchain. It
patches nothing in Olo. `--test` and `--clippy` run the tests and clippy for
these two crates, `--release` makes the program to install.

- With `OLO_SRC=~/some/clone` the checkout is a shared clone of that one and
  copies no objects.
- `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0` keeps the tree small. Use the
  same values each time, or everything is built again. The first debug build
  took 3 minutes 45 seconds on an M1 Pro.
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

Run `tools/app-test --jobs 8` a few times before a release. On a busy computer
things happen in another order. Two faults of Tickbox showed only there: a
snooze that was lost, and a token said to be refused that wasn't.

`tools/ui-lint` is Olo's lint with Tickbox's windows. It leaves out:

- "not in the keyboard profile": Olo's profiles know only Olo's own apps, so
  every key of ours would be reported. `tsession review` still prints these
  lines, under "menus".
- What the card has in common with the list under it, while a card is open.
  The two are layers, and the lint reads them as one.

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
  A click then goes past it. Ask `{"window_picture": SURFACE}` until it says
  `ready`, as the tests' `click` does.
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
  SIGURG, which olo-session sends for Olo's own programs. After our `install.sh`
  nothing sends it, so a window stays the old one until `kill -URG` or a
  restart. The reminder service sees the new file by itself.
- Olo's keyboard profiles list Olo's own apps. Our menu keys work, but they
  can't be changed in Preferences and Keyboard Shortcuts… doesn't list the
  single ones. That is why Tasks ▸ Single Keys… exists.
- A new `ListModel` or `ScrollHandle` needs a new element ID too, or the list
  keeps drawing the old one's rows.
- A list draws a row again only when the row's key changed. Whatever it shows
  belongs in the key, also a person's picture that arrives later
  (`faces::turn()`).
- A small window uses `panel::bare_form`, which has no ground of its own, and
  opens with `panel::small`, so that it fits its content.

## Words

Each word a person reads is an English literal in `w("…")`, `say!("…")` or
`count(n, "…", "…")`. To add one, write its translation in each of the twelve
files in `app/words`. `app/src/words.rs` has the format. The app's tests
name every word that a language lacks, and every translation that lost a
`{}`.

Look at a new window in German, Russian and Japanese before it is done. German
and Russian have the longest words. Japanese puts the month before the day, so
a date or a range comes from `words::span` and its neighbours, never from
pieces put together in the window. A column that holds a word takes its width
from the word.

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

Still not known:

1. Whether deleting a project marks its sections, tasks and comments as deleted.
2. The table's columns are `due`, `labels` and `added_date`, which we have seen
   or read about, and `deadline`, `priority`, `assignee`, `project` and
   `added_by`, which we guessed. Todoist keeps any name, so a write can't tell.
3. Labels, filters, projects and settings, which aren't in one project.

These need a second person or a team, which that account doesn't have:

1. Someone leaves another person's own project by sending
   `delete_collaborator` with their own address. The documentation has
   `project_leave` for teams only.
2. A notification is marked as read with its own command, and an invitation is
   answered with the secret that came in it.
3. The roles in a team allow what the help centre's table says.
