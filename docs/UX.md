# The windows, and what each does

[DESIGN.md](DESIGN.md) has the inside. The pictures are of the app on a test
desktop, with invented tasks. `tools/pictures` makes them.

## 1. What was decided

These hold for every window.

1. **The name** is Tickbox, in full "Tickbox for Todoist". The description
   says the app is not created by, affiliated with, or supported by Todoist.
   A web search found no to-do app or Todoist client with the name. It is
   not a trademark search.
2. **Rows** have a second line when the task has something to say.
3. **A task opens as a card over the dimmed list**, inside the window, as in
   Todoist. A single click opens it.
4. **Dates have Todoist's four colours**: overdue red, today green, tomorrow
   brown, the next seven days purple. The hues are Olo's own, which stay
   readable on both grounds. The red is close to Todoist's red for priority
   1. The place tells them apart: a ring at the left, a word under the title.
5. **Settings are in a window called Account**, opened from the first menu.
6. **Todoist's single-letter keys work** while nothing is being typed.
7. **Reminders and the background sync run from sign-in to sign-out**, also
   when no window is open. A check box in Account turns them off.
8. **The app syncs** one second after an edit. With a window in front: when it
   opens or comes to the front, every 60 seconds, and on Sync Now. In the
   background: every 3 minutes, on waking and when the network returns.
9. **Quick Add has its own entry in the Applications menu**, so the palette
   finds it.
10. **Deleting asks first**, every time.
11. **Text size and row spacing are two choices**, in the View menu. They hold
    for the tasks and the sidebar in every view, and what Tickbox comes with
    is Olo's own text size.
12. **What a person does moves, briefly**, and nothing else does. "What moves"
    in section 2 says where, and one check box turns it all off.

## 2. The main window

![The list](pictures/list.png)

Two parts: the sidebar and the place that is chosen. A task opens as a card
over both. The size the window opens at is 900 × 560 points.

| Part | Points |
| --- | --- |
| Sidebar | 192 wide, from 140 to 320 by dragging its edge |
| Header | 46 high, also with a description. In large text that makes it higher |
| List | 800 wide at most, in the middle of what is beside the sidebar |
| Row with one line | 32 high |
| Row with two lines | 44 high, the lines 17 apart |
| Section heading | 30 high at the top, 40 further down, and 16 more with a description |
| Completion circle | 18 across, at 16 from the edge |
| Title | at 44 from the edge, 24 more for each level of subtasks |
| Task card | 696 × 440 at most, 24 from the window's edges at least |
| Its fields | 252 wide |
| Smallest window | 346 × 220 |

Insets, gaps and buttons are `metrics::WINDOW_INSET`, `STACK`, `SPACING` and
`CONTROL_HEIGHT`. Titles are `PLAIN_SIZE`, the second line `DETAIL_SIZE`, the
place's name `LEAD_SIZE` and 4 more, as in To-Do. The rows and the text are
these sizes until the person chooses others.

In a wide window a list stays a column, so that a task's project can be read
with its title. It gets wider with the text. The place's name stands over it, and
lines and buttons still reach from edge to edge. The room beside the column
scrolls with it, and a click there lets go of the task with the focus. A
board, a table and a calendar use all of the window.

### Text size and row spacing

![Text of 13 points with roomy rows](pictures/roomy.png)

