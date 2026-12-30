# Tickbox for Todoist

<img src="data/io.github.florisvlasveld.Tickbox.svg" width="96" height="96" alt="Tickbox’s icon: three tasks on a white tile, the first one done">

![A project in Tickbox](docs/pictures/list.png)

Tickbox is a [Todoist](https://todoist.com) client for
[Olo Desktop](https://olo-desktop.com), the Linux desktop in the spirit of
BeOS. It shows your projects, filters, tasks and comments in Olo's own
windows and menus, and keeps a copy of them on your computer, so you can go
on working without a network. What you change then is sent to Todoist when
the network is back.

Tickbox is not created by, affiliated with, or supported by Todoist. It isn't
part of Olo either, and Olo's authors don't make it.

| | |
| --- | --- |
| ![An open task, in dark](docs/pictures/task-dark.png) | ![A project as a board](docs/pictures/board.png) |
| An open task, here in dark | A project as a board |
| ![Upcoming as a week](docs/pictures/week.png) | ![Quick Add](docs/pictures/quick-add.png) |
| Upcoming as a week | Quick Add |
| ![Quick Find](docs/pictures/quick-find.png) | ![A project as a table](docs/pictures/table.png) |
| Quick Find | A project as a table |

## Install

Each Tickbox release is built for one Olo release. Install the one for the
Olo you run (Preferences ▸ About Olo shows its version).

1. Download `tickbox-VERSION-x86_64.tar.zst` from the
   [releases](https://github.com/florisvlasveld/olo-tickbox/releases) for
   your Olo version. The `aarch64` archive is for an Olo built from source at
   that release's tag, since Olo's own releases are x86_64 only.
2. Unpack it and run its installer, which puts the program in `~/.local/bin`
   (or in the prefix you give it):

   ```
   tar --zstd -xf tickbox-2026.12.29-1-x86_64.tar.zst
   tickbox/install.sh
   ```

3. Start Tickbox from Deskbar's Olo menu, under Other Applications, or run
   `tickbox` in Terminal.
4. Paste your API token. Todoist shows it under Settings ▸ Integrations ▸
   Developer. It opens your whole account, so treat it as a password.

When you upgrade Olo, you need the Tickbox built for the new release. A Tickbox
built for an older Olo may not work with a newer one.

Once a day Tickbox asks GitHub whether there is a newer one for your Olo. If
there is, a line at the foot of the window says so, with Later, What's New and
Install. Nothing is installed before you press Install. Tickbox then downloads the
release, compares it with the checksum that was published with it, tries whether
it starts on your computer, and goes on as the new version where you were. Later
hides the line until the next day. Tasks ▸ Check for Updates… asks at once, and
Tasks ▸ Check for Updates Automatically turns the daily question off. GitHub is
told nothing about you or your tasks. It sees your internet address, as with any
download.

If Tickbox doesn't open after an upgrade of Olo, run `tickbox --update` in
Terminal. When you built Olo from source, Tickbox asks `git` which release is in
the folder you built it in. If that doesn't tell, because the folder is gone for
example, Install first asks you whether your Olo includes the release.

If you want to look around first, choose Read-Only when you sign in. Tickbox
then reads your tasks and refuses to send any change. You can still look at a
project as a board, a calendar or a table. That view stays on your computer
and lasts until you close Tickbox. Turn Read-Only off in Tasks ▸ Account….

## Use

- Click a task to open it as a card over the list. Its circle completes it, a
  click on its date changes the date, and a click on “1/3” shows its subtasks
  under it.
- New Task and Quick Find are at the top of the sidebar.
- Quick Find (⌘K, or `/`) finds a task, a project, a label, a filter or a command by a
  few letters. Return opens the first one. Begin with `#` for projects alone, `@` for
  labels or `/` for sections. Before you type, it lists what you looked at last. You
  can also paste a link to a task.
- Quick Add (Q) reads Todoist's own short forms: `Water the plants every
  friday 9:00 #Garden @outside p2 {fri}`. `for 1h` sets how long a task takes,
  also without a date. The description has a field of its own, or you type it in
  the same line after ` // `. A deadline, a reminder and a duration can also be
  added with a click. Quick Add reads dates in English, Dutch, German and Spanish
  without a network. A date in another language goes to Todoist as you typed it,
  and Todoist reads it.
- Change a title (click it in an open task, or press F2 in a list), and what you
  type in it is read in the same way: `tomorrow` sets the date, `p1` the priority.
  Words that were in the title already stay in it. A click on a marked word makes
  it plain text.
- Tickbox Quick Add is also an application of its own, so you can start it
  from Olo's palette while Tickbox is closed.
- Todoist's single keys work while you aren't typing: T for the date, 1 to 4
  for the priority, V to move a task, G then T for Today. Tasks ▸ Single
  Keys… lists them all.
- X chooses several tasks, for one change to all of them. Paste a few lines
  into a list and each line can become a task.
- Drag a task to another place in its list, onto a project in the sidebar or
  between the columns of a board. Item ▸ Move Up and Move Down move it one
  place. A project's menu has them too.
- View shows a project as a list, a board, a calendar or a table. Display…
  groups, sorts and narrows what is in it. Todoist keeps those choices, so its
  own apps show them too.
- View ▸ Bigger Text (⌘+) and Smaller Text (⌘−) change the size of the text,
  and View ▸ Row Spacing how much room each task has: Compact, Standard or
  Roomy. ⌘0 goes back to the usual text size.
- View ▸ Counts in the Sidebar hides how many tasks each place has, or shows it
  again.
- Rows slide when you add, complete or move a task, and an open task comes up
  over the list. If you would rather have them stand still, turn off Animations
  in Tasks ▸ Account…, or turn on Reduce motion in Olo's Preferences for every
  program.
- When you reach your goal for the day or the week, Tickbox says so, with a few
  sparks. It follows the setting for goal celebrations in Todoist.
- In the calendar, drag a task to another time, or its lower edge to make it
  longer. Plan lists what is overdue or has no date, to drag onto a day.
- Sweep two fingers sideways over the days of Upcoming, or over a calendar, for
  another week. ⇧ with the wheel does it too, and so do ⇧→ and ⇧←.
- New Filter… takes Todoist's filter queries, such as `(today | overdue) &
  #Work`, and shows the first results while you type. Filters work without a
  network.
- Share… invites people to a project. You can give them tasks and write to
  them in the comments with @.
- What a project or a section is about stands under its name. Click it to change
  it.
- The speech bubble at the top of a project opens the comments on the project
  itself. C opens them too, as long as no task has the keyboard.
- Go ▸ Productivity shows your goals, streaks and karma, and Go ▸ Activity who
  did what.
- Edit ▸ Undo takes back your last change, also after it reached Todoist.

A small service starts with the first sign-in and again at each login. It
shows reminders, with buttons to complete the task or to be reminded again,
and tells you about comments, tasks you were given and invitations. It syncs
every 3 minutes while no window is open. In Tasks ▸ Account… you can turn off
the service, or one kind of notification.

A reminder at a place rings in Todoist's app on your phone. Tickbox can add
one, but your computer doesn't follow where you are.

When Todoist refuses a change, the task says so, and Unsent Changes in the
sidebar keeps the change until you retry or discard it. When a task is no
longer in Todoist and Todoist doesn't say it was deleted, Tickbox keeps your
copy under No Longer in Todoist until you remove it.

## In Terminal and in scripts

```
tickbox --print today               the tasks of a place, as JSON
tickbox --print "p1 & overdue"      the tasks of a filter query
tickbox --add "Call Joost tomorrow" adds a task the way Quick Add reads it
tickbox --done ID                   completes a task
tickbox --show "#Kitchen"           opens a place or a task
tickbox --sync                      talks with Todoist once
tickbox --update                    installs a newer Tickbox, if there is one
```

`tickbox --help` has the rest.

## What isn't there yet

- You can't sign in through the browser. For now you paste a token.
- Sharing, teams and invitations were built from Todoist's documentation and
  tested against a stand-in server. Nobody has used them with a real team yet.
- Productivity, Activity, Templates and Backups need a network, because Tickbox
  asks Todoist for them each time and keeps no copy.
- Todoist decides which parts your plan includes. Tickbox greys out the rest.
- Tickbox doesn't import the lists of Olo's own To-Do.

Billing, administering a team, integrations and Todoist's AI features stay in
Todoist. Tasks ▸ Account… has a button that opens it.

## What is kept, and who is told

- The copy of your tasks is in `~/.local/share/tickbox`, together with the few places
  and tasks that you looked at last, for Quick Find. Tickbox's own
  settings are in `~/.config/tickbox/settings.json`.
- Your API token is in the login keyring. It is sent to Todoist and to nobody
  else.
- Tickbox gets the pictures of the people you share with from the address
  where Todoist keeps them, without your token.
- When you look for a place for a reminder, what you type goes to
  [Photon](https://photon.komoot.io), a search over OpenStreetMap, without
  your token.
- Once a day GitHub is asked which versions of Tickbox there are. The question
  says nothing about you or your tasks. GitHub sees your internet address, as
  every site does. Nothing else goes to anyone but Todoist.

## What it can't change

Tickbox runs beside Olo's own programs and can't change them:

- **No widget in Deskbar.** Deskbar's widgets come from a fixed list of Olo's
  own apps.
- **No changing its keys in Preferences.** Olo's keyboard profiles know only
  Olo's own apps.

## Uninstall

Sign out first in Tasks ▸ Account… ▸ Sign Out…. That removes the token and
the copy of your tasks. Then run the uninstaller from the folder you
unpacked:

```
tickbox/uninstall.sh
```

Without signing out, the copy stays in `~/.local/share/tickbox`, because it
may hold changes that Todoist never got.

## Building

`tools/build v2026.12.29` builds Tickbox against that Olo release.
[docs/HACKING.md](docs/HACKING.md) has how the build works and how to test,
[docs/DESIGN.md](docs/DESIGN.md) how the app works inside, and
[docs/UX.md](docs/UX.md) what each window does.

## Licence

MIT, as Olo is. Tickbox is built from Olo's crates, so each archive also
carries Olo's licence, as `LICENSE-OLO`. The words of Todoist's filter queries
come from Doist's SDK, also under MIT, with the notice in `LICENSE-DOIST`.
