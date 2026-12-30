# Design: how the app works inside

[UX.md](UX.md) has the windows, [HACKING.md](HACKING.md) how to build and test
and what was learned about Todoist.

The app is called Tickbox. Its app ID is `io.github.florisvlasveld.Tickbox`.

## 1. The parts

One program, `tickbox`, runs in three ways:

| Run as | What it does | How long it lives |
| --- | --- | --- |
| `tickbox` | The windows | While a window is open |
| `tickbox --service` | Reminders, notifications, the background sync | From login to logout, while someone is signed in |
| `tickbox --print`, `--add`, `--done`, `--show`, `--quick`, `--update` | One job from a script or the palette | Until the job is done |

They share one database for the account and never talk to each other
directly. Each can sync. A lock file keeps it to one at a time.

The repository:

```
engine/          the crate tickbox-core: no window, no kit widgets
  src/model.rs     what Todoist's objects are, read from their JSON
  src/store.rs     the database, its versions, the queue
  src/command.rs   what can be sent, and the states it goes through
  src/sync.rs      one round and its errors
  src/net.rs       the only code that sends Todoist a request; the write guard
  src/quick.rs     Quick Add; dates.rs and when.rs read its dates
  src/filter/      filter queries
  src/standin/     the stand-in Todoist server
app/             the crate tickbox: windows, service, command line
  words/           the catalogs, one for each of Olo's languages
data/            desktop entries, the icon
tools/           building, packing, installing, testing
ci/              the image that GitHub builds in
docs/
```

`tools/build TAG` makes a checkout of that Olo tag, copies our two crates to
`crates/tickbox-core` and `apps/tickbox`, and builds with Olo's own toolchain and
lock file. Olo's workspace takes every folder there, so no patch is needed.
`apps/olo-app-update` comes along at a fixed commit from a repository of its own:
it finds and installs new versions (“New versions” below), for other apps for
Olo too.

Every crate the engine needs is in Olo's lock file at v2026.12.23, so adding
ours fetches nothing new: `ureq`, `rustls`, `serde_json`, `jiff`, `uuid`,
`regex`, `unicode-normalization`, `tungstenite`, and
`rusqlite` with its own SQLite, which Olo's browser and three other parts of it
use already.

## 2. The local copy

One SQLite file for each account, `copy.db` in a folder of its own under
`~/.local/share/tickbox`. SQLite is chosen over a file
for each object, as To-Do has, because an edit and its unsent command must
reach the disk together, and because two programs use the copy at once.

| Table | Holds |
| --- | --- |
| `object` | Every object: its type, ID, JSON and a rising change number |
| `command` | The queue: what has to be sent, was sent or was refused |
| `temp_id` | Our temporary IDs and the ones Todoist gave |
| `meta` | The sync token, when each sync ran, the version of this format |
| `completed` | Completed tasks and activity fetched so far |
| `reminded` | Which reminders were shown or snoozed |

**The JSON is kept as Todoist sent it.** A field that is new to us stays in
it, so a later version of the app can read it without a new full sync.

**What the server said and what the person changed are kept apart.** `object`
changes only when Todoist answers. What a window shows is `object` with the
queue applied on top, in order. Three rules follow from that:

- A sync can't overwrite an edit that hasn't been sent, because it never
  touches the queue.
- When two devices change different fields of a task, both changes stay. For
  the same field, the last one to reach Todoist wins.
- When Todoist refuses a command, taking it out of the queue brings the old
  value back. No separate copy of the old value is needed.

**An edit is on the disk before it shows.** The window hands the edit to a
worker, which writes it to the queue with a full flush, and the row changes
when that succeeds. If the write fails, because the disk is full for
instance, the row keeps its old value and an alert says why.

**Upgrades.** The file carries the version of its format. A new version of the
app first copies the file, then converts it in one transaction. A file that
waits to be sent with a comment is named in that comment's command. The
`command` table holds Todoist's own commands (`uuid`, type, arguments,
temporary ID), so it reads the same in every version. Everything else can be
fetched again. An older app that meets a newer file says so and changes
nothing.

**Signing out** removes the token at once. If commands are still waiting, an
alert gives their number and offers Sync First, Sign Out Anyway and Cancel.
The database is removed with the sign-out.