View ▸ Bigger Text, Smaller Text and Default Text Size (⌘+, ⌘− and ⌘0, as in
Olo's other apps) set the titles from 11 to 16 points. The second line, the
counts and an open task's title keep their distance from it. View ▸ Row
Spacing is Compact, Standard or Roomy.

They are two choices because they answer two wishes. Someone who reads better
at 14 points may still want many tasks on the screen, and someone who wants
air between the tasks may like the text as it is.

| | 11, Compact | 12, Standard | 13, Roomy | 16, Roomy |
| --- | --- | --- | --- | --- |
| Row with one line | 26 | 32 | 42 | 46 |
| Row with two lines | 36 | 44 | 56 | 65 |
| Sidebar and table row | 20 | 24 | 30 | 34 |
| An hour in the calendar | 42 | 48 | 58 | 64 |

- A row grows with its text, so lines never touch, whatever the spacing.
- The spacing changes the room around a task. The two lines of one task stay
  close together, so they still read as one.
- Circles, signs and icons keep their size. They stand level with the
  capitals beside them.
- What a person looks at stays where it is: the chosen row if it is in view,
  else the row at the top. A line that is being typed goes on with its caret.
- Both hold at once in every window of Tickbox on this computer. They aren't
  sent to Todoist, which has nothing to keep them in.
- Menus, buttons, dialogs, panels and Quick Add keep Olo's size. The kit sets
  it, and a dialog that grew would no longer fit a small screen.

### What moves

A movement shows what just happened or where something went. It takes a fifth
of a second and starts fast. Only the sparks of a goal take longer.

- **A task that is completed.** Its colour fills the circle from the ring
  inwards, the tick is drawn from left to right, and the line goes through the
  title. The row stays for 0.8 seconds, so that a click on its circle can take it
  back, and then folds away. When more are completed in that time, they go
  together, 0.8 seconds after the last one: until then the list stands still
  under the pointer. A click on one of their circles takes back that task alone.
- **Rows that make room.** A new task, a new date, Undo, a deleted task and a
  folded section open or close the list at that place. Rows that come are
  uncovered from their top, rows that go are covered from their foot and fade,
  and the others move over by as much. So no row lies over another. A line that
  was typed stays where it is and is the task.
- **A task that is dropped** goes from the pointer to its place. The place is
  empty until it is there, so nobody sees it twice. One that goes nowhere
  returns to where it was. Several at once, or one whose place is out of view,
  fade where they were let go.
- **"Here it is."** A task made in Quick Add, one that is opened from a reminder
  or a link and closed again, and one that is reached from its project's name
  are chosen, brought into view and lit for a moment, as Olo lights a setting
  that was found in its palette.
- **A task that is opened.** Its card comes up 8 points to its place while the
  list behind it gets dim. That is half of the smallest thing in it to press, so
  a click on where that was at first still finds it. The card is solid from the
  first moment: seen through it, the list's words would lie over its own. When
  it is closed, the card is gone at once and the list gets light again. From one
  task to the next the card stays where it is.
- **A goal that is reached.** Sparks in six colours fly from the circle of the
  task that did it, or from where that was when the row has gone, for less than
  a second, and the header says “You reached today's goal” for six seconds in
  the place of its count. The week's goal has more sparks and its own words.

The goals:

- Todoist counts, on every device, so Tickbox asks it for the count when a task
  that was completed here has reached it. The answer is about that task if it
  comes within 15 seconds. Later, offline for instance, nobody celebrates.
- Todoist's own setting “Goal celebrations” says whether there is anything to
  celebrate, and so do Karma and a holiday. When it is off, nothing is asked.
- Each goal is celebrated once a day, also when a task comes back and is
  completed again.
- The words come without the sparks when nothing moves, when the circle is out of
  view or when a task is open.

The rules:

- Nobody waits. A click, a key or an agent finds the rows as they are at that
  moment, and Todoist gets the change at once. A row on its way out can't be
  clicked, and agents aren't told of it.
- Only what is done in that window moves there. What the sync brings and what
  another window changes is there at once.
- When a list changes in more than six places, as it does when it is sorted, it
  is there at once.
- Nothing moves when a place opens, under the pointer or in the counts of the
  sidebar, and nothing is drawn once a movement is over.
- In the table and the calendar the rows and blocks stay where they are. The
  circle, the line through the title, an open task and the sparks move as
  everywhere.
- Tasks ▸ Account… ▸ Animations turns all of it off, in every window. The
  setting stays on this computer.
- Reduce motion, under Appearance in Olo's Preferences, does the same in every
  program, at once. Animations is grey while that is on, and keeps what was
  chosen. Only the light on a task that was looked for still shows, as Olo's own
  does: it says where something is and doesn't move.

### Sidebar

At the top, beside the header, stand New Task, which opens Quick Add, and a
magnifier for Quick Find. They stay there while the places under them scroll. No
other place has a magnifier: Filters & Labels has the funnel that each of its
filters has.

New Task has Olo's normal height. The other buttons in the main window are small
ones, so it is the one that stands out. It has no ring, because Return doesn't
make a task here, and no colour or plus. In a sidebar that is too narrow for it
beside the magnifier it is a small one too.

Inbox, Today, Upcoming, Filters & Labels, Completed. Then Favourites, then
Projects, then each team with its folders. Todoist's word for it is
workspace in its API and team in its apps, and Tickbox says team. The order
never changes, and a heading with nothing under it is left out.

- Counts are open tasks, as in Todoist, and a place with none shows no
  figure. Today's count includes overdue tasks. View ▸ Counts in the Sidebar
  hides them on this computer. What wasn't read or sent yet keeps its figure,
  because that is news.
- A project's mark is a dot in its own colour, painted by the app because the
  kit's dots have 10 colours and Todoist has 20. A colour too close to the
  background is moved until it can be seen. Its Todoist icon takes the dot's
  place if it has one, here and wherever a task says which project it is in.
- Two people after a name say that the project is shared. A team's projects
  don't have it, since they are all for more than one.
- Projects under a project are indented and can be folded. Dragging reorders
  and nests them. Dropping a task on a project moves it there, and on Today
  gives it today's date.
- A right click offers New Task Here, Edit…, Add to Favourites, New Section…,
  Move Up and Move Down (among the projects beside it), Share…, Copy Link, Duplicate, Archive and Delete….
- Notifications stands under Completed for an account that shares
  projects. Its count is in the look's `unread` colour.
- Unsent Changes and No Longer in Todoist appear under Completed only while
  they hold something.

### Header

The place's mark, its name and a quiet line: "9 to do", and in Today "5 to
do, 2 overdue", whatever Today is grouped by. At the right is Display…. It
reads "Display… (2)" when two settings differ from the default. A shared
project also has Share…. A project has a speech bubble that opens its comments,
unless the window is too narrow for it.

What a project is about stands in one quiet line under its name, and what a
section is about under the section's name: in a list, on a board above the
cards, and in a table beside the name, because its rows have one height. It is
the first line of the description. A tip has all of it. A click opens the form
with the cursor in the description, and does nothing for a person who may only
read. Without a description there is no line. On a board the names keep room for
one as soon as one of its sections has a description, so the cards stay level.

### Rows

The circle is Todoist's: a ring and a pale fill in the priority's colour. No
priority is a thinner grey ring, so the difference also shows without colour.
A task that can't be completed has no circle and its title stays in line.

What has a colour of its own is filled: a project is a dot, a label a tag, a
priority a flag and a filter a funnel. The other facts of a task are signs
drawn in lines, so no two facts share a sign.

The second line, in this order, leaving out what the task lacks:

1. Refused, in red with the look's error mark: "Todoist refused the last
   change".
2. Date, in its colour, with a calendar before it, or two arrows in a circle
   when it repeats. On the row with the focus it has the selection's ink. A
   length stands behind the time in brackets. Where there is no date to put it
   behind, it has a clock of its own, "1 h 30 min".
3. Deadline, with a target. Red when it has passed.
4. Subtasks done, "1/3", with a branch. A click shows or hides them.
5. Comments, a figure with a speech bubble.
6. Reminder, a bell, when it is not the automatic one.
7. A link, a chain, when the description has one. A title's own link is blue
   and underlined, in a row and on a card.
8. Labels, each a tag in its colour and its name. "+2" stands for two that
   there is no room for, and a tip names them.
9. The start of the description, if there is room.

A title has one line. One that is too long is cut where the room ends, inside a
word too, because an address is one long word. A tip has all of it.

At the right of the title: the assignee's first letter in a circle or their
picture, and the waiting mark. In Today, filters and labels the project
stands there. Its dot or picture comes after its name, so these line up. A
light line parts one task from the next.

**The waiting mark** is an arrow up. It appears when the app is offline or
the last try failed. An edit that is just on its way shows nothing.

A row under the pointer changes its background, a circle under the pointer
shows the check mark that a click would give it, and a date and the figure of
the subtasks get a ground of their own. A row's commands are in the
Item menu and under a right click, in the same order.

**Subtasks outside their project.** In a project's list the subtasks stand under
their task, and Todoist keeps which of them are folded. Anywhere else, so in
Today, Upcoming, a label or a filter, and on every board, they are hidden until
they are asked for: by the arrow before a row, the figure, → or Show Subtasks in
the task's menu. A card shows them under its own lines, each with a small circle
and one line for its title. They don't count in a heading's figure, because that
is about what the place looks for. So a subtask with a date of its own can stand
in Upcoming twice, under its task and on its day. What is unfolded stays so until
the window closes, and Todoist doesn't hear of it. Fold All hides them again.

**What a row does**

| Action | Result |
| --- | --- |
| Click, Return | Opens the task's card |
| Click the circle, Space, `E` | Completes it. A repeating one moves to its next date |
| Click the date | Opens the date panel beside the row |
| F2, ⌘E | Changes the title in the row, and reads what is typed in it |
| ⇧Return | Opens the task in its own window |
| ⌘ click, ⇧ click, `X` | Chooses several |
| ↑ ↓, `K` `J` | Moves the focus through the rows and opens nothing. The keys and menus act on the row with the focus |
| ← → | Folds and unfolds subtasks |
| Drag | Reorders. Sideways makes it a subtask, or stops it being one |
| ⌃] ⌃[ | The same with keys |
| Item ▸ Move Up, Move Down | Changes places with the task above or below, among those beside it |
| Delete, ⌘⌫ | Asks, then deletes |
| Right click | The Item menu |

A completed row stays struck through for 0.8 seconds and then leaves, unless
Display shows completed tasks. The rows below close up when it goes.

Reordering works where the order is manual. Elsewhere Move Up and Move Down
are dimmed, the drag shows no place to drop, and a tip says "Sorted by
priority. Choose Manual in Display to reorder."

**The last row of each section** is New Task. A click or ⌘N opens a line
there that reads like Quick Add. Return adds the task and stays for the next
one. Several pasted lines ask once: "Add 6 tasks?", with Add 6 Tasks and Add
as One. Words it understood are marked as in Quick Add, and a click on one makes
it ordinary text. The line stays one line, as the rows around it do. When it is
wider than its field it scrolls sideways, and the words are blue. In another
layout the line goes along with what was typed: to a day in a calendar, and to
the end of a column on a board.

### Several tasks chosen

A bar at the foot of the list says "4 tasks" and has Date, Move To, Labels,
Priority, Complete, More and a cross that lets go of them. More has Deadline,
Assign To, Duplicate, Copy and Delete…. Each works on all of them as one step
for Undo. While tasks are chosen, a plain click still opens one, and the
choice stays.

### The task card

![A task over the list](pictures/task.png)

The top line has the project and section, which a click goes to, then the
task before and after, a menu with the Item commands, and a cross. At the left
are the circle and title, description, subtasks and comments, with the comment
field at the foot. At the right are the fields. Their names are 82 wide, and a
click on a value opens its menu or panel. A value has its sign before it, and
the words of all values begin in one column. An empty field shows a plus, and
"Add…" under the pointer or with the focus.

- The sidebar and the list are dimmed and take no clicks. The menu bar stays
  as it is, and its Item commands act on the open task.
- Escape, the cross or a click beside the card closes it. What was changed is
  saved already. A comment that wasn't sent is kept with the task and is
  there when it opens again.
- ⌘↑ and ⌘↓ go to the task before and after.
- When the task is completed or deleted, the card closes.
- The left part scrolls. The top line, the fields and the comment field stay.

| Field | Opens |
| --- | --- |
| Date | The date panel (section 4) |
| Deadline | The same panel with days only |
| Duration | A menu: 15, 30 and 45 minutes, 1 and 2 hours, Other… (also without a date) |
| Priority | A menu of four, the first three with their colours |
| Project | A list of projects and sections, with a search field |
| Labels | A list with check marks and a search field. A name that doesn't exist offers "New Label “garden”" |
| Assignee | The project's people |
| Reminders | The reminder panel |
| Location | A place field, with "Arriving" and "Leaving" |

Title and description show Markdown, and a click edits the text itself. A click
on a link opens it in the browser, here and in a comment, and the pointer is a
hand over it. In a list a click on a link opens the task, as anywhere on the row,
because a title is often one link from end to end. Its menu has Open Link. The
title says how many characters are left from 450
upwards, because Todoist stops at 500.

Subtasks show the first level with circles and a New Subtask line. Clicking
one goes to it, and its parent's name stands above its title as the way back.

Comments show the person's letter or picture, name, time and text. Files are
rows with an icon, name and size. A click opens the file in Olo's viewer or
the app for its type, after a download that shows its progress. The field at
the foot takes a file from a paper clip, by dropping it or by pasting it.
Return begins a new line and ⌘Return sends. A comment can get a reaction, and "Notify…"
chooses who hears of it. Until something is chosen there, that is whoever the last
comment told, and who wrote that one. The first comment on a task tells who made
the task, who is to do it and who gave it. A name with "@" adds that person. This
is how Doist's own programs do it.

A project has comments of its own. They open as the same card in one column, with
the project's name at the top and the field at the foot. The way there is the speech
bubble in the project's header, Comments in its menu and in View, `C` while no task
has the keyboard, a comment that Search found, and a notification. The speech bubble
has the number of comments beside it. Where a person may only read, it shows only
when there are comments. The first comment on a project tells only those that are
named in it. After that it is as on a task.

Add Comment is filled with blue. That says ⌘Return presses it and Return
doesn't, where a ring says that Return does. One button at a time is filled:
while a comment is being changed that is its Save, and Add Comment is a plain
one. `app/src/filled.rs` paints it, because Olo's kit has no such button.

In a window under 744 points wide the card fills it below the menu bar. Under
532 the fields move under the description, in one column that scrolls.

### A task's own window

⇧Return or Open in New Window gives the card a window, which leaves the list
free. It opens at 680 × 480 and lays itself out as the card does.

## 3. The places

| Place | What it shows | Empty |
| --- | --- | --- |
| Inbox | Tasks without a project, with sections if it has them | "Nothing in the Inbox. Press ⌘N to add a task." |
| Today | Overdue, with Reschedule at its right, then today | "Nothing left for today." |
| Upcoming | "December 2026 · 17 to do" beside its name, a strip with the week, then a heading for each day with its tasks. ‹ › and Today above. A sweep of two fingers over the strip, or ⇧ with the wheel, goes a week on or back | "Nothing planned. Give a task a date and it shows here." |
| A project | Tasks under their sections | "No tasks in Kitchen. Press ⌘N to add one." |
| Filters & Labels | Two lists to open, edit, reorder and make favourite. Counts stand in a column at the right, with a filter's query before them. Shared labels have a list of their own | "No labels. New Label… makes one." |
| A label, a filter | Its tasks, in Todoist's order for it | "No tasks match “p1 & overdue”." |
| Completed | A heading for each day, newest first. Older ones load on scrolling | "Nothing completed yet." |
| Search | Results for what is typed, under Tasks, Projects, Labels, Filters and Comments | "Nothing found for “tile”." with Search Completed Tasks |
| Assigned to Me | Tasks from shared projects | "Nothing is assigned to you." |
| Activity | What happened, a heading for each day, with menus for project, person and kind | "Nothing in this period." |
| Notifications | Unread first. Invitations have Accept and Decline | "No notifications." |
| Archived Projects | Names with Unarchive | "No archived projects." |
| Unsent Changes | Each change with its task, what it was, and Retry or Discard Change | Not shown when empty |
| No Longer in Todoist | Tasks the server doesn't have any more, with Copy as Text and Remove | Not shown when empty |

In Today, dragging a task to the foot of the list shows "Tomorrow" there and
moves it to tomorrow.

Reschedule moves everything overdue to one date. A repeating task keeps its
repeat (Postpone). Postpone moves it to its next day after today, also when it
is overdue: every Monday goes to next Monday. "every! 3 days" counts from today.
An overdue one whose next day Tickbox can't tell, such as every hour, goes to
tomorrow.

Show Completed adds the tasks completed on that day, under the rule for the
others: none that were given to somebody else, and none of an archived project.

### Board

![The board](pictures/board.png)

A column for each section, 236 wide and 20 apart, or for each value it is
grouped by. Cards have the row's circle, up to three lines of title, and what
the second line of a row has on up to two lines, with `CARD_RADIUS` corners.
An address in a title goes on on the next line. A click on the date opens its
panel, as in a list.
Cards drag between and within columns. A column's right click has the
section's commands. An empty column keeps its New Task line. The last column
is New Section.

A board without a task says what the list says, with the same button: "Nothing
left for today." and New Task. A filter whose query can't be read shows the query
and what is wrong with it, with Edit Filter…. Two boards keep their columns:
Upcoming has its days, and a project that isn't grouped by something has its
first column, because New Section is beside it. When Display hides all of their
tasks, they say so as well, unless the project has sections.

New Task on an empty board makes the column that the task comes in, such as
Priority 4. That column stays as long as something is typed in it, also when its
only task goes.

A column that is longer than the window scrolls by itself, and nothing for that
takes room from its cards: they are as wide as those in every other column.

- Where there are more tasks above or below, the cards fade into the ground
  over 24 points. The fade grows as the first card goes out of sight, so it
  never appears at once. A task that the keys go to stands clear of it.
- Olo's slim bar is in the gap beside the column, with 7 points on both sides
  (5 when it is wide under the pointer). It shows while the column scrolls and
  when the pointer comes near. The rest of the time the fade alone says that
  there is more.

The list, the sidebar and the calendar have one long thing to scroll and an
edge to put a bar at, so they keep Olo's usual bar.

### Calendar

![Upcoming as a week](pictures/week.png)

A week, three days or one day by the hour, or a month. An hour is 48 high. All
day is above the hours and holds up to four rows, then "3 more". When a name
doesn't fit its day and there are at most three rows, those rows have two
lines. It opens an hour before the present time.

Where seven days don't fit, the week shows three, and in a narrower window
one. A month keeps its seven columns and scrolls.

- A task is a block tinted in its priority's colour, or its label's or
  project's if Display says so. It has its own circle.
- Two at the same hour stand side by side. Under 60 points wide the circle
  makes room and the block's edge has the colour.
- A task without a duration is drawn as 30 minutes.
- Dragging moves it in steps of 15 minutes, dragging its foot sets the
  duration, and dragging over empty hours makes a new task there. Escape
  stops a drag.
- Today's column is tinted and a line marks the time. The line moves each
  minute only while the calendar is in view.
- A deadline is an all-day block with the target.
- Plan opens a list at the right with overdue and undated tasks, to drag
  into the week.
- A sweep of two fingers to the side goes to the days after or before, or to
  another month. One sweep is one step, however long it is. ⇧ with the wheel
  does the same. Up and down scrolls the hours and nothing else.

### Table

![The table](pictures/table.png)

The kit's column list: Task, Date, Deadline, Priority, Labels, Assignee,
Project. Columns can be moved, resized and hidden, and a click on a title
sorts. The Task column keeps the circles and the indents. A click on a cell
opens that field's menu.

## 4. Panels and small windows

Display…, the date panel, Labels, Move To, Assign To and Reminders hang from what
they are about, as a menu does: Display… under its button, and the others under
the row, the card or the field they belong to, or over it where there is no room below. On a low screen a task in
the middle may have room on neither side: then the panel is beside it, and
leaves the date and the beginning of the title free.
They have no tab. Escape or a press beside one closes it, and that press does
nothing else. When there is nothing in view to hang from, they open as a dialog.
The other panels are dialogs.

### Display…

| Row | Choices |
| --- | --- |
| Layout | List, Board, Calendar, Table |
| Completed Tasks | A check box |
| Group by | None, Date, Added, Deadline, Priority, Label, Assignee, Project |
| Sort by | Manual, Smart, Name, Date, Added, Deadline, Priority, Assignee, Project, and the direction |
| Show only | A menu each for Date, Deadline, Added, Priority, Label and Assignee. Added has Today, Last 7 Days, Last 30 Days and More Than 30 Days Ago |
| Calendar | Days, future occurrences, colour by |

Sorted by priority, descending goes from P1 to P4, as in Todoist's own apps, and
that is how it begins. Everything else begins ascending. The first click on a
title in the table does the same.

A dot stands before each setting that isn't as it is at first, so the figure
in the button can be found again. At the foot: Reset, and in a shared project
Save for Everyone. The settings are Todoist's own, so they follow the person to
the phone.

While Read-Only is on, everything but Save for Everyone still works. The view
is this program's alone, and a line says so: "Read-only. Todoist doesn't get
this view. It lasts until you close Tickbox."

### The date panel

A field that reads "fri 9:00" and "every 2 weeks", with a line below it that
says what it understood: "Friday 1 January, 09:00". Under it Today, Tomorrow,
This Weekend, Next Week and No Date, each with its weekday, then a month with
a dot on days that hold tasks. The nearest day is first, and each is there once:
on a Sunday Tomorrow is Monday, and Next Week isn't there. At the foot Time,
Duration and Repeat.

- The field begins with the date the task has, selected, so what is typed takes
  its place. A date that repeats begins with its own words. When the field is
  emptied, the task has no date.
- What it can't read: "“frday” isn't a date I know." and Return does nothing.
- In a language the app doesn't read: "Todoist will read this when it syncs."
- Repeat offers Every Day, Every Weekday, Every Week on Friday, Every Month on
  the 1st, Every Year and Custom….
- Custom… opens a form: every 2 weeks, on these days, from the date or from
  the day it was completed, and an end. It begins on the date the task has, or
  on the next day the repeat falls on when that date isn't one.
- A time is floating. "In This Time Zone" makes it fixed.

### Reminders

A row for each, with a cross. A new one is "Before the Task" (at the time, 10,
30 or 45 minutes, 1, 2 or 3 hours, 1 day, 1 week) or "Date and Time", with the
same field as the date panel. Return adds what stands in that field. When it is
empty, Return is Done. Quick Add has the same panel for a task that isn't made
yet.

### Quick Add

![Quick Add](pictures/quick-add.png)

A window of 460 points with a line for the task and a field for its description.
Words it understood have a yellow ground with round corners, as in Todoist, in
Olo's yellow. Under the line stand the fields they set: Date, Project, Priority
and Labels from the start, so the window stays as it is while a line is typed.
Under them one row offers what else a task can have, each with a plus: Deadline,
Reminder, Duration, and Assignee in a shared project.
What isn't in the plan isn't offered. One that is set, there or by a word in the
line, leaves that row and becomes a field. A click on a field changes it, and a
click on a marked word makes it ordinary text again.

Both fields begin one line high and grow with their text up to six lines, and
then they scroll. So a long title can be read before it is added. A title is one
line of text: ⇧Return does nothing there, and a line break that is pasted
becomes a space. The title of an open task does the same. Tab goes from the line
to the description, where ⇧Return begins a new line. What follows a ` // ` in
the line is the description too, and nothing in it is read. The field shows it
as it is typed. Typing in the field moves all of it there, out of the line. When
both say something, the line's part comes under the field's, so neither hides
what was typed in the other. A click between the two slashes makes them ordinary
text.

`#`, `/`, `@`, `+` and `!` open a list of names under the line, also where a
task is typed in a list, a board, a table or a calendar, and a subtask in an open
task. The words are marked in all of them. A list, a board and an open task
scroll until all of it shows. In a table and a calendar it stands above the line
when there is no room below. Tab or Return takes a name.

When two on the list have one name, each says what it is under, and a person
their address. The task goes to the one that was taken. A name that is typed in
full is the project the task is made in when that has the name, and else the
first in the sidebar.

**The title of a task that is there already** reads what is typed in it in the
same way, with the same marks and names: in an open task, and with F2 in a list
or a table. Only what is typed then is read. The words the title had stay in it,
also when they are a date, so "Print the recipe of Wednesday" doesn't get a date
because something else in it is changed. A word is typed when a letter of it is,
or the sign before it. A comma behind it isn't enough.

The words leave the title when it is saved, and all that they set is one step for
Undo. A date replaces the one the task has, also a repeating one. Labels are
added to those it has, and what follows a ` // ` comes under its description. When
nothing but such words is left, the title stays what it was. A title with words
that were understood stays open while another window is in front, because the last
of them may be half a label.

Return adds the task, from the description too. ⌘Return adds it and opens it.
Escape closes, and asks only when more than the title was typed.

After adding, the window closes. If the main window is open and shows the
place the task went to, the list chooses it.

### Forms

Each is a dialog that fits its content, with Cancel and a verb as its button.

| Form | Fields |
| --- | --- |
| Project | Name, Description, Colour (20 swatches with names), Icon, Parent, Layout, Favourite, Workspace and Folder |
| Section | Name, Description |
| Label | Name, Colour, Favourite |
| Filter | Name, Query, Colour, Favourite. The first five results show under the query as it is typed, or the place where it stops making sense |
| Workspace folder | Name |

### Share…

An e-mail field with Invite and a role. Below, each person with a role menu
and Remove…, and "Invited" for those who haven't answered. Leave Project… is
at the foot, except for the person who made a project of their own. The copy
says who sends the message: "Todoist sends the invitation by e-mail."

### Productivity

Today's and this week's goal as bars, the current and longest streak, karma
and its trend, and completed tasks for the last seven days and four weeks as
bars in one colour. Goals, days off and vacation are set here.

### Templates

A list with a search field, and what the chosen one holds. New Project from
Template, Add to This Project, and for your own ones Delete…. Save as
Template… and Export as CSV… are in the project's menu.

### Account…

- Name, e-mail address and plan. Manage in Todoist opens the browser.
- Read-Only: "Nothing you change here is sent to Todoist."
- Keep reminders and sync running when no window is open.
- Notifications for: reminders, comments, assignments, completed tasks,
  invitations.
- Animations ("What moves" in section 2).
- Check for Updates Automatically: "Asks GitHub which versions there are.
  Nothing about you or your tasks is sent." On unless it is turned off. The Tasks
  menu has it too.
- Sign Out….

Todoist's own settings that change what the app does are here too: the home
page, the first day of the week, what "next week" and "weekend" mean, the
automatic reminder, and whether completing a parent resets its subtasks.
Language, clock and look are Olo's.

### Updates

A newer Tickbox has no window of its own. The line at the foot of the main window
tells of it and follows what happens:

| When | The line | Buttons |
| --- | --- | --- |
| There is a newer one | "Tickbox 2026.12.25-5 is available." | Later, What's New, Install |
| The same, and Tickbox can't replace itself where it is | The same | Later, What's New |
| There is one for a newer Olo, and nothing tells whether that is the Olo here | "Tickbox 2026.12.30-1 is available." | Later, What's New, Install, which asks first |
| Check for Updates… was chosen | "Asking GitHub…" | Stop |
| Downloading | "Getting Tickbox 2026.12.25-5… 40%" | Stop |
| Installing | "Installing Tickbox 2026.12.25-5…" | None |
| A form is open | "Tickbox 2026.12.25-5 is installed. It starts when you close the form." | None |
| It failed | "Tickbox 2026.12.25-5 couldn't be installed: the download was damaged. Nothing was changed." | Later, Try Again |

What's New opens the release's page in the browser. Later hides the line until
the next day. A line that says what is available waits for a window that is wide
enough for its buttons. The others always show, cut short where they have to be.

Tasks ▸ Check for Updates… asks at once, also when the daily check is off, and
answers in an alert:

- "Tickbox 2026.12.25-5 is available." with Later, What's New and Install.
- "You have the newest Tickbox for your Olo (2026.12.25-4)."
- "There is no Tickbox for Olo 2026.12.30 yet. The one you have was made for Olo
  2026.12.25."
- "Tickbox couldn't look for a new version: GitHub couldn't be reached."

An Olo that was built from source is known by its source ("New versions" in
`DESIGN.md`). Where that doesn't tell which release is in it, Install asks, in the
line and in the alert: "Does your Olo include release 2026.12.30?" and under it
"Tickbox 2026.12.30-1 is made for it. Tickbox can't tell, because your Olo was
built from source. Without that release, Tickbox may not work properly." The
buttons are Install and Cancel. Return, Escape and closing the alert are all
Cancel, and the line stays as it was.

There is no notification, and nothing is installed without a click.

### Sign-in

"Sign In to Todoist", one password field for the token, and three lines:

> Todoist shows your API token under Settings ▸ Integrations ▸ Developer.
> It is kept in this computer's login keyring.
> This app is not created by, affiliated with, or supported by Todoist.

Open Todoist's Settings opens that page in the browser. Sign In checks the
token before it stores it.

| Answer | Copy |
| --- | --- |
| Checking | "Asking Todoist…" with Stop |
| Refused | "Todoist doesn't know this token. Copy it again from its settings." |
| No network | "Can't reach Todoist. Check the network and try again." |
| Keyring locked | "The login keyring is locked. Unlock it to store the token." |

Then the first sync shows its progress in the main window: "Getting your
tasks…". The sidebar fills when it is done.

## 5. When something is wrong

One line at the foot of the main window says it, 30 high. It is there only
while it applies. In a window under 300 high it takes the place of "9 to do"
in the header.

| State | Line |
| --- | --- |
| Offline, nothing waiting | "Offline. Last synced at 14:05." |
| Offline, edits waiting | "Offline. 2 changes go to Todoist when you're back." |
| Todoist can't be reached | "Can't reach Todoist. Trying again in 1 minute." with Try Now |
| Edits refused | "Todoist refused 1 change." with Show |
| Token no longer accepted | "Todoist no longer accepts the token. 2 changes are waiting." with Sign In… |
| Read-only | "Read-only. Changes are off." |
| Too many requests | "Todoist asked to wait until 14:20." |
| Service not running | "Reminders aren't running." with Start |
| A newer Tickbox for this Olo | "Tickbox 2026.12.25-5 is available." with Later, What's New and Install ("Updates" in section 4). It comes before Read-only, which can stay for good |

Of the lines above, only the one about a refused change is red. The others are
in the ordinary quiet ink.

A refused change shows in the row, and in the card with Todoist's reason
and two buttons: Retry and Discard Change. The reason is Todoist's own text,
in English.

While something loads that isn't on this computer (completed tasks, activity,
a file), the place says what it is getting, with Stop. If it takes under half
a second, nothing is said.

## 6. What the plan doesn't include

The app reads the limits Todoist sends for the account. A command the plan
lacks is dimmed, and its tip names the plan. Values that are already there
stay readable. The app never shows an offer.

| Limit | Copy |
| --- | --- |
| Projects | "Your plan has 5 projects. Archive one, or change the plan in Todoist." |
| Filters | "Your plan has 3 filters." |
| Deadlines, durations, reminders of your own | Field dimmed: "Not in your plan" |
| Calendar, table | Dimmed in Display: "Not in your plan" |
| Activity older than 7 days | A last row: "Your plan shows 7 days." |
| File size | Before it is sent: "plan.pdf is 12 MB. Your plan allows 5 MB." |
| 300 tasks in a project | "Kitchen has 300 open tasks, the most Todoist allows." |
| 20 sections | "Kitchen has 20 sections, the most Todoist allows." |
| A project over the limit | Its name with a lock, its tasks readable, everything else dimmed |
| Title, description, comment too long | The count turns to "12 too many" and Return waits |

## 7. Notifications

| Kind | Title and text | Buttons |
| --- | --- | --- |
| Reminder | The task's title. "Today 17:30, Kitchen" | Complete, Snooze, Show |
| Several missed | "4 reminders while you were away" and the first titles | Show |
| Comment | "Mona commented on Choose the worktop" and the text | Show |
| Assignment | "Mona gave you a task" and its title | Show |
| Invitation | "Mona invites you to Kitchen" | Accept, Decline |