## 3. The queue

A command is in one of five states:

| State | Meaning | Applied on top |
| --- | --- | --- |
| Waiting | Not sent yet | Yes |
| Sent | Sent, no answer read | Yes |
| Accepted | Todoist said yes, but its new object hasn't come yet | Yes |
| Refused | Todoist gave a final no | No |
| Asked | Sent over 14 days ago without an answer | Yes |

- The `uuid` is stored before anything is sent. A command whose answer was
  lost is sent again with the same `uuid`, which Todoist carries out once.
- Todoist promises to remember a `uuid` for 14 days. Sending an older one
  again could make a second task, so the app asks the person first and shows
  the command.
- An accepted command leaves the queue in the same transaction that stores
  the changed object. Without that state a row could flash back to its old
  value for a moment.
- Edits to the same thing that haven't been sent are joined into one, but never
  past a move or an end of it: a place given after a move is sent after it. A
  command that has been sent is never changed.
- Adding or removing a label is stored as that, one label at a time. The
  whole list that Todoist wants is made at the moment of sending, from what
  the server last said. Two devices that each add a label then keep both.
- When a new task is refused, the commands that depend on it are refused
  with it, and Retry sends them all again under new IDs.

A refused command stays with its task until the person chooses Retry or
Discard Change. It is never dropped by a sync, a restart or an upgrade.

## 4. One round of the sync

1. Take `sync.lock`. If another process has it, stop: that one's result
   arrives through the database.
2. Send files that comments are waiting for.
3. Take up to 100 waiting commands within 1 MiB, in order, and mark them
   sent.
4. Send them to `/sync` with the sync token and the resource types.
5. In one transaction: store the changed objects, match temporary IDs, settle
   each command by its own result, and store the new token.
6. Go on from 3 while commands are waiting.
7. Release the lock and touch `changed`. The other process watches that file
   and reads the rows whose change number is new.

Step 5 is one transaction, so a crash at any point leaves either the whole
answer or none of it. After a crash, the next round sends the same commands
with the same IDs and the old token.

**When a round runs**

| Moment | Who runs it |
| --- | --- |
| After an edit, one second after the last one | The window |
| A window opens or comes to the front | The window |
| Every 60 seconds while a window is in front | The window |
| Sync Now | The window |
| Every 3 minutes | The service |
| Waking from suspend, or the network coming back | The service |
| A push message, if push works | The service |

The service's round is skipped when another ran less than a minute ago. With
no network, or with nobody signed in, no timer runs. When push has been
confirmed and is connected, the service's timer goes to 30 minutes and the
window's 60-second timer stops.

**Errors**

| Answer | What happens |
| --- | --- |
| No connection, timeout, unreadable answer | Commands stay sent and go again next time |
| 5xx, for the request or one command | The same, with the same `uuid` |
| 429 or `retry_after` | Nothing is sent until that time |
| 400 for a command | Refused |
| 403 or 409 for a command, without `retry_after` | Refused |
| 401 | The sync stops, the queue stays, and the window asks for a new token |
| A sync token Todoist no longer accepts | A full sync |

While a window is in front, a failed round is tried again after 5, 15 and
then 60 seconds. In the background it waits for the next timer.

**A full sync deletes nothing.** An object that is missing from it is marked
as not confirmed and stays where it is. The app then asks for each one:

| Answer | Result |
| --- | --- |
| It exists and is open | Stored again |
| It is completed or archived | Moves to Completed or to the archive |
| It says `is_deleted` | Removed |
| 404 | Kept, out of the lists, under No Longer in Todoist |

Only `is_deleted` removes something, or the person does it.

## 5. Repeating tasks without a network

Completing one sends `item_close`, and Todoist sets the next date. Until it
answers, the row stays as completed with the words "Next date comes with the
next sync". The app doesn't guess the date, because a wrong guess would show
the task on the wrong day and set off the wrong reminder.

Undo sends the old date back. While the command is still waiting, undo takes
it out of the queue instead and nothing is sent.

## 6. The write guard

All requests go through one function in `engine/src/net`. It knows three
modes:

| Mode | What passes |
| --- | --- |
| Read-only | `GET`, and `/sync` with no commands |
| One project | The same, and commands on tasks, sections and comments in the project that was named |
| Everything | Everything |