Snooze offers 10 minutes, 1 hour and Tomorrow Morning. Reminders by place
ring only on phones, and the location field says so.

## 8. Menus

Olo names the first menu after what the app holds, so it is Tasks. Items with
no key show none.

- **Tasks**: About, Check for Updates…, Check for Updates Automatically, Keyboard Shortcuts…, Single Keys… (`?`), New Task ⌘N,
  Quick Add… (`Q`), New Project… ⇧⌘N, New Section…, New Label…, New Filter…,
  Import from CSV…, Sync Now ⌘R, Account…, Print… ⌘P, Close ⌘W,
  Quit ⌘Q
- **Edit**: Undo ⌘Z, Redo ⇧⌘Z (both name the step), Cut, Copy, Paste, Select
  All, Delete… ⌘⌫, Find… ⌘F, Find Again, Find Previous
- **Item**: Complete (`E`), Complete for Good, Date ▸ (Today ⌘T, Tomorrow, Next
  Week, Postpone, No Date, Other…), Deadline…, Priority ▸, Labels…, Move To…,
  Move Up, Move Down, Reminders…, Assign To ▸, New Subtask, Show Subtasks, New Task Above,
  New Task Below, Duplicate, Copy Link ⇧⌘C, Copy as Text, Open Link (when the title or the
  description has one, and a submenu of them when there are more), Open in New
  Window, Open in Todoist, Activity
- **Go**: Back ⌘[, Forward ⌘], Inbox ⌘1, Today ⌘2, Upcoming ⌘3, Filters &
  Labels ⌘4, Completed ⌘5, Quick Find… ⌘K, Archived Projects, Productivity,
  Activity, Notifications
- **View**: As List ⌘L, As Board ⌘B, As Calendar, As Table, Display…,
  Show Completed, Fold All, Edit Project…, Comments, Share…, Bigger Text ⌘+, Smaller
  Text ⌘−, Default Text Size ⌘0, Row Spacing ▸ (Compact, Standard, Roomy),
  Show Sidebar ⌥⌘S, Counts in the Sidebar

There is no Zoom in View, because the window's tab has it.

Todoist's single letters: `Q` Quick Add, `A` new task, `/` or `F` Quick Find, `E`
complete, `X` choose, `T` date, `⇧T` no date, `D` deadline, `Y` or `1` to `4`
priority, `L` labels, `V` move, `C` comment (on the project while no task has the
keyboard), `S` new section, `M` sidebar,
`⇧R` assign, `⇧V` next layout, `⇧→` and `⇧←` the week after and before (in
Upcoming and in any calendar), `?` the list of these keys, and `G` followed by `I`,
`T`, `U`, `V`, `A` (activity), `N` (notifications), or by `P`, `L` or `/`, which open Quick Find for a project, a
label or a section. Todoist gives
`D`, `P`, `N` and `R` to sorting as well. Here they don't sort.