The guard looks at the request itself just before it is sent, whatever the
window allowed. A command it refuses stays in the queue. A new command type
that the guard doesn't know is refused.

How a place is looked at (its layout, order, groups and columns) is also a
command, because Todoist keeps it. While Read-Only is on, the window gives such
a command to `Book::look`. The book lays it over the shown copy and never
queues it, so there is nothing to send later. It goes when the program ends or
Read-Only is turned off. `Command::is_look` says which commands may go this
way.

In a released version Read-Only is a check box in the account window. The
second mode is for trying a new version on a real account: `TICKBOX_ONLY_PROJECT`,
set when building, names the one project it can change. Released versions
don't have it.

## 7. The token

- It lives in the login keyring and nowhere else, stored through
  `olo_system::secrets`, as Calendar's passwords are.
- The type that holds it prints as `(token)`, so no log line or error can
  contain it. It is sent only in the `Authorization` header, only to
  `api.todoist.com`, and a redirect to another host is refused.
- It is never an argument or an environment variable. The sign-in window has
  a password field, which shows and records a bullet for each character.
- When `TICKBOX_SERVER` points at a stand-in, the app reads secrets from the
  folder in `TICKBOX_SECRETS` and refuses to start without it. A test then
  can't reach the real keyring, and a real token can't reach a test server.

## 8. The service

`tickbox --service` is a login item that the app writes on sign-in and
removes on sign-out. It waits for the first of these and uses no processor
time in between:

- the next reminder or the next sync, on one `Alarm` that also counts through
  a suspend and a changed clock;
- a change made by a window;
- the network coming back;
- a push message.

A reminder becomes an Olo notification with Complete, Snooze and Show. The
service writes down that it was shown before it shows it, so a restart
doesn't show it twice. Reminders missed while the computer was off or
asleep are shown once, as one notification when there are more than three.

Snoozing is local. Todoist's reminders can't be snoozed through the API
without making a new one, which the free plan doesn't allow.

Todoist's own notifications (comments, assignments, invitations) are shown
when they arrive in a sync. The first sync after signing in shows none, or
the whole history would appear at once.

An installed update replaces the program file. The service sees that, saves
nothing because everything is in the database, and starts the new version
in its place.

If the service crashes, nothing restarts it before the next login. The
window checks for it when it opens and starts it again.

## 9. Push

Todoist gives each account a `websocket_url` that its documentation doesn't
explain. `engine/src/push.rs` listens there, treats any message as "sync now"
and reads nothing else from it. While it is connected the background timer
goes from 3 to 30 minutes.

It is built and switched off, because Todoist refuses the connection.
"Push" in HACKING.md has the details. `"push": true` in `settings.json` turns it
on. No window has a switch for it.

## 10. Reading what people type

**Quick Add** is read as it is typed, on the window's own thread, because it
only looks at one line and names already in memory. It returns the words it
understood with their places in the line, so the window can mark them. Any
word it doesn't know stays in the title. After a `//` that stands by itself
comes the description, which is taken as it was typed.

**Dates** are read in English, Dutch, German and Spanish. The account's
language comes first, then English. What is sent depends on what was read:

| Read as | Sent |
| --- | --- |
| A day or a time | `date`, worked out here, so "tomorrow" typed offline on Monday still means Tuesday when it is sent on Thursday |
| A repeat | The words and their language. Todoist works out the dates |
| A date in another language, chosen by the person | The words and the account's language, marked as waiting until Todoist answers |

The help centre's 38 one-time forms and 34 repeats are the test table for
English, and each gets a counterpart in the other three languages. A form
that Tickbox reads and Todoist refuses is sent in other words that say the
same.

**Filters** are read into a tree with the SDK's vocabulary (MIT, with its
notice) and evaluated against the local copy, so they work offline. The SDK's
1,600 test rows check the reading. The help centre's queries, on a made-up
account, check the results.

## 11. Undo

Each edit is one step, also when it changes many tasks. The step keeps the
commands that undo it. Undoing something that is still waiting takes it out
of the queue. Undoing something that was sent sends the opposite.

Deleting can't be undone, because Todoist has no command that brings a task
back with its comments and history. It asks first.