What a letter opens gets the keyboard a moment later. What is typed on until
then goes into its field, and never to the task: `T` and "tue" at once is
Tuesday, and doesn't complete the task at the "e". Esc closes a panel that is
still opening.

### Quick Find

![Quick Find](pictures/quick-find.png)

⌘K opens a field over the middle of the window, as in Todoist, with a list under it.
`/`, `F` and the magnifier in the sidebar open the same one. It finds tasks, places
and commands, and Return does the first row. It hangs in the window without a tab, so
Esc or a press beside it puts it away.

| What is typed | What it lists |
| --- | --- |
| Nothing | Recently Viewed (the last five places and tasks, without the one that shows), Go To (the places at the top of the sidebar and in the Go menu) and Commands (those with a key, to learn it) |
| Some letters | Go To, Commands, Tasks and Comments that have them, at most 6, 6, 8 and 3 |
| `#`, `@` or `/` | Projects, labels or sections alone, all of them |
| A task's ID, or a link to it in Todoist | That task |

- A place shows its key or what it is (Label, Filter, or its team) at the right, a task
  its project, and a command its key: the single letter where there is one, else the
  one with ⌘.
- The kind with the best name comes first. That is the whole name, then its beginning,
  then the beginning of a word in it. What has the letters only inside a word comes
  after the tasks.