The steps live as long as the window and survive an in-place upgrade through
`save_state`.

## 12. For agents and scripts

| Command | Result |
| --- | --- |
| `tickbox --print [PLACE]` | Tasks as JSON. A place is `inbox`, `today`, `upcoming`, `completed`, a project, a label, a filter's name or a filter query |
| `tickbox --add "Call the plumber tomorrow #Kitchen p1"` | Adds a task the way Quick Add reads it, and prints it as JSON |
| `tickbox --done ID` | Completes a task |
| `tickbox --show ID` | Opens the window on a task, or on a place by its name or ID |
| `tickbox --quick` | Opens Quick Add |
| `tickbox --sync` | Runs one round and prints what happened |
| `tickbox --check-update` | Asks GitHub, and prints as JSON whether there is a newer Tickbox for this Olo |
| `tickbox --update` | The same, and installs it |

A command that changes something writes to the same queue as the window. It
returns when the edit is on the disk, and with `--wait` when Todoist has
answered.

Every menu command also works over the window's socket under its own name.
Whatever is drawn by hand (rows, cards, calendar blocks) is recorded in the
window's tree with its title, state, date and priority.

An agent that gets a task's name takes the first thing with that name and
clicks its middle. Two rules follow (`app/src/told.rs`):

- A row, a card or a block comes before the circle on it, which has the same
  name and would complete the task.
- The middle of a row is a place where a click opens the task. Where the
  middle is on a date, a count or a subtask, the row is told of without its
  foot. A table's row is its title, and its other cells are there by
  themselves.

What is folded says "folded" after its count. The arrow of a task or a project
is a button that is on while what is under it shows.

## 13. New versions

A Tickbox release is for one Olo release, and its name says which:
`v2026.12.25-4` is the fourth for Olo 2026.12.25. Olo's installer leaves the tag
of what it installed in `share/olo/release.json`, and Tickbox knows the tag it
was built for. The file is read at each look, because Olo can be updated while
Tickbox runs.

| Olo here | What is offered |
| --- | --- |
| The release Tickbox was built for | The highest number for that tag, when it is higher than this one's |
| Another release | The highest number for that release's tag |
| Built from source, and its folder tells which release is in it | The same as for that release |
| Nothing tells, or it is a fork's release | The highest number for the tag Tickbox was built for. When there is none, the newest for a newer Olo, and Install asks the person first |

A release without an archive for this processor and its checksum isn't offered.
A Tickbox built from source never asks, and its menu has nothing about updates.

Olo writes down in which folder it was built. The crate asks `git` there which
commit was checked out when the installed programs were built, and which of Olo's
releases that commit contains. The newest is the one that counts, so it works for
any clone, also one with commits of its own. That is the one program Tickbox runs
to find out something, and it only reads. `tickbox --update` can't ask the person,
so where nothing tells it installs nothing for a newer Olo.

**Asking.** One request to `api.github.com` for the list of releases. It has no
account, no version and no number that identifies anyone. There is no timer for
it: the service looks on its rounds for the sync, and the main window when it
comes to the front. They ask:

- when the last answer is a day old;
- at once when Olo has changed;
- every hour while there is no Tickbox for the Olo that is here;
- an hour after a try that failed.

`~/.local/state/tickbox/updates.json` has the times, the answer, until when the
line was put off, and when the Olo that is here was built. A look that fails by
itself is not shown.

**Installing**, off the window's thread:

1. The `.sha256` file. It has to name exactly this archive.
2. The archive, compared with that SHA-256.
3. It is unpacked into a folder beside the program: files and folders only, and
   nothing outside that folder. Its `BUILT-FOR` has to have the Olo release that
   was asked for.
4. The new program is started with `--version` and has to say the version that
   was asked for within 10 seconds.
5. Every file is copied to a hidden name beside its place, and each then takes
   that place with a rename, the program last. If one can't, those before it go
   back. The result is what `install.sh` makes, and a test compares the two.

Up to step 5, Stop or a failure changes nothing. Tickbox replaces itself only
where it was installed that way: `PREFIX/bin/tickbox`, with the desktop entry in
the same prefix pointing to it.

The crate [olo-app-update](https://github.com/florisvlasveld/olo-app-update) does
all of this, for other apps for Olo too. `tools/build` has the commit that
Tickbox uses. `app/src/update.rs` has what the windows show of it.

A window watches its own program's file. When that is replaced, by Tickbox or by
`install.sh`, the window goes on as the new version, in the same process and in
the same place. Olo's kit does this for Olo's own programs when Olo is updated.
It waits while a form is open.

**What the checksum protects against.** It catches a damaged download. It
doesn't stop someone who has taken over the GitHub account, because they can
replace the checksum with the archive. Downloading the archive by hand is no
safer, and Olo's own updates work the same way.

## 14. The stand-in server

`engine/src/standin` answers on a loopback port with the parts of `/api/v1`
that the app uses. It runs inside a test, and as a program for pictures.

It keeps an account in memory: sync tokens, full and incremental answers,
commands with their own results, temporary IDs, and `uuid`s it has seen. It
starts with one of several accounts, among them an empty one, an ordinary one,
a full one (300 projects, long names, every colour), one on the free plan, one
over that plan's limits, and one that shares projects.
All names and tasks in them are invented.

It can be told to go wrong: carry out a command and drop the answer, answer
5xx, 429 or 401, refuse one command, leave an object out of a full sync, stop
halfway through an answer, or not answer at all.

`olo-app-update` brings a stand-in for GitHub: a folder with releases, served on
this computer. `TICKBOX_UPDATES_FROM` has its address. While `TICKBOX_SERVER`
points to this computer, Tickbox asks that one or none, and never GitHub.

It keeps a list of the requests it got. Tests read it to see what was sent
and in which order, and that the token was only in the header.

The objects in its answers are checked against the schemas in Todoist's
OpenAPI file. That file doesn't describe `/sync` itself, so the frame around
them follows the written documentation and the SDK's types. Its behaviour
where the documentation says nothing is our assumption.
Those are listed in `docs/HACKING.md`, with what a real account has shown since.

## 15. Tests

Each test runs the program or the engine against the stand-in and looks at
the window's tree, the socket's answer, the database or the server's list.
None is judged by elapsed time. A wait ends on an event and has a deadline.

| Fault a person would meet | Test |
| --- | --- |
| An edit is lost in a crash | The process is killed after the edit shows, started again, and the server gets it |
| A task is added twice | The answer is dropped after the server carried it out. One task exists |
| A sync undoes an unsent edit | Another device changes the same task while an edit waits. Both fields are right |
| A task disappears | A full sync leaves it out. It stays until the server says why |
| "Tomorrow" means another day | Typed offline, sent two days later on a changed clock |
| A refusal goes unnoticed | The row, the tree and `--print` all show it, and Retry works |
| Read-only writes anyway | Every command in every menu is tried, and the server got none |
| The token leaks | The database, the logs, the process list and the requests are searched for it |
| A reminder doesn't come, or comes twice | The clock is moved, the service is restarted, the computer "sleeps" |
| The window forgets what was typed | An in-place upgrade with text in Quick Add and in a comment |
| An old app damages a newer file | It refuses, and the file is unchanged |
| A filter shows the wrong tasks | The help centre's queries |
| An agent completes a task that it wanted to open | Each view is asked for a task by its name alone, and a click on the middle of what is found opens it |

Pictures are taken with Olo's `tsession` from the stand-in's accounts, in
light and dark, at 1×, 1.25×, 1.5×, 1.75× and 2×. Night Light is a colour
matrix in the screen's hardware, so a screenshot never shows it. For night
the same factors are applied to the dark and light pictures.

## 16. What could still go wrong

- **The stand-in agrees with our mistakes.** The app and its test server
  share one reading of the documentation. `tools/first-look` and
  `tools/first-writes` compare it with a real account.
- **An Olo release changes the kit.** The app builds only against the tag it
  was made for. A new tag needs a build and its tests before a release.
- **Todoist's undocumented parts.** `folders` and `project_notes` come from
  Doist's SDK, not the documentation. If Todoist stops sending one, the rest
  still syncs, because each type is read on its own.
- **A large account.** Todoist allows 300 open tasks in each of 300 projects.
  The stand-in's full account is that size, and lists draw only the rows in
  view.