- Tasks are in Search's order, except that a title that begins with what is typed
  comes first.
- All Results, under the tasks, opens Search with the same text. Search Completed
  Tasks does that with the completed ones too. When nothing else is found it is what
  Return does.
- The commands are those of the menus that can be done now, about the task that the
  keys are on or the ones that are chosen. One that asks for more, such as Labels…,
  opens its panel at the task. “da” and “prio” give Date… and Priority… first, which
  ask, so that Return never sets a date by itself.
- What was looked at last is kept on this computer with the account.

Find… (⌘F) goes straight to Search.

Todoist's Quick Find also takes filter queries and shows the matched letters in bold.
Ours doesn't.

## 9. Narrow and tiled windows

![A narrow window](pictures/narrow.png)

| Width | What shows |
| --- | --- |
| 744 and more | Sidebar and list, and a task as a card over them |
| 532 to 744 | Sidebar and list. A task fills the window |
| Under 532 | The sidebar or the list. The place's name in the header opens the sidebar |

Olo's smallest tile is 417 × 257 with its tab and border. There the header,
a heading and two or three rows fit. The board shows one column and part of
the next. The calendar shows three days or one, by the room it has.

Long names are cut with "…" and the whole name is in a tip. The date and the
marks are never cut. Labels go first, then the description.

## 10. Light, dark and scale

![Dark](pictures/task-dark.png)

Backgrounds, text, lines and selection are palette roles. Todoist's four
priority colours and 20 project colours go through `olo_theme::readable`
against the ground they stand on, so Todoist's yellow can be seen on white
and its charcoal on black.

Every mark is drawn on whole device pixels: rings are 2 points for a priority
and 1.5 for none, rounded to whole pixels at each scale.
