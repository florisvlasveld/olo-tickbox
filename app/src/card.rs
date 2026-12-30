//! One task, open: over the dimmed list, or filling a window of its own.
//! What is changed here is kept as it is left; a comment that wasn't sent
//! stays with its task.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use olo_kit::{
    Bounds, Child, ClickEvent, Cx, Element, ExternalPaths, FocusHandle, Hsla, InteractiveElement as _, IntoElement as _, KeyDownEvent, Menu, MouseButton, MouseDownEvent, MouseUpEvent,
    ParentElement as _, Pixels, ScrollHandle, SharedString, Styled as _, View as _, agent, canvas, div, metrics as m, point, px, size, style, theme,
    widgets::{Button, ScrollView, StringView, TextField, TextFieldEvent, control, text_field},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tickbox_core::{
    Id,
    edit::{self, New},
    model::{Attachment, Note, Remind, Reminder, Task},
    places::{Place, nearness},
};

use crate::{
    acts::Act,
    filled::{Size, filled},
    hub::hub,
    markdown::Rich,
    marks::{self, CHECK, Mark},
    motion,
    panel::{self, About, Item, List, Sign},
    quick::{SavedTitle, Suggest},
    say,
    sizes::{Sizes, sized},
    view::{does, does_here, tool},
    win::{After, Main, Msg as Say, Which, refit_field, with_command},
    words::{self, count, w},
};

const TOP: f32 = 36.0;
const FIELDS: f32 = 252.0;
const NAMES: f32 = 82.0;
const WIDE: f32 = 696.0;
const HIGH: f32 = 440.0;
const EDGE: f32 = 24.0;
/// A card comes from this far below its place. (Half of the smallest thing in
/// it to press: a click on where that was at first still finds it.)
const RISE: f32 = 8.0;
/// The list is dimmed so much under it, and light again this soon after it.
const DIM: f32 = 64.0;
const FADE: Duration = Duration::from_millis(140);
/// Under this the card fills the window, and under that its fields go
/// below the description.
const FILLS: f32 = 744.0;
const ONE: f32 = 532.0;
const INSET: f32 = m::WINDOW_INSET;
const TEXT: f32 = CHECK + 10.0;
/// From here on a title says how much is left.
/// How many characters more a field takes, once little is left, or how
/// many it has too many. True when it can't be kept.
pub fn count_of(n: usize, most: usize, p: &olo_theme::Palette) -> (Option<StringView>, bool) {
    let over = n > most;
    if n < most - most / 10 {
        return (None, false);
    }
    let said = if over { count(n - most, "1 too many", "{n} too many") } else { count(most - n, "1 character left", "{n} characters left") };
    let ink = if over { style::c(p.hue_text(olo_theme::Hue::Red)) } else { style::secondary_text(p) };
    (Some(StringView::new(said).small(true).color(ink)), over)
}

/// A file that will go along with the comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Along {
    path: PathBuf,
    name: String,
    size: i64,
}

/// A comment's file on its way here.
pub struct Coming {
    /// In thousandths.
    part: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    trouble: Option<String>,
}

/// What a card is for: a task, or the comments on a project.
#[derive(Debug, Clone, PartialEq)]
pub enum Of {
    Task(Id),
    Project(Id),
}

impl Of {
    /// What a comment on it hangs on, in Todoist's words.
    fn on(&self) -> (&'static str, &Id) {
        match self {
            Of::Task(id) => ("item_id", id),
            Of::Project(id) => ("project_id", id),
        }
    }

    /// Where a comment is kept that wasn't sent.
    fn draft(&self) -> String {
        match self {
            Of::Task(id) => format!("draft:{id}"),
            Of::Project(id) => format!("draft:project:{id}"),
        }
    }
}

pub struct Card {
    pub of: Of,
    pub title: Option<crate::quick::Title>,
    description: Option<Child<TextField>>,
    /// The line a new subtask is typed in.
    pub subtask: Option<crate::quick::Title>,
    comment: Child<TextField>,
    along: Option<Along>,
    /// The people the comment names, while one is typed.
    names: Option<Suggest>,
    /// Who hears of it, when that was chosen.
    tell: Option<Vec<Id>>,
    /// The comment that is being changed.
    changing: Option<(Id, Child<TextField>)>,
    coming: HashMap<Id, Coming>,
    scroll: ScrollHandle,
    side: ScrollHandle,
    writing: ScrollHandle,
    pub focus: FocusHandle,
    /// Where the field of each [`About`] is, as last drawn.
    pub at: [panel::Seen; About::ALL],
    kept: String,
    /// It was opened from outside the list (a reminder, a link): its row is
    /// shown once the card is put away.
    pub from_outside: bool,
}

impl Card {
    /// The task it is for.
    pub fn task(&self) -> Option<&Id> {
        if let Of::Task(id) = &self.of { Some(id) } else { None }
    }
}

/// The task that is open.
fn open_task(v: &Main) -> Option<Id> {
    v.card.as_ref().and_then(|c| c.task().cloned())
}

/// The project that the open card is in, and its task when it is for one.
fn talk(v: &Main) -> Option<(Id, Option<Arc<Task>>)> {
    match &v.card.as_ref()?.of {
        Of::Task(id) => v.task(id).cloned().map(|t| (t.project.clone(), Some(t))),
        Of::Project(id) => v.shown().projects.contains_key(id).then(|| (id.clone(), None)),
    }
}

/// Whether this person can comment in a project.
pub fn may_comment(v: &Main, project: &Id) -> bool {
    v.may_change(project) && v.shown().limits_of(project).comments
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Saved {
    pub task: String,
    /// The project, when it was open for the comments on that.
    project: Option<String>,
    title: Option<String>,
    /// Which words of that title were typed.
    typed: Option<SavedTitle>,
    description: Option<String>,
    subtask: Option<String>,
    /// The same of the subtask's line.
    subtask_typed: Option<SavedTitle>,
    comment: String,
    along: Option<Along>,
}

pub enum Msg {
    Attach(Vec<PathBuf>),
    Attached(Of, Result<Along, String>),
    Fetched(Id, Result<PathBuf, String>),
    Part(Id),
    Pasted(Option<(String, Vec<u8>)>),
    /// The title was changed in its field.
    Titled,
    Commit,
}

/// Opens a task: over the list, or in this window when it is a task's own.
pub fn open(v: &mut Main, id: &Id, cx: &mut Cx<Main>) {
    if !show(v, Of::Task(id.clone()), cx) {
        return;
    }
    fetch_done(v, id);
    if v.alone
        && let Some(t) = v.task(id)
    {
        cx.set_window_title(crate::markdown::plain(t.name()));
    }
}

/// Opens the comments on a project over the list, at the last one. The
/// field for another has the keyboard.
pub fn comments(v: &mut Main, project: &Id, cx: &mut Cx<Main>) -> bool {
    let project = v.book.now(project);
    if v.alone || !v.shown().projects.contains_key(&project) {
        return false;
    }
    let may = may_comment(v, &project);
    if show(v, Of::Project(project), cx)
        && let Some(c) = &v.card
    {
        c.scroll.scroll_to_bottom(cx);
        if may {
            c.comment.focus(cx);
        }
    }
    true
}

/// False when it was open already, or when a text in the one that is open
/// is too long to keep.
fn show(v: &mut Main, of: Of, cx: &mut Cx<Main>) -> bool {
    if v.card.as_ref().is_some_and(|c| c.of == of) || waits(v, cx) {
        return false;
    }
    keep(v, cx);
    let draft = v.book.setting(&of.draft()).unwrap_or_default().to_owned();
    let comment = comment_field(&draft, cx);
    let card = Card {
        of,
        title: None,
        description: None,
        subtask: None,
        comment,
        along: None,
        names: None,
        tell: None,
        changing: None,
        coming: HashMap::new(),
        scroll: ScrollHandle::new(),
        side: ScrollHandle::new(),
        writing: ScrollHandle::new(),
        focus: FocusHandle::new(),
        at: Default::default(),
        kept: draft,
        from_outside: false,
    };
    if !v.alone {
        if let Some(id) = card.task().cloned() {
            crate::find::seen(v, format!("task:{id}"));
            v.on = Some(id);
        }
        // (From one task to the next the card stays where it is.)
        if v.card.is_none() {
            (v.rose, v.went) = (Some(Instant::now()), None);
        }
    }
    v.chosen.clear();
    card.focus.focus(cx);
    v.card = Some(card);
    cx.invalidate();
    true
}

// The card's fields, in the person's text size. (Never `no_controls` for
// one that wraps: a line break is a control character too.)

fn comment_field(text: &str, cx: &mut Cx<Main>) -> Child<TextField> {
    let f = text_field(cx, |f| f.name(w("Comment")).hint(w("Comment")).multiline(false).font_size(sized().plain()).window_handles_paste().with_text(text));
    cx.subscribe(&f, |v: &mut Main, e: &TextFieldEvent, cx| {
        if matches!(e, TextFieldEvent::Changed) {
            offer_names(v, cx);
            cx.invalidate();
        }
    });
    f
}

fn title_field(text: &str, cx: &mut Cx<Main>) -> Child<TextField> {
    let f = text_field(cx, |f| f.name(w("Title")).multiline(true).font_size(sized().lead()).font(marks::bold()).with_text(text));
    cx.subscribe(&f, |_: &mut Main, e: &TextFieldEvent, cx| match e {
        TextFieldEvent::Entered => cx.send(Say::Card(Msg::Commit)),
        TextFieldEvent::Changed => cx.send(Say::Card(Msg::Titled)),
        _ => {}
    });
    f
}

/// A description, or a comment that is changed.
fn long_field(name: SharedString, text: &str, cx: &mut Cx<Main>) -> Child<TextField> {
    let f = text_field(cx, |f| f.name(name.clone()).hint(name).multiline(false).font_size(sized().plain()).with_text(text));
    cx.subscribe(&f, |_: &mut Main, e: &TextFieldEvent, cx| {
        if matches!(e, TextFieldEvent::Changed) {
            cx.invalidate();
        }
    });
    f
}

fn subtask_field(cx: &mut Cx<Main>) -> Child<TextField> {
    let f = text_field(cx, |f| f.name(w("New Subtask")).hint(w("New Subtask")).no_controls().font_size(sized().plain()));
    cx.subscribe(&f, |v: &mut Main, e: &TextFieldEvent, cx| match e {
        TextFieldEvent::Changed => reread(v, Which::Subtask, cx),
        TextFieldEvent::Entered => add_subtask(v, cx),
        _ => {}
    });
    f
}

/// Reads what was typed in a title of the card, and keeps it in sight.
fn reread(v: &mut Main, which: Which, cx: &mut Cx<Main>) {
    v.reread_title(which, cx);
    in_sight(v, which, cx);
}

/// Scrolls the card to the title that is typed in, with the names under it.
/// The title itself comes first where there is no room for both.
fn in_sight(v: &mut Main, which: Which, cx: &mut Cx<Main>) {
    let Some(scroll) = v.card.as_ref().map(|c| c.scroll.clone()) else { return };
    let Some((_, title)) = v.titling(which).filter(|(_, t)| t.field.is_focused(cx)) else { return };
    let (Some(at), view) = (title.at.get(), scroll.bounds()) else { return };
    let top = at.top() - view.top();
    scroll.reveal(cx, top, top + (at.size.height + px(m::TIGHT)).min(view.size.height));
}

/// A title of the card that is typed in, with what stands under it.
fn titled(which: Which, whole: Element, cx: &mut Cx<Main>) -> Element {
    let placed = cx.listener(move |v: &mut Main, b: &Bounds<Pixels>, cx| {
        if let Some((_, t)) = v.titling(which) {
            t.at.set(Some(*b));
        }
        in_sight(v, which, cx);
    });
    div().on_layout_bounds_changed(placed).child(whole).into_element()
}

/// The text size was changed: what is being typed goes on in it.
pub fn refit(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(c) = &v.card else { return };
    if let Some(t) = &c.title {
        refit_field(&t.field, sized().lead(), cx);
    }
    for f in [Some(&c.comment), c.description.as_ref(), c.subtask.as_ref().map(|t| &t.field), c.changing.as_ref().map(|(_, f)| f)].into_iter().flatten() {
        refit_field(f, sized().plain(), cx);
    }
}

/// Another language: the fields say in it what they are for.
pub fn respeak(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(c) = &v.card else { return };
    if let Some(t) = &c.title {
        t.field.update(cx, |f, cx| f.set_name(w("Title"), cx));
    }
    let hinted =
        [(Some(&c.comment), w("Comment")), (c.description.as_ref(), w("Description")), (c.subtask.as_ref().map(|t| &t.field), w("New Subtask")), (c.changing.as_ref().map(|(_, f)| f), w("Comment"))];
    for (f, said) in hinted {
        if let Some(f) = f {
            f.update(cx, |f, cx| {
                f.set_name(said.clone(), cx);
                f.set_hint(said, cx);
            });
        }
    }
}

/// Completed subtasks come when the task is opened: a sync's answer only
/// says how many there are.
fn fetch_done(v: &Main, id: &Id) {
    let known = v.shown().done.values().filter(|t| t.parent.as_ref() == Some(id)).count();
    if v.shown().done_under.get(id).is_some_and(|n| *n > known) {
        let id = id.clone();
        v.fetch_completed(false, id);
    }
}

pub fn open_saved(v: &mut Main, s: Saved, cx: &mut Cx<Main>) {
    match &s.project {
        Some(p) => _ = comments(v, &p.as_str().into(), cx),
        None => open(v, &s.task.as_str().into(), cx),
    }
    // (It was open.)
    v.rose = None;
    // (First: to open this line saves a title that is open, and closes it.)
    if let Some(t) = s.subtask {
        new_subtask(v, cx);
        if let Some(title) = v.card.as_mut().and_then(|c| c.subtask.as_mut()) {
            title.restore(t, s.subtask_typed, cx);
        }
        v.reread_title(Which::Subtask, cx);
    }
    if let Some(t) = s.title {
        edit_title(v, cx);
        if let Some(title) = v.card.as_mut().and_then(|c| c.title.as_mut()) {
            title.restore(t, s.typed, cx);
        }
        v.reread_title(Which::Own, cx);
    }
    if let Some(t) = s.description {
        edit_description(v, cx);
        put(v.card.as_ref().and_then(|c| c.description.as_ref()), t, cx);
    }
    if let Some(c) = &mut v.card {
        c.along = s.along;
        put(Some(&c.comment), s.comment, cx);
    }
}

fn put(f: Option<&Child<TextField>>, text: String, cx: &mut Cx<Main>) {
    if let Some(f) = f {
        f.update(cx, |f, cx| f.set_text(text, cx));
    }
}

pub fn saved(v: &Main, cx: &Cx<Main>) -> Option<Saved> {
    let c = v.card.as_ref()?;
    let text = |f: &Option<Child<TextField>>| f.as_ref().map(|f| f.read(cx).text().to_owned());
    let project = if let Of::Project(id) = &c.of { Some(id.to_string()) } else { None };
    Some(Saved {
        task: c.task().map(|t| t.to_string()).unwrap_or_default(),
        project,
        title: c.title.as_ref().map(|t| t.field.read(cx).text().to_owned()),
        typed: c.title.as_ref().map(crate::quick::Title::save),
        description: text(&c.description),
        subtask: c.subtask.as_ref().map(|t| t.field.read(cx).text().to_owned()),
        subtask_typed: c.subtask.as_ref().map(crate::quick::Title::save),
        comment: c.comment.read(cx).text().to_owned(),
        along: c.along.clone(),
    })
}

/// What is being typed is kept: a title and a description as the task's,
/// a comment as a draft.
pub fn keep(v: &mut Main, cx: &mut Cx<Main>) {
    commit(v, cx);
    keep_draft(v, cx);
}

/// The same while another window is in front. But a title stays open when
/// words of it were read: the last one may be half a label.
pub fn keep_behind(v: &mut Main, cx: &mut Cx<Main>) {
    v.reread_title(Which::Own, cx);
    if v.card.as_ref().and_then(|c| c.title.as_ref()).is_none_or(|t| t.read.marks.is_empty()) {
        commit(v, cx);
    }
    keep_draft(v, cx);
}

/// The same when the window goes, and nothing can wait for a shorter
/// text: of one that is too long, what fits is kept.
pub fn keep_last(v: &mut Main, cx: &mut Cx<Main>) {
    commit_as(v, true, cx);
    keep_draft(v, cx);
}

fn keep_draft(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(c) = &mut v.card else { return };
    let text = c.comment.read(cx).text().to_owned();
    if text != c.kept {
        c.kept = text.clone();
        let key = c.of.draft();
        hub().with(move |s| s.set_meta(&key, &text), |_| hub().refresh());
    }
}

/// The field that holds more than Todoist takes.
fn too_long<'a>(v: &'a Main, cx: &Cx<Main>) -> Option<&'a Child<TextField>> {
    let c = v.card.as_ref()?;
    let title = c.title.as_ref().filter(|t| t.said().chars().count() > edit::TITLE || described(v, t) > edit::DESCRIPTION).map(|t| &t.field);
    title.or_else(|| c.description.as_ref().filter(|f| f.read(cx).text().trim().chars().count() > edit::DESCRIPTION))
}

/// How long the description gets with what is typed of it in the title.
fn described(v: &Main, title: &crate::quick::Title) -> usize {
    let has = open_task(v).and_then(|id| v.task(&id).map(|t| t.description.trim_end().chars().count())).unwrap_or(0);
    let more = title.read.description.chars().count();
    if more == 0 { 0 } else { has + 1 + more }
}

/// It gets the keys, and what was asked waits until it is shorter.
fn waits(v: &Main, cx: &mut Cx<Main>) -> bool {
    let Some(f) = too_long(v, cx) else { return false };
    f.focus(cx);
    cx.invalidate();
    true
}

/// The title and the description, as they were typed. One that is too
/// long stays open.
fn commit(v: &mut Main, cx: &mut Cx<Main>) {
    commit_as(v, false, cx);
}

fn commit_as(v: &mut Main, cut: bool, cx: &mut Cx<Main>) {
    v.reread_title(Which::Own, cx);
    if !cut && too_long(v, cx).is_some() {
        return;
    }
    let Some(id) = open_task(v) else { return };
    let Some(c) = &mut v.card else { return };
    let (title, description) = (c.title.take(), c.description.take());
    if title.is_none() && description.is_none() {
        return;
    }
    cx.invalidate();
    if let Some(title) = title {
        v.retitle(&id, title, cx);
    }
    let Some(t) = v.shown().tasks.get(&id).cloned() else { return };
    if let Some(s) = description.map(|f| f.read(cx).text().trim_end().to_owned()).filter(|s| *s != t.description) {
        let s: String = s.chars().take(edit::DESCRIPTION).collect();
        v.change(edit::description(&t, &s), After::Step, cx);
    }
}

pub fn close(v: &mut Main, cx: &mut Cx<Main>) {
    if v.card.is_none() || waits(v, cx) {
        return;
    }
    put_away(v, cx);
}

fn put_away(v: &mut Main, cx: &mut Cx<Main>) {
    keep_last(v, cx);
    let card = v.card.take();
    if let Some(c) = &card {
        for f in c.coming.values() {
            f.stop.store(true, Ordering::Relaxed);
        }
    }
    if v.alone {
        cx.close_window();
        return;
    }
    (v.rose, v.went) = (None, card.is_some().then(Instant::now));
    if let Some(id) = card.filter(|c| c.from_outside).and_then(|c| c.task().cloned()) {
        v.point_out(&id, cx);
    }
    v.focus.focus(cx);
    cx.invalidate();
}

/// The task was completed: its card has nothing more to say.
pub fn done(v: &mut Main, cx: &mut Cx<Main>) {
    if v.card.is_some() {
        put_away(v, cx);
    }
}

pub fn escape(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(c) = &mut v.card else { return };
    if c.title.is_some() || c.description.is_some() {
        if waits(v, cx) {
            return;
        }
        commit(v, cx);
    } else if c.changing.take().is_some() || c.subtask.take().is_some() {
    } else {
        close(v, cx);
        return;
    }
    if let Some(c) = &v.card {
        c.focus.focus(cx);
    }
    cx.invalidate();
}

/// The book changed: the open task or project may have another ID, or be
/// gone.
pub fn follow(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(c) = &mut v.card else { return };
    let (Of::Task(id) | Of::Project(id)) = &mut c.of;
    *id = v.book.now(id);
    if v.loaded && v.account.is_some() && talk(v).is_none() && v.book.synced().is_some() {
        put_away(v, cx);
    }
}

/// The task before or after, in the list's order.
pub fn beside(v: &mut Main, by: isize, cx: &mut Cx<Main>) {
    let Some(open_) = open_task(v) else { return };
    let ids = v.row_ids();
    let to = ids.iter().position(|i| *i == open_).and_then(|i| i.checked_add_signed(by)).and_then(|i| ids.get(i)).cloned();
    if let Some(id) = to {
        open(v, &id, cx);
        v.reveal(&id);
    }
}

fn may(v: &Main, id: &Id) -> bool {
    v.shown().tasks.get(id).is_some_and(|t| v.may_change(&t.project))
}

pub fn edit_title(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(id) = open_task(v) else { return };
    let Some(t) = v.shown().tasks.get(&id).filter(|_| may(v, &id)).cloned() else { return };
    if waits(v, cx) {
        return;
    }
    commit(v, cx);
    let f = title_field(&t.title, cx);
    f.focus(cx);
    f.update(cx, |f, cx| f.caret_to_end(cx));
    if let Some(c) = &mut v.card {
        c.title = Some(crate::quick::Title::new(f, &t.title));
    }
    cx.invalidate();
}

fn edit_description(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(id) = open_task(v) else { return };
    let Some(t) = v.shown().tasks.get(&id).filter(|_| may(v, &id)).cloned() else { return };
    if waits(v, cx) {
        return;
    }
    commit(v, cx);
    let f = long_field(w("Description"), &t.description, cx);
    f.focus(cx);
    f.update(cx, |f, cx| f.caret_to_end(cx));
    if let Some(c) = &mut v.card {
        c.description = Some(f);
    }
    cx.invalidate();
}

pub fn new_subtask(v: &mut Main, cx: &mut Cx<Main>) {
    if !open_task(v).is_some_and(|id| may(v, &id)) {
        return;
    }
    if waits(v, cx) {
        return;
    }
    commit(v, cx);
    let f = subtask_field(cx);
    f.focus(cx);
    if let Some(c) = &mut v.card {
        c.subtask = Some(crate::quick::Title::new(f, ""));
    }
    cx.invalidate();
}

fn add_subtask(v: &mut Main, cx: &mut Cx<Main>) {
    v.reread_title(Which::Subtask, cx);
    let Some(t) = open_task(v).and_then(|id| v.shown().tasks.get(&id)).cloned() else { return };
    let Some(line) = v.card.as_ref().and_then(|c| c.subtask.as_ref()) else { return };
    if line.field.read(cx).text().trim().is_empty() {
        escape(v, cx);
        return;
    }
    let q = line.read.clone();
    if q.title.is_empty() || q.title.chars().count() > edit::TITLE || q.description.chars().count() > edit::DESCRIPTION {
        return;
    }
    let into = New { priority: 1, project: Some(t.project.clone()), section: t.section.clone(), parent: Some(t.id.clone()), ..New::default() };
    let step = edit::add(v.shown(), &crate::quick::made(&q, &into, v.shown())).0;
    // (The line is free at once: who types on doesn't wait for the disk.)
    let Some((line, was)) = v.card.as_mut().and_then(|c| c.subtask.as_mut()).map(|t| t.hand_over(cx)) else { return };
    v.reread_title(Which::Subtask, cx);
    v.change(step, After::Subtask(t.id.clone(), line, was), cx);
}

/// The disk didn't take a subtask: it stands in its line again, before what
/// was typed since.
pub fn put_back(v: &mut Main, over: &Id, line: String, was: SavedTitle, cx: &mut Cx<Main>) {
    let Some(c) = v.card.as_mut().filter(|c| c.task() == Some(over)) else { return };
    let title = c.subtask.get_or_insert_with(|| crate::quick::Title::new(subtask_field(cx), ""));
    title.put_back(line, was, cx);
    v.reread_title(Which::Subtask, cx);
}

/// A comment is in the queue: the field empties, but for what was typed
/// since.
pub fn said(v: &mut Main, of: &Of, text: &str, cx: &mut Cx<Main>) {
    let key = of.draft();
    hub().with(move |s| s.set_meta(&key, ""), |_| hub().refresh());
    if let Some(c) = &mut v.card
        && c.of == *of
        && let Some(more) = c.comment.read(cx).text().trim_start().strip_prefix(text).map(|t| t.trim_start().to_owned())
    {
        c.comment.update(cx, |f, cx| f.set_text(more, cx));
        c.along = None;
        (c.names, c.tell) = (None, None);
        c.kept.clear();
        c.scroll.scroll_to_bottom(cx);
    }
}

/// The comment field takes the keyboard, with words an agent gave it.
pub fn comment(v: &mut Main, text: &str, cx: &mut Cx<Main>) {
    let Some(c) = &v.card else { return };
    if !text.is_empty() {
        c.comment.update(cx, |f, cx| f.set_text(text.to_owned(), cx));
        send(v, cx);
        return;
    }
    c.comment.focus(cx);
}

/// The names to offer for the "@" that is being typed.
fn offer_names(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(c) = &v.card else { return };
    let (text, at) = (c.comment.read(cx).text().to_owned(), c.comment.read(cx).selection().end);
    let world = v.shown();
    let project = talk(v).map(|t| t.0).filter(|p| world.projects.get(p).is_some_and(|p| p.assigns()));
    let found = project.and_then(|p| crate::quick::mention(&text, at, world, &p));
    if let Some(c) = &mut v.card {
        c.names = found;
    }
}

/// Puts a name in the comment.
fn name(v: &mut Main, i: usize, cx: &mut Cx<Main>) {
    if let Some(c) = &mut v.card
        && let Some(n) = c.names.take()
    {
        crate::quick::put(&c.comment, &n, i, cx);
        c.comment.focus(cx);
        c.names = None;
        cx.invalidate();
    }
}

/// Who hears of the comment that is being written, in a project with
/// others.
fn tells(v: &Main, text: &str) -> Option<Vec<Id>> {
    let (world, (project, task)) = (v.shown(), talk(v)?);
    if !world.projects.get(&project)?.assigns() || world.assignable(&project).len() < 2 {
        return None;
    }
    let Some(chosen) = v.card.as_ref().and_then(|c| c.tell.clone()) else {
        return Some(task.map_or_else(|| edit::told_of_project(world, &project, text), |t| edit::told(world, &t, text)));
    };
    let mut who = chosen;
    who.extend(edit::mentioned(world, &project, text).into_iter().filter(|p| *p != world.user.id).collect::<Vec<_>>());
    let mut seen = std::collections::HashSet::new();
    who.retain(|p| seen.insert(p.clone()));
    Some(who)
}

/// The people to choose from who hears of the comment.
fn choose_told(v: &mut Main, cx: &mut Cx<Main>) {
    let Some((project, _)) = talk(v) else { return };
    let text = v.card.as_ref().map(|c| c.comment.read(cx).text().to_owned()).unwrap_or_default();
    let Some(now) = tells(v, &text) else { return };
    let items = v
        .shown()
        .assignable(&project)
        .into_iter()
        .filter(|p| p.id != v.shown().user.id)
        .map(|p| Item { on: Some(now.contains(&p.id)), ..Item::new(p.id.to_string(), p.name.clone(), Sign::Person(p.name)) })
        .collect();
    let to = cx.messenger();
    let list = List { name: w("Notify"), items, empty: w("Nobody in the project has that name."), several: true, new: None };
    panel::pick(&mut v.picker, w("Notify"), 280.0, list, v.pressed_at, cx, move |key, _| _ = to.send(Say::Command(format!("tell:{key}"))));
}

pub fn send(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(c) = &v.card else { return };
    let of = c.of.clone();
    let text = c.comment.read(cx).text().trim().to_owned();
    if (text.is_empty() && c.along.is_none()) || text.chars().count() > edit::COMMENT || !talk(v).is_some_and(|t| may_comment(v, &t.0)) {
        return;
    }
    let tell = tells(v, &text);
    let file = c.along.as_ref().map(|a| json!({ "~path": a.path, "file_name": a.name, "file_size": a.size, "file_type": kind_of(&a.path) }));
    let (on, id) = of.on();
    v.change(edit::comment(on, id, &text, file, tell.as_deref()), After::Said(of.clone(), text), cx);
}

fn kind_of(p: &Path) -> String {
    olo_xdg::open::Target::parse(&p.to_string_lossy()).mime()
}

/// A field in the card takes back or does again what was typed in it.
pub fn undo_typing(v: &mut Main, redo: bool, cx: &mut Cx<Main>) -> bool {
    let Some(c) = &v.card else { return false };
    let fields = [c.title.as_ref().map(|t| &t.field), c.description.as_ref(), c.subtask.as_ref().map(|t| &t.field), Some(&c.comment), c.changing.as_ref().map(|c| &c.1)];
    for f in fields.into_iter().flatten().filter(|f| f.is_focused(cx)) {
        let can = if redo { f.read(cx).can_redo() } else { f.read(cx).can_undo() };
        if can {
            f.update(cx, |f, cx| if redo { f.redo_step(cx) } else { f.undo_step(cx) });
            return true;
        }
    }
    false
}

/// Files from the clipboard go along with the comment, text into it.
pub fn paste(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(c) = &v.card else { return };
    if !c.comment.is_focused(cx) {
        return;
    }
    let to = cx.messenger();
    let wanted = ["text/uri-list", "image/png", "image/jpeg", "image/webp", "image/gif", "text/plain;charset=utf-8", "text/plain"].map(str::to_owned).to_vec();
    olo_kit::clipboard::paste_as(wanted, move |held| {
        to.send(Say::Card(Msg::Pasted(held)));
    });
}

fn attach(v: &mut Main, files: Vec<PathBuf>, cx: &mut Cx<Main>) {
    let Some(c) = &v.card else { return };
    let of = c.of.clone();
    let limits = talk(v).map_or(&v.shown().limits, |t| v.shown().limits_of(&t.0));
    let Some(file) = files.into_iter().next().filter(|_| limits.uploads && limits.comments && !v.read_only()) else { return };
    let most = limits.upload_mb;
    cx.work(
        move || {
            let size = std::fs::metadata(&file).map_err(|e| e.to_string())?.len() as i64;
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // (Said before anything is copied or sent.)
            if size > most * 1024 * 1024 {
                return Err(say!("{} is {}. Your plan allows {}.", name, words::size(size), words::size(most * 1024 * 1024)));
            }
            crate::hub::keep_file(&file).map(|(path, name, size)| Along { path, name, size })
        },
        move |r| Say::Card(Msg::Attached(of, r)),
    );
}

pub fn message(v: &mut Main, message: Msg, cx: &mut Cx<Main>) {
    match message {
        Msg::Titled => {
            if let Some(t) = v.card.as_ref().and_then(|c| c.title.as_ref()) {
                crate::lit::keep_unbroken(&t.field, cx);
            }
            reread(v, Which::Own, cx);
        }
        Msg::Commit => {
            v.reread_title(Which::Own, cx);
            if waits(v, cx) {
                return;
            }
            commit(v, cx);
            if let Some(c) = &v.card {
                c.focus.focus(cx);
            }
        }
        Msg::Attach(files) => attach(v, files, cx),
        Msg::Attached(of, r) => match r {
            Ok(a) => {
                if let Some(c) = v.card.as_mut().filter(|c| c.of == of) {
                    c.along = Some(a);
                    c.comment.focus(cx);
                }
            }
            Err(why) => v.say(&why, cx),
        },
        Msg::Pasted(Some((kind, bytes))) => {
            if kind == "text/uri-list" {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let files: Vec<PathBuf> = text
                    .lines()
                    .filter_map(|l| match olo_xdg::open::Target::parse(l.trim()) {
                        olo_xdg::open::Target::Path(p) if l.starts_with("file:") => Some(p),
                        _ => None,
                    })
                    .collect();
                if files.is_empty() {
                    insert(v, text.trim(), cx);
                } else {
                    attach(v, files, cx);
                }
            } else if let Some(end) = kind.strip_prefix("image/") {
                // (A picture with no file yet gets one, named for the day.)
                let name = format!("{} {}.{}", w("Picture"), v.now.strftime("%Y-%m-%d %H.%M.%S"), if end == "jpeg" { "jpg" } else { end });
                let to = cx.messenger();
                aside(move || {
                    let dir = cache().join("pasted");
                    let file = dir.join(name);
                    if std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, bytes)).is_ok() {
                        to.send(Say::Card(Msg::Attach(vec![file])));
                    }
                });
            } else {
                insert(v, &String::from_utf8_lossy(&bytes), cx);
            }
        }
        Msg::Pasted(None) => {}
        Msg::Part(id) => {
            // (Asked again while it comes.)
            if v.card.as_ref().is_some_and(|c| c.coming.get(&id).is_some_and(|f| f.trouble.is_none())) {
                cx.after(Duration::from_millis(200), Say::Card(Msg::Part(id)));
            }
        }
        Msg::Fetched(id, r) => {
            let Some(c) = &mut v.card else { return };
            match r {
                Ok(file) => {
                    if c.coming.remove(&id).is_some() {
                        show_file(file, cx);
                    }
                }
                Err(why) => {
                    if let Some(f) = c.coming.get_mut(&id) {
                        if f.stop.load(Ordering::Relaxed) {
                            c.coming.remove(&id);
                        } else {
                            f.trouble = Some(why);
                        }
                    }
                }
            }
        }
    }
}

fn cache() -> PathBuf {
    olo_xdg::user_cache_home().unwrap_or_else(std::env::temp_dir).join("tickbox")
}

/// Runs something short off the window's looper.
fn aside(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name("tickbox-file".into()).spawn(f).ok();
}

fn insert(v: &Main, text: &str, cx: &mut Cx<Main>) {
    if let Some(c) = &v.card {
        c.comment.update(cx, |f, cx| f.insert(text, cx));
    }
}

fn show_file(file: PathBuf, _: &mut Cx<Main>) {
    aside(move || {
        if let Err(e) = olo_xdg::open::open(&olo_xdg::open::Target::Path(file)) {
            tracing::warn!("a comment's file: {e}");
        }
    });
}

/// Opens a comment's file: at once when it is here, else fetched first.
fn open_file(v: &mut Main, note: &Note, cx: &mut Cx<Main>) {
    let Some(f) = &note.file else { return };
    if let Some(p) = &f.waiting {
        show_file(p.into(), cx);
        return;
    }
    if f.url.is_empty() {
        return;
    }
    let Some(c) = &mut v.card else { return };
    if let Some(running) = c.coming.get(&note.id)
        && running.trouble.is_none()
    {
        return;
    }
    let (part, stop) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
    c.coming.insert(note.id.clone(), Coming { part: part.clone(), stop: stop.clone(), trouble: None });
    // (A file name from somewhere else: only its last part, without what
    // could lead out of the folder.)
    let name: String = f.name.chars().map(|c| if c == '/' || c.is_control() { '_' } else { c }).collect();
    let name = if name.trim_matches('.').is_empty() { "file".into() } else { name };
    let (url, id, note) = (f.url.clone(), note.id.clone(), note.id.clone());
    cx.send(Say::Card(Msg::Part(id.clone())));
    cx.work(
        move || {
            let dir = cache().join("files").join(&*note);
            let file = dir.join(&name);
            if file.exists() {
                return Ok(file);
            }
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            crate::hub::ask(|_, api| {
                api.download(&url, &file, &|got, all| {
                    if let Some(all) = all.filter(|a| *a > 0) {
                        part.store((got * 1000 / all) as u32, Ordering::Relaxed);
                    }
                    !stop.load(Ordering::Relaxed)
                })
                .map_err(tickbox_core::sync::Failure::Net)
            })
            .map_err(|e| crate::list::trouble(&e))?;
            Ok(file)
        },
        move |r| Say::Card(Msg::Fetched(id, r)),
    );
}

/// The card's own commands, for its buttons and for agents.
pub fn command(v: &mut Main, name: &str, rest: &str, cx: &mut Cx<Main>) -> bool {
    if v.card.is_none() {
        return false;
    }
    match name {
        "edit-title" => edit_title(v, cx),
        "edit-description" => edit_description(v, cx),
        "attach" if !rest.is_empty() => attach(v, vec![rest.into()], cx),
        "attach" => {
            let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
            let to = cx.messenger();
            olo_kit::file_panel::show(w("Attach"), olo_kit::file_panel::FilePanel::open(home), move |a| {
                if let olo_kit::file_panel::PanelResult::Chosen(f) = a.result {
                    to.send(Say::Card(Msg::Attach(vec![f])));
                }
            });
        }
        "detach" => {
            if let Some(a) = v.card.as_mut().and_then(|c| c.along.take()) {
                aside(move || _ = std::fs::remove_file(a.path));
            }
        }
        "edit-comment" => {
            let id = v.book.now(rest);
            let Some(n) = v.shown().notes.get(&id).cloned() else { return false };
            let f = long_field(w("Comment"), &n.text, cx);
            f.focus(cx);
            if let Some(c) = &mut v.card {
                c.changing = Some((id, f));
            }
        }
        "keep-comment" => {
            let fits = |f: &Child<TextField>| f.read(cx).text().trim().chars().count() <= edit::COMMENT;
            let Some((id, f)) = v.card.as_mut().filter(|c| c.changing.as_ref().is_some_and(|c| fits(&c.1))).and_then(|c| c.changing.take()) else { return false };
            let text = f.read(cx).text().trim().to_owned();
            if let Some(n) = v.shown().notes.get(&v.book.now(&id)).filter(|n| n.text != text && !(text.is_empty() && n.file.is_none())) {
                let step = edit::change_comment(&n.id, &n.text, &text);
                v.change(step, After::Step, cx);
            }
        }
        "leave-comment" => {
            if let Some(c) = &mut v.card {
                c.changing = None;
            }
        }
        "delete-comment" => {
            let id = v.book.now(rest);
            if !v.shown().notes.contains_key(&id) {
                return false;
            }
            let step = edit::delete_comment(&id);
            v.ask(&w("Delete"), &w("Delete this comment? This can't be undone."), &w("Delete"), step, After::Quiet, cx);
        }
        "notify" => choose_told(v, cx),
        "tell" => {
            let who: Id = rest.into();
            let Some((project, _)) = talk(v) else { return false };
            let text = v.card.as_ref().map(|c| c.comment.read(cx).text().to_owned()).unwrap_or_default();
            let Some(mut all) = tells(v, &text) else { return false };
            match all.iter().position(|p| *p == who) {
                Some(i) => _ = all.remove(i),
                None if v.shown().assignable(&project).iter().any(|p| p.id == who) => all.push(who),
                None => return false,
            }
            if let Some(c) = &mut v.card {
                c.tell = Some(all);
            }
        }
        "react" => {
            // (react:SIGN:ID)
            let Some((sign, id)) = rest.split_once(':') else { return false };
            let Some(n) = v.shown().notes.get(&v.book.now(id)).filter(|_| !v.read_only() && !sign.is_empty()) else { return false };
            let step = edit::react(n, sign, &v.shown().user.id);
            v.change(step, After::Step, cx);
        }
        "copy-comment" => {
            let Some(n) = v.shown().notes.get(&v.book.now(rest)) else { return false };
            crate::view::copy(n.text.clone());
        }
        "open-file" => {
            let Some(n) = v.shown().notes.get(&v.book.now(rest)).cloned() else { return false };
            open_file(v, &n, cx);
        }
        "stop-file" => {
            let id = v.book.now(rest);
            if let Some(f) = v.card.as_ref().and_then(|c| c.coming.get(&id)) {
                f.stop.store(true, Ordering::Relaxed);
            }
        }
        _ => return false,
    }
    cx.invalidate();
    true
}

/// Whether the card takes a window this wide whole.
pub fn fills(wide: f32) -> bool {
    wide < FILLS
}

/// What agents read while a card is open: the menus and the card. The list
/// under it can't be reached, so it isn't there for them either.
pub fn cover(nodes: &mut Vec<olo_kit::commands::UiNode>) {
    let Some(at) = nodes.iter().rposition(|n| n.role == "Dialog") else { return };
    let card = (nodes[at].x, nodes[at].y, nodes[at].x + nodes[at].width, nodes[at].y + nodes[at].height);
    let mut i = 0;
    nodes.retain(|n| {
        let (x, y) = (n.x + n.width / 2.0, n.y + n.height / 2.0);
        // (Text that was cut short is told of last, whatever holds it.)
        let inside = x >= card.0 && x <= card.2 && y >= card.1 && y <= card.3;
        i += 1;
        n.role == "Window" || y < olo_kit::menu::BAR_HEIGHT || i > at && (inside || n.offscreen)
    });
}

/// Whether a card still rises, or the list still gets light again.
pub fn moves(v: &Main) -> bool {
    let on = |since: Option<Instant>, long| since.is_some_and(|s| motion::progress(s, long) < 1.0);
    on(v.rose, motion::SLIDE) || on(v.went, FADE)
}

fn dim(strong: f32) -> Hsla {
    style::c([0, 0, 0, (DIM * strong).round() as u8])
}

/// The list gets light again after a card. It takes clicks meanwhile.
pub fn after(v: &Main) -> Option<Element> {
    let far = motion::progress(v.went?, FADE);
    (far < 1.0).then(|| div().absolute().inset_0().bg(dim(1.0 - far)).into_element())
}

/// The card over the dimmed window.
pub fn over(v: &mut Main, wide: f32, high: f32, cx: &mut Cx<Main>) -> Element {
    let fills = fills(wide);
    // (Comments alone have no fields beside them.)
    let across = if v.card.as_ref().is_some_and(|c| c.task().is_some()) { WIDE } else { ONE };
    let (cw, ch) = if fills { (wide, high) } else { (sized().wide(across).min(wide - 2.0 * EDGE), HIGH.max(high * 0.78).min(high - 2.0 * EDGE).min(sized().wide(620.0))) };
    let ch = if fills { ch } else { ch.max(240.0).min(high) };
    let name = open_task(v).map_or_else(|| w("Comments").into(), |id| v.task(&id).map(|t| crate::markdown::plain(t.name())).unwrap_or_default());
    let face = face(v, cw, ch, cx);
    let rim = canvas(|g, b| {
        let p = theme::palette();
        style::frame_rect(g, style::snap(g, b), style::c(olo_theme::mix(p.panel_background, p.panel_text, 0.45)));
    })
    .paint_key(9)
    .absolute()
    .inset_0();
    // (A press on the card is the card's: one beside it closes it.)
    let shadow = canvas(|g, b| style::soft_shadow(g, style::snap(g, b), &theme::palette())).paint_key(style::key("card-shadow")).absolute().inset_0();
    // (It is there at once, and can be used while it rises. Seen through it
    // the list's words would lie over its own.)
    let far = v.rose.map_or(1.0, |s| motion::progress(s, motion::SLIDE));
    let below = ((1.0 - motion::eased(far)) * RISE * v.scale).round() / v.scale;
    let card = div()
        .agent("Dialog", name)
        .agent_clickable(false)
        .relative()
        .top(px(below))
        .w(px(cw))
        .h(px(ch))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, cx| cx.stop_propagation())
        .children((!fills).then_some(shadow))
        .child(face)
        .children((!fills).then_some(rim));
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(dim(motion::part(far, 0.0, 0.7)))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut Main, _: &MouseDownEvent, cx| close(v, cx)))
        .child(card)
        .into_element()
}

/// A task's own window.
pub fn alone(v: &mut Main, wide: f32, high: f32, cx: &mut Cx<Main>) -> Element {
    if v.card.is_none() {
        return div().into_element();
    }
    face(v, wide, high, cx)
}

fn face(v: &mut Main, wide: f32, high: f32, cx: &mut Cx<Main>) -> Element {
    let p = theme::palette();
    let Some((project, task)) = talk(v) else { return div().size_full().bg(style::c(p.panel_background)).into_element() };
    let Some(t) = task else { return talked(v, &project, wide, high, cx) };
    let one = wide < sized().wide(ONE);
    let left_w = if one { wide } else { wide - fields_wide() };
    let focus = v.card.as_ref().map(|c| c.focus.clone()).unwrap_or_default();
    let mut left = left(v, &t, left_w, cx);
    if one {
        left = left.child(div().mt(px(m::SPACING)).child(fields(v, &t, left_w - 2.0 * INSET, cx)));
    }
    let left = left.child(below(v, &t, left_w, cx));
    let scroll = v.card.as_ref().map(|c| c.scroll.clone()).unwrap_or_default();
    let reading = div().flex_1().min_h_0().w_full().child(ScrollView::new(&scroll).border(false).auto_hide(true).child(left));
    let column = div().w(px(left_w)).h_full().flex_shrink_0().flex().flex_col().bg(style::c(p.document_background)).child(reading).child(writer(v, left_w, high, cx));
    let mut row = div().flex_1().min_h_0().w_full().flex().flex_row().child(column);
    if !one {
        let side = v.card.as_ref().map(|c| c.side.clone()).unwrap_or_default();
        let edge = canvas(|g, b| {
            let p = theme::palette();
            style::vline(g, b.left(), b.top(), b.bottom(), marks::line(&p));
        })
        .paint_key(8)
        .absolute()
        .inset_0();
        let inner = div().w_full().py(px(m::SPACING)).px(px(INSET)).child(fields(v, &t, fields_wide() - 2.0 * INSET, cx));
        row = row.child(div().relative().w(px(fields_wide())).h_full().flex_shrink_0().child(edge).child(ScrollView::new(&side).border(false).auto_hide(true).child(inner)));
    }
    whole(&focus, cx).child(top(v, &t.project, Some(&t), wide, cx)).child(row).into_element()
}

/// What every card has: its ground, the keys and files that are dropped.
fn whole(focus: &FocusHandle, cx: &mut Cx<Main>) -> olo_kit::Element {
    div()
        .size_full()
        .bg(style::c(theme::palette().panel_background))
        .flex()
        .flex_col()
        .track_focus(focus)
        .on_key_down(cx.listener(keys))
        .on_drop(cx.listener(|_: &mut Main, files: &ExternalPaths, cx| cx.send(Say::Card(Msg::Attach(files.paths().to_vec())))))
}

/// The comments on a project, and the field for another.
fn talked(v: &mut Main, project: &Id, wide: f32, high: f32, cx: &mut Cx<Main>) -> Element {
    let p = theme::palette();
    let (focus, scroll) = v.card.as_ref().map(|c| (c.focus.clone(), c.scroll.clone())).unwrap_or_default();
    let notes = v.shown().notes_on(project);
    let reading = if notes.is_empty() {
        let said = if may_comment(v, project) { w("No comments yet. Write the first one below.") } else { w("No comments yet.") };
        olo_kit::widgets::EmptyState::new(said).into_element()
    } else {
        let room = wide - 2.0 * INSET;
        let mut col = div().w_full().px(px(INSET)).pb(px(INSET)).flex().flex_col().child(heading(w("Comments"), notes.len().to_string()));
        for n in &notes {
            col = col.child(note(v, n, room, cx));
        }
        ScrollView::new(&scroll).border(false).auto_hide(true).child(col).into_element()
    };
    let column = div().flex_1().min_h_0().w_full().flex().flex_col().bg(style::c(p.document_background)).child(div().flex_1().min_h_0().w_full().child(reading)).child(writer(v, wide, high, cx));
    whole(&focus, cx).child(top(v, project, None, wide, cx)).child(column).into_element()
}

fn keys(v: &mut Main, e: &KeyDownEvent, cx: &mut Cx<Main>) {
    if v.is_ahead(e) {
        cx.stop_propagation();
        return;
    }
    let (key, md) = (e.keystroke.key.as_str(), e.keystroke.modifiers);
    // (On a Mac's keyboard Olo sends ⌘↑ and ⌘↓ as Ctrl with Home and End to
    // every app whose ID isn't one of its own.)
    let by = match key {
        "up" | "home" => -1,
        "down" | "end" => 1,
        _ => 0,
    };
    if with_command(&md) && by != 0 {
        beside(v, by, cx);
        cx.stop_propagation();
        return;
    }
    if with_command(&md) && key == "enter" {
        if v.card.as_ref().is_some_and(|c| c.changing.is_some()) {
            _ = command(v, "keep-comment", "", cx);
        } else {
            send(v, cx);
        }
        cx.stop_propagation();
        return;
    }
    // (Todoist's letters, while the card itself has the keyboard.)
    if v.card.as_ref().is_some_and(|c| c.focus.is_focused(cx)) && !md.control && !md.alt && !md.platform {
        let command = match (key, md.shift) {
            ("c", false) => "comment",
            // (The others are for a task.)
            _ if open_task(v).is_none() => return,
            ("e" | "space", _) => "complete",
            ("t", false) => "date",
            ("t", true) => "day:none",
            ("d", false) => "deadline",
            ("y", false) => "priority",
            ("1", _) => "priority:1",
            ("2", _) => "priority:2",
            ("3", _) => "priority:3",
            ("4", _) => "priority:4",
            ("l", false) => "labels",
            ("v", false) => "move",
            ("r", true) => "assign",
            ("f2", _) | ("enter", false) => "rename",
            ("a", false) => "subtask",
            ("delete" | "backspace", _) => "delete",
            _ => return,
        };
        if v.by_letter(command, cx) {
            cx.stop_propagation();
        }
    }
}

/// The line over it all: where the task is, or which project it is, and
/// what closes it.
fn top(v: &Main, id: &Id, t: Option<&Task>, wide: f32, cx: &mut Cx<Main>) -> Element {
    let project = marks::project_of(v.shown(), id);
    let section = t.and_then(|t| t.section.as_ref()).and_then(|s| v.shown().sections.get(s)).map(|s| s.name.clone());
    let (name, color) = project.unwrap_or_default();
    let said = match &section {
        Some(s) => format!("{name} / {s}"),
        None => name.clone(),
    };
    let to = if v.shown().inbox() == Some(id) { Place::Inbox } else { Place::Project(id.clone()) };
    let icon = v.shown().projects.get(id).and_then(|p| p.icon.clone()).filter(|i| crate::signs::known(i));
    let key = style::key((&said, &color, &icon));
    let label = said.clone();
    let room = wide - 2.0 * INSET - 4.0 * 24.0 - 16.0;
    // (A task's own window has no list to go to.)
    let goes = !v.alone;
    let where_ = control("where", room.max(60.0), 24.0, move |g, b, s| {
        let p = theme::palette();
        match &icon {
            Some(i) => {
                _ = crate::signs::paint(g, style::snap_centred(g, point(b.left() + px(4.0), b.center().y), 14.0, 14.0), i, style::c(marks::colour(&color, p.panel_background)), p.panel_background)
            }
            None => marks::dot(g, point(b.left() + px(4.0), b.center().y), marks::colour(&color, p.panel_background)),
        }
        let ink = if s.hovered && goes { style::c(p.panel_text) } else { style::secondary_text(&p) };
        let at = style::label_fit(g, b.left() + px(15.0), b.center().y, style::Align::Left, label.clone(), sized().plain(), marks::plain(), ink, b.size.width - px(15.0));
        if s.focused {
            style::hline(g, at.left(), at.right(), at.bottom(), style::c(p.control_highlight));
        }
    })
    .look(key)
    .shrinks();
    let where_ = if goes { where_.focusable().agent("Link", said, None).on_click(cx.msg_with(move |_: &ClickEvent| Say::Go(to.clone()))) } else { where_.agent("Text", said, None) };
    let line = canvas(|g, b| {
        let p = theme::palette();
        style::hline_above(g, b.left(), b.right(), b.bottom(), marks::line(&p));
    })
    .paint_key(6)
    .absolute()
    .inset_0();
    let mut row = div().relative().w_full().h(px(TOP)).flex_shrink_0().pl(px(INSET)).pr(px(12.0)).flex().flex_row().items_center().child(line).child(where_).child(div().flex_1());
    if let (Some(t), false) = (t, v.alone) {
        let ids = v.row_ids();
        let at = ids.iter().position(|i| *i == t.id);
        row = row
            .child(tool("before", w("The Task Before"), Mark::Up, does(cx, "previous")).enabled(at.is_some_and(|i| i > 0)))
            .child(tool("after", w("The Task After"), Mark::Down, does(cx, "next")).enabled(at.is_some_and(|i| i + 1 < ids.len())));
    }
    if t.is_some() {
        row = row.child(tool(
            "more",
            w("More"),
            Mark::More,
            cx.listener(|v: &mut Main, _: &ClickEvent, cx| {
                let at = cx.listener_bounds();
                crate::view::more(v, at, cx);
            }),
        ));
    }
    if !v.alone {
        row = row.child(tool("close-card", w("Close"), Mark::Cross, does(cx, "close-card")));
    }
    row.into_element()
}

/// The title and the description.
fn left(v: &mut Main, t: &Arc<Task>, wide: f32, cx: &mut Cx<Main>) -> olo_kit::Element {
    let p = theme::palette();
    let scale = cx.scale_factor();
    let mut col = div().w_full().p(px(INSET)).flex().flex_col();
    if let Some(up) = t.parent.as_ref().and_then(|id| v.task(id)).cloned() {
        let name = crate::markdown::plain(up.name());
        let said = name.clone();
        col = col.child(
            control("parent", wide - 2.0 * INSET, sized().grown(20.0, 1.5), move |g, b, s| {
                let p = theme::palette();
                let ink = if s.hovered { style::c(p.panel_text) } else { style::secondary_text(&p) };
                marks::mark(g, Mark::Back, b.left() + px(3.0), b.center().y, ink);
                style::label_fit(g, b.left() + px(TEXT), b.center().y, style::Align::Left, name.clone(), sized().detail(), marks::plain(), ink, b.size.width - px(TEXT));
            })
            .look(&said)
            .focusable()
            .agent("Link", said, None)
            .on_click(cx.msg_with(move |_: &ClickEvent| Say::Open(up.id.clone()))),
        );
    }
    // What Todoist said no to, in its own words.
    let refused: Vec<(i64, String)> = v.book.undecided().filter(|q| crate::win::about_of(&q.command).contains(&t.id)).map(|q| (q.seq, q.refusal.clone().unwrap_or_default())).collect();
    for (seq, why) in refused {
        let said = if why.is_empty() { w("It isn't known whether Todoist got the last change.").to_string() } else { say!("Todoist refused the last change: {}", why) };
        col = col.child(
            div().mb(px(m::STACK)).flex().flex_col().gap(px(m::TIGHT)).child(StringView::new(said).size(sized().plain()).wrap(true).color(style::c(p.hue_text(olo_theme::Hue::Red)))).child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(m::TIGHT))
                    .child(Button::new(w("Retry")).id(format!("retry-{seq}")).small().on_click(cx.msg_with(move |_: &ClickEvent| Say::Command(format!("retry:{seq}")))))
                    .child(Button::new(w("Discard Change")).id(format!("discard-{seq}")).small().on_click(cx.msg_with(move |_: &ClickEvent| Say::Command(format!("ask-discard:{seq}"))))),
            ),
        );
    }
    let done = t.checked;
    let room = wide - 2.0 * INSET - TEXT;
    let may = may(v, &t.id);
    let c = v.card.as_ref().expect("a card is open");
    // The circle and the title.
    let circle = (!t.uncompletable()).then(|| {
        let pr = t.p();
        control("check", CHECK + 4.0, CHECK + 4.0, move |g, b, s| {
            let p = theme::palette();
            marks::check(g, b.center(), CHECK, pr, done, p.document_background, &p);
            if s.hovered && s.enabled && !done {
                marks::check_over(g, b.center(), CHECK, pr, p.document_background, &p);
            }
            if s.focused {
                style::frame_rect(g, style::snap(g, b), style::c(p.control_highlight));
            }
        })
        .look((pr, done))
        .focusable()
        .enabled(may || done && v.may_change(&t.project))
        .unfaded()
        .agent("CheckBox", w("Complete"), Some(done))
        .on_click(does(cx, "complete"))
    });
    let title = match &c.title {
        Some(t) => {
            let rows = t.field.read(cx).rows_at(px(room)) as f32;
            let high = rows * f32::from(TextField::line_height_for(scale, sized().lead()));
            let field = div()
                .h(px(high))
                .capture_key_down(crate::lit::no_break)
                .capture_key_down(cx.listener(|v: &mut Main, e: &KeyDownEvent, cx| v.title_key(Which::Own, e, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(|v: &mut Main, _: &MouseUpEvent, cx| v.unread_title_word(Which::Own, cx)))
                .on_focus_changed(left_field(cx))
                .child(t.view((marks::bold(), sized().lead()), false, cx));
            let names = t.names.as_ref().map(|n| div().mt(px(2.0)).child(n.view(room, cx.listener(|v: &mut Main, i: &usize, cx| v.take_title_name(Which::Own, *i, cx)))));
            let long = count_of(t.said().chars().count(), edit::TITLE, &p).0;
            let about = count_of(described(v, t), edit::DESCRIPTION, &p).0;
            let whole = div().w_full().flex().flex_col().child(field).children(names).children(long).children(about);
            div().flex_1().min_w_0().child(titled(Which::Own, whole, cx)).into_element()
        }
        None => {
            let ink = if done { style::secondary_text(&p) } else { style::c(p.document_text) };
            let rich = Rich::line(t.name());
            let para = rich.para(sized().lead(), marks::bold(), ink, room, Some(12), done);
            words_block(rich, para, "Heading", if may { Some("edit-title") } else { None }, cx).flex_1().min_w_0().into_element()
        }
    };
    let mut row = div().flex().flex_row().items_start();
    match circle {
        Some(c) => {
            // (Beside the middle of the title's first line, whatever its size.)
            let down = (sized().lead() - style::LEAD_SIZE) * style::LINE_HEIGHT / 2.0 - 1.0;
            row = row.child(div().w(px(TEXT)).flex_shrink_0().ml(px(-2.0)).mr(px(2.0)).mt(px((down * scale).round() / scale)).child(c));
        }
        None => row = row.child(div().w(px(TEXT)).flex_shrink_0()),
    }
    col = col.child(row.child(title));
    // The description, under the title's words.
    let about = match &c.description {
        Some(f) => {
            let rows = f.read(cx).rows_at(px(room)).clamp(2, 14) as f32;
            let high = rows * f32::from(TextField::line_height_for(scale, sized().plain()));
            let said = count_of(f.read(cx).text().chars().count(), edit::DESCRIPTION, &p).0;
            Some(div().flex().flex_col().child(div().h(px(high)).on_focus_changed(left_field(cx)).child(f)).children(said).into_element())
        }
        None if !t.description.trim().is_empty() => {
            let rich = Rich::text(&t.description);
            let para = rich.para(sized().plain(), marks::plain(), if done { style::secondary_text(&p) } else { style::c(p.document_text) }, room, None, false);
            Some(words_block(rich, para, "Text", if may { Some("edit-description") } else { None }, cx).into_element())
        }
        None if may => Some(
            control("add-description", room, sized().grown(20.0, 1.5), |g, b, s| {
                let p = theme::palette();
                let ink = if s.hovered || s.focused { style::c(p.document_text) } else { style::secondary_text(&p) };
                style::label(g, b.left(), b.center().y, style::Align::Left, w("Description"), sized().plain(), marks::plain(), ink);
            })
            .focusable()
            .agent("Button", w("Description"), None)
            .on_click(does(cx, "edit-description"))
            .into_element(),
        ),
        None => None,
    };
    if let Some(a) = about {
        col = col.child(div().ml(px(TEXT)).mt(px(m::TIGHT)).child(a));
    }
    col.pb(px(0.0))
}

/// A field that is left keeps what was typed.
fn left_field(cx: &Cx<Main>) -> impl Fn(&bool, &mut olo_kit::WindowCx) + 'static {
    cx.listener(|v: &mut Main, on: &bool, cx| {
        if !on {
            commit(v, cx);
        }
    })
}

/// Words with Markdown: a click on a link follows it, one anywhere else
/// begins to change them.
fn words_block(rich: Rich, para: olo_kit::para::Para, role: &'static str, edits: Option<&'static str>, cx: &mut Cx<Main>) -> olo_kit::Element {
    let (w_, h) = (para.w, para.h.max(18.0));
    let rich = std::rc::Rc::new(rich);
    let para = std::rc::Rc::new(para);
    let (text, shown) = (rich.clone(), para.clone());
    let key = style::key((&rich.text, w_.to_bits(), h.to_bits(), role));
    let paint = canvas(move |g, b| {
        shown.paint(g, b.origin);
        g.agent(agent::Node { role, name: Some(text.text.clone().into()), bounds: b, enabled: true, clickable: edits.is_some(), ..Default::default() });
        for (range, _) in &text.links {
            // (One that goes on in a second row is two places to click.)
            for part in shown.rects_of(range.clone()) {
                let at = Bounds { origin: b.origin + part.origin, size: part.size };
                g.set_cursor_style(olo_kit::CursorStyle::PointingHand, at);
                g.agent(agent::Node { role: "Link", name: Some(text.text[range.clone()].to_owned().into()), bounds: at, enabled: true, clickable: true, ..Default::default() });
            }
        }
    })
    .paint_key(key)
    .w_full()
    .h(px(h));
    div().w_full().child(paint).on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v: &mut Main, e: &MouseDownEvent, cx| {
            // (Not from the drawing: words that stay the same aren't drawn
            // again, so what it noted belongs to an older picture.)
            let b = cx.listener_bounds();
            let at = para.index_at(point(e.position.x - b.left(), e.position.y - b.top()));
            if let Some(to) = at.and_then(|i| rich.link_at(i)) {
                olo_kit::links::open_with_policy(to, olo_kit::links::Policy::WebOnly);
            } else if let Some(c) = edits {
                _ = v.command(c, cx);
            }
            cx.stop_propagation();
        }),
    )
}

fn heading(said: SharedString, count: String) -> Element {
    let mut row = div().mt(px(m::WINDOW_INSET)).mb(px(m::TIGHT)).flex().flex_row().gap(px(8.0)).child(StringView::new(said).size(sized().plain()).bold(true));
    if !count.is_empty() {
        row = row.child(StringView::new(count).size(sized().plain()).dim(true));
    }
    row.into_element()
}

/// The subtasks and the comments, in the title's columns.
fn below(v: &mut Main, t: &Arc<Task>, wide: f32, cx: &mut Cx<Main>) -> Element {
    let mut col = div().w_full().pb(px(INSET)).flex().flex_col();
    let kids = v.shown().children(&t.id);
    let mut done: Vec<Arc<Task>> = v.shown().done.values().filter(|d| d.parent.as_ref() == Some(&t.id)).cloned().collect();
    done.sort_by_key(|d| std::cmp::Reverse(d.completed));
    let may = may(v, &t.id);
    let room = wide - 2.0 * INSET;
    if !kids.is_empty() || !done.is_empty() || may {
        // (As the task's row counts them.)
        let all = kids.len() + done.len();
        col = col.child(heading(w("Subtasks"), if all > 0 { format!("{}/{all}", done.len()) } else { String::new() }));
    }
    for k in kids.iter().chain(&done) {
        col = col.child(subtask(v, k, room, cx));
    }
    if may {
        let line = v.card.as_ref().and_then(|c| c.subtask.as_ref());
        col = col.child(match line {
            Some(line) => {
                let plus = canvas(|g, b| {
                    let p = theme::palette();
                    marks::check(g, point(b.left() + px(CHECK / 2.0), b.center().y), CHECK, 4, false, p.document_background, &p);
                })
                .paint_key(1)
                .w(px(TEXT))
                .h_full()
                .flex_shrink_0();
                let field = div()
                    .flex_1()
                    .min_w_0()
                    .h(px(m::CONTROL_HEIGHT))
                    .capture_key_down(cx.listener(|v: &mut Main, e: &KeyDownEvent, cx| v.title_key(Which::Subtask, e, cx)))
                    .on_mouse_up(MouseButton::Left, cx.listener(|v: &mut Main, _: &MouseUpEvent, cx| v.unread_title_word(Which::Subtask, cx)))
                    .child(line.view((marks::plain(), sized().plain()), true, cx));
                let row = div().w_full().h(px(sized().short_row())).flex().flex_row().items_center().child(plus).child(field);
                let names = line.names.as_ref().map(|n| n.view(room - TEXT, cx.listener(|v: &mut Main, i: &usize, cx| v.take_title_name(Which::Subtask, *i, cx))));
                let p = theme::palette();
                let long = count_of(line.said().chars().count(), edit::TITLE, &p).0;
                let about = count_of(line.read.description.chars().count(), edit::DESCRIPTION, &p).0;
                let under = div().pl(px(TEXT)).flex().flex_col().children(names).children(long).children(about);
                titled(Which::Subtask, div().w_full().flex().flex_col().child(row).child(under), cx)
            }
            None => control("new-subtask", room, sized().short_row(), |g, b, s| {
                let p = theme::palette();
                let ink = if s.hovered || s.focused { style::c(p.document_text) } else { style::secondary_text(&p) };
                marks::mark(g, Mark::Plus, b.left() + px((CHECK - 10.0) / 2.0), b.center().y, ink);
                style::label(g, b.left() + px(TEXT), b.center().y, style::Align::Left, w("New Subtask"), sized().plain(), marks::plain(), ink);
            })
            .focusable()
            .agent("Button", w("New Subtask"), None)
            .on_click(does(cx, "subtask"))
            .into_element(),
        });
    }
    let notes = v.shown().notes_of(&t.id);
    if !notes.is_empty() {
        col = col.child(heading(w("Comments"), notes.len().to_string()));
        for n in &notes {
            col = col.child(note(v, n, room, cx));
        }
    }
    col.into_element()
}

fn subtask(v: &Main, k: &Arc<Task>, room: f32, cx: &mut Cx<Main>) -> Element {
    let closed = v.shown().done.values().filter(|d| d.parent.as_ref() == Some(&k.id)).count();
    let kids = (closed, closed + v.shown().children(&k.id).len());
    let facts = marks::facts(v.shown(), k, &v.now, kids, v.refused().contains(&k.id), None, v.shown().notes_of(&k.id).len(), false);
    let two = !facts.is_empty();
    let high = if two { sized().short_two() } else { sized().short_row() };
    let done = k.checked;
    let tick = v.done(k);
    let may = v.may_change(&k.project);
    let key = style::key((&facts, k.title.as_str(), k.priority, tick.key(), may));
    let (shown, task) = (facts.clone(), k.clone());
    let paint = canvas(move |g, b| {
        let p = theme::palette();
        let cy = if two { b.top() + px(sized().short_first()) } else { b.center().y };
        if !task.uncompletable() {
            marks::check(g, point(b.left() + px(CHECK / 2.0), cy), CHECK, task.p(), tick, p.document_background, &p);
        }
        crate::list::title(g, &task, b.left() + px(TEXT), b.right(), cy, (style::c(p.document_text), style::secondary_text(&p)), tick);
        marks::second_line(g, &shown, b.left() + px(TEXT), b.right(), b.top() + px(sized().short_second()), p.document_background, &p, None);
        let name = crate::markdown::plain(task.name());
        g.agent(agent::Node {
            role: "ListItem",
            name: Some(name.clone().into()),
            value: marks::told(task.p(), &shown, None, None, false),
            bounds: b,
            enabled: true,
            clickable: true,
            checked: Some(done),
            ..Default::default()
        });
        if !task.uncompletable() {
            let circle = Bounds { origin: point(b.left(), cy - px(CHECK / 2.0)), size: size(px(CHECK), px(CHECK)) };
            g.agent(agent::Node { role: "CheckBox", name: Some(name.into()), bounds: circle, enabled: may, clickable: true, checked: Some(done), ..Default::default() });
        }
    })
    .paint_key(key)
    .w(px(room))
    .h(px(high));
    let id = k.id.clone();
    let area = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
    let seen = area.clone();
    div()
        .relative()
        .child(paint)
        .child(canvas(move |_, b| seen.set(b)).absolute().inset_0())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v: &mut Main, e: &MouseDownEvent, cx| {
                cx.stop_propagation();
                if f32::from(e.position.x - area.get().left()) < TEXT - 4.0 {
                    let open = v.shown().tasks.get(&id).is_some_and(|t| !t.uncompletable());
                    let act = if open { Act::Complete } else { Act::Uncomplete };
                    v.act(std::slice::from_ref(&id), &act, cx);
                } else {
                    cx.send(Say::Open(id.clone()));
                }
            }),
        )
        .into_element()
}

fn note(v: &Main, n: &Arc<Note>, room: f32, cx: &mut Cx<Main>) -> Element {
    let p = theme::palette();
    let w_ = v.shown();
    let mine = n.by.as_ref().is_none_or(|by| *by == w_.user.id);
    let name = if mine { w_.user.name.clone() } else { n.by.as_ref().and_then(|b| w_.people.get(b)).map(|p| p.name.clone()).unwrap_or_else(|| w("Someone").into()) };
    let at = n.at.map(|t| words::moment(t, &v.now)).unwrap_or_else(|| w("Not sent yet").into());
    let changing = v.card.as_ref().and_then(|c| c.changing.as_ref()).filter(|c| c.0 == n.id).map(|c| &c.1);
    let key = style::key((&name, &at, crate::faces::turn()));
    let head = canvas(move |g, b| {
        let p = theme::palette();
        marks::person(g, point(b.left() + px(9.0), b.center().y), marks::PERSON, &name, &name, p.document_background);
        let at_ = style::label_fit(g, b.left() + px(TEXT), b.center().y, style::Align::Left, name.clone(), sized().plain(), marks::bold(), style::c(p.document_text), b.size.width - px(TEXT + 100.0));
        style::label_fit(g, at_.right() + px(8.0), b.center().y, style::Align::Left, at.clone(), sized().detail(), marks::plain(), style::secondary_text(&p), b.right() - at_.right() - px(8.0));
        g.agent(agent::Node::label(format!("{name}, {at}"), b));
    })
    .paint_key(key)
    .w(px(room))
    .h(px(sized().grown(22.0, 1.5)));
    let mut col = div().w_full().mb(px(m::STACK)).flex().flex_col().child(head);
    let inner = room - TEXT;
    if let Some(f) = changing {
        let (said, over) = count_of(f.read(cx).text().trim().chars().count(), edit::COMMENT, &p);
        let rows = f.read(cx).rows_at(px(inner)).clamp(2, 10) as f32;
        let high = rows * f32::from(TextField::line_height_for(cx.scale_factor(), sized().plain())) + 8.0;
        col = col.child(div().ml(px(TEXT)).h(px(high)).child(f)).child(
            div()
                .ml(px(TEXT))
                .mt(px(m::TIGHT))
                .flex()
                .flex_row()
                .gap(px(m::TIGHT))
                .child(Button::new(w("Cancel")).id("leave-comment").small().on_click(does(cx, "leave-comment")))
                .child(filled("keep-comment", w("Save"), Size::Small, 0.0, does(cx, "keep-comment")).enabled(!over).tip(w("⌘Return")))
                .children(said),
        );
    } else if !n.text.is_empty() {
        let rich = Rich::text(&n.text);
        let para = rich.para(sized().plain(), marks::plain(), style::c(p.document_text), inner, None, false);
        col = col.child(div().ml(px(TEXT)).child(words_block(rich, para, "Text", None, cx)));
    }
    if let Some(f) = &n.file {
        col = col.child(div().ml(px(TEXT)).mt(px(4.0)).child(file_row(v, n, f, inner, cx)));
    }
    if !n.reactions.is_empty() {
        let mut row = div().ml(px(TEXT)).mt(px(4.0)).flex().flex_row().flex_wrap().gap(px(m::TIGHT));
        for (sign, who) in &n.reactions {
            row = row.child(reaction(v, n, sign, who, cx));
        }
        col = col.child(row);
    }
    let shared = talk(v).and_then(|t| w_.projects.get(&t.0)).is_some_and(|p| p.assigns());
    let on: Vec<bool> = SIGNS.iter().map(|s| n.reactions.get(*s).is_some_and(|who| who.contains(&w_.user.id))).collect();
    let (id, may) = (n.id.clone(), !v.read_only());
    let writes = mine && may;
    col.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |_: &mut Main, e: &MouseDownEvent, cx| {
            cx.stop_propagation();
            let mut signs = Menu::new(w("React"));
            for (s, on) in SIGNS.iter().zip(&on) {
                signs = signs.item(s.to_string(), format!("react:{s}:{id}")).checked(*on).enabled(may);
            }
            let mut menu = Menu::new(w("Comment"));
            if shared {
                menu = menu.submenu(signs).separator();
            }
            let menu = menu
                .item(w("Copy"), format!("copy-comment:{id}"))
                .item(w("Edit"), format!("edit-comment:{id}"))
                .enabled(writes)
                .separator()
                .item(w("Delete…"), format!("delete-comment:{id}"))
                .enabled(writes);
            let view = cx.view_ref();
            olo_kit::menu::context_menu(cx, menu, e.position, move |cmd, cx| {
                let cmd = cmd.to_owned();
                view.update(cx, move |v: &mut Main, cx| _ = v.command(&cmd, cx));
            });
        }),
    )
    .into_element()
}

/// The signs Todoist's apps offer first.
const SIGNS: [&str; 8] = ["👍", "❤️", "🎉", "😄", "😮", "😢", "👀", "✅"];

/// A sign on a comment and how many gave it: a click gives it too, or
/// takes this person's back.
fn reaction(v: &Main, n: &Note, sign: &str, who: &[Id], cx: &mut Cx<Main>) -> Element {
    let world = v.shown();
    let names = who.iter().map(|p| world.person(p).map_or_else(|| w("Someone").to_string(), |p| p.name)).collect::<Vec<_>>().join(", ");
    let mine = who.contains(&world.user.id);
    let said = format!("{sign} {}", who.len());
    let (label, command) = (said.clone(), format!("react:{sign}:{}", n.id));
    let wide = style::text_width_app(&said, sized().detail(), &marks::plain()).ceil() + 16.0;
    control(format!("react-{sign}-{}", n.id), wide, sized().grown(22.0, 1.0), move |g, b, s| {
        let p = theme::palette();
        let b = style::snap(g, b);
        let mut ground = olo_theme::mix(p.document_background, p.panel_text, if s.hovered && s.enabled { 0.1 } else { 0.05 });
        if mine {
            ground = style::selection_ground(&p, p.document_background, true);
        }
        g.paint_quad(olo_kit::fill(b, style::c(ground)).corner_radii(px(m::CARD_RADIUS)));
        if s.focused {
            style::frame_rect(g, b, style::c(p.control_highlight));
        }
        style::label(g, b.center().x, b.center().y, style::Align::Center, label.clone(), sized().detail(), marks::plain(), style::c(p.document_text));
    })
    .look((&said, mine))
    .focusable()
    .enabled(!v.read_only())
    .unfaded()
    .tip(names.clone())
    .agent_value("Button", said, names)
    .on_click(cx.msg_with(move |_: &ClickEvent| Say::Command(command.clone())))
    .into_element()
}

fn file_icon(kind: &str) -> &'static str {
    match kind.split('/').next().unwrap_or("") {
        "image" => "image",
        "audio" => "audio",
        "video" => "video",
        _ if kind.contains("pdf") => "pdf",
        _ => "document",
    }
}

/// A comment's file: a click opens it, and while it comes the row says how
/// far it is and stops it.
fn file_row(v: &Main, n: &Note, f: &Attachment, room: f32, cx: &mut Cx<Main>) -> Element {
    let coming = v.card.as_ref().and_then(|c| c.coming.get(&n.id));
    let part = coming.filter(|c| c.trouble.is_none()).map(|c| c.part.load(Ordering::Relaxed));
    let said = match coming {
        Some(Coming { trouble: Some(why), .. }) => why.clone(),
        Some(_) => say!("{}, click to stop", w("Getting it…")),
        None if f.size > 0 => words::size(f.size),
        None => String::new(),
    };
    let (name, icon) = (f.name.clone(), file_icon(&f.kind));
    let label = format!("{name} {said}");
    let id = n.id.clone();
    let running = part.is_some();
    control(format!("file-{}", n.id), room.min(320.0), 28.0, move |g, b, s| {
        let p = theme::palette();
        let b = style::snap(g, b);
        let ground = olo_theme::mix(p.document_background, p.panel_text, if s.hovered { 0.1 } else { 0.05 });
        g.paint_quad(olo_kit::fill(b, style::c(ground)).corner_radii(px(m::CARD_RADIUS)));
        if let Some(part) = part {
            let done = Bounds { origin: b.origin, size: size(b.size.width * (part as f32 / 1000.0), b.size.height) };
            g.paint_quad(olo_kit::fill(style::snap(g, done), style::c(style::selection_ground(&p, p.document_background, true))).corner_radii(px(m::CARD_RADIUS)));
        }
        if s.focused {
            style::frame_rect(g, b, style::c(p.control_highlight));
        }
        olo_kit::icons::paint(g, Bounds { origin: point(b.left() + px(8.0), b.center().y - px(8.0)), size: size(px(16.0), px(16.0)) }, icon);
        let said_w = style::text_width_app(&said, sized().detail(), &marks::plain()).min(f32::from(b.size.width) * 0.6);
        let end = b.right() - px(8.0);
        style::label_fit(g, end - px(said_w), b.center().y, style::Align::Left, said.clone(), sized().detail(), marks::plain(), style::secondary_text(&p), px(said_w));
        style::label_fit(
            g,
            b.left() + px(30.0),
            b.center().y,
            style::Align::Left,
            name.clone(),
            sized().plain(),
            marks::plain(),
            style::c(p.document_text),
            end - px(said_w + 10.0) - b.left() - px(30.0),
        );
    })
    .look((&label, part))
    .focusable()
    .agent("Button", label, None)
    .on_click(cx.msg_with(move |_: &ClickEvent| Say::Command(format!("{}:{id}", if running { "stop-file" } else { "open-file" }))))
    .into_element()
}

/// The comment field, always at the foot.
fn writer(v: &mut Main, wide: f32, high: f32, cx: &mut Cx<Main>) -> Element {
    let Some((project, _)) = talk(v).filter(|t| may_comment(v, &t.0)) else { return div().into_element() };
    let limits = v.shown().limits_of(&project).clone();
    let c = v.card.as_ref().expect("a card is open");
    let room = wide - 2.0 * INSET - TEXT;
    let text = c.comment.read(cx).text().to_owned();
    let line = f32::from(TextField::line_height_for(cx.scale_factor(), sized().plain()));
    let rows = (c.comment.read(cx).rows_at(px(room)) as f32).clamp(1.0, if high < 320.0 { 2.0 } else { 5.0 });
    let field_h = (rows * line + 8.0).max(m::CONTROL_HEIGHT);
    let clip = tool("attach", w("Attach a File…"), Mark::Clip, does(cx, "attach")).enabled(limits.uploads);
    let mut col = div().relative().w_full().flex_shrink_0().px(px(INSET)).py(px(12.0)).flex().flex_col().gap(px(m::TIGHT));
    // (Beside the field too: letters that are typed next would be commands.)
    col = col.on_mouse_down(
        MouseButton::Left,
        cx.listener(|v: &mut Main, _: &MouseDownEvent, cx| {
            if let Some(c) = &v.card {
                c.comment.focus(cx);
                cx.stop_propagation();
            }
        }),
    );
    // (Names are taken before the field hears of the keys.)
    col = col.capture_key_down(cx.listener(|v: &mut Main, e: &KeyDownEvent, cx| {
        let Some(c) = v.card.as_mut().filter(|c| c.comment.is_focused(cx)) else { return };
        let Some(n) = &mut c.names else { return };
        match (e.keystroke.key.as_str(), with_command(&e.keystroke.modifiers)) {
            ("escape", _) => c.names = None,
            (k, false) => match n.key(k) {
                Some(Some(i)) => name(v, i, cx),
                Some(None) => {}
                None => return,
            },
            _ => return,
        }
        cx.stop_propagation();
        cx.invalidate();
    }));
    col = col.child(
        canvas(|g, b| {
            let p = theme::palette();
            style::hline(g, b.left(), b.right(), b.top(), marks::rule(&p));
        })
        .paint_key(2)
        .absolute()
        .inset_0(),
    );
    if let Some(a) = &c.along {
        let said = format!("{}, {}", a.name, words::size(a.size));
        col = col.child(div().flex().flex_row().items_center().gap(px(m::TIGHT)).child(div().flex_1().min_w_0().child(StringView::new(said).size(sized().plain()).cut(true))).child(tool(
            "detach",
            w("Leave the File Out"),
            Mark::Cross,
            does(cx, "detach"),
        )));
    }
    // (What is longer than five lines scrolls.)
    let around = (field_h - rows * line) / 2.0;
    let writing = ScrollView::new(&c.writing).border(false).auto_hide(true).margin(around, around).child(&c.comment);
    // (Beside the last line, whatever its size.)
    let up = (((line + 8.0).max(m::CONTROL_HEIGHT) - 24.0) / 2.0).floor();
    let clip = div().ml(px(-2.0)).mb(px(up)).flex_shrink_0().child(clip);
    col = col.child(div().flex().flex_row().items_end().gap(px(m::TIGHT)).child(clip).child(div().flex_1().min_w_0().h(px(field_h)).child(writing)));
    if let Some(n) = &c.names {
        col = col.child(div().ml(px(TEXT)).child(n.view(room, cx.listener(|v: &mut Main, i: &usize, cx| name(v, *i, cx)))));
    }
    if !text.trim().is_empty() || c.along.is_some() {
        let mut row = div().flex().flex_row().items_center().gap(px(m::SPACING));
        if let Some(who) = tells(v, &text) {
            let said = if who.is_empty() { w("Nobody").to_string() } else { who.iter().filter_map(|p| v.shown().person(p)).map(|p| p.name).collect::<Vec<_>>().join(", ") };
            row = row
                .child(div().ml(px(TEXT)).flex_shrink_0().child(Button::new(w("Notify…")).id("notify").small().on_click(does_here(cx, "notify"))))
                .child(div().flex_1().min_w_0().child(StringView::new(said).small(true).dim(true).cut(true)));
        } else {
            row = row.child(div().flex_1());
        }
        let (said, over) = count_of(text.trim().chars().count(), edit::COMMENT, &theme::palette());
        // (While a comment is being changed, ⌘Return keeps that one.)
        let add = if c.changing.is_some() {
            Button::new(w("Add Comment")).id("send-comment").small().enabled(!over).on_click(does(cx, "send-comment")).into_any_element()
        } else {
            filled("send-comment", w("Add Comment"), Size::Small, 0.0, does(cx, "send-comment")).enabled(!over).tip(w("⌘Return")).into_any_element()
        };
        col = col.child(row.children(said.map(|s| div().flex_shrink_0().child(s))).child(add));
    }
    col.into_element()
}

/// The column of the fields' names, as wide as the widest in this language.
pub fn names(z: Sizes) -> f32 {
    z.wide(crate::panel::labels(NAMES, &[w("Assignee"), w("Location"), w("Project"), w("Date"), w("Deadline"), w("Duration"), w("Priority"), w("Labels"), w("Reminders")]))
}

fn fields_wide() -> f32 {
    let z = sized();
    z.wide(FIELDS) + names(z) - z.wide(NAMES)
}

/// What stands before a field's value: all the values begin in one column.
#[derive(Debug, Clone, PartialEq)]
pub enum Before {
    Nothing,
    Mark(Mark),
    /// A project's picture or dot, in its colour.
    Project(Option<String>, String),
    /// A label's colour.
    Label(String),
    /// 1 to 4.
    Priority(u8),
    Person(String),
}

/// One line of a field's value.
#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    said: String,
    before: Before,
    ink: Option<olo_kit::Hsla>,
}

impl Value {
    pub fn new(before: Before, said: impl Into<String>) -> Value {
        Value { said: said.into(), before, ink: None }
    }

    pub fn ink(self, ink: impl Into<Option<olo_kit::Hsla>>) -> Value {
        Value { ink: ink.into(), ..self }
    }

    /// The line under it: a section, or the words of a repeat.
    pub fn under(said: impl Into<String>, p: &olo_theme::Palette) -> Value {
        Value::new(Before::Nothing, said).ink(style::secondary_text(p))
    }

    pub fn project(world: &tickbox_core::World, id: &Id) -> Option<Value> {
        let (name, color) = marks::project_of(world, id)?;
        let icon = world.projects.get(id).and_then(|p| p.icon.clone()).filter(|i| crate::signs::known(i));
        Some(Value::new(Before::Project(icon, color), name))
    }

    pub fn labels(world: &tickbox_core::World, all: &[String]) -> Vec<Value> {
        all.iter().map(|l| Value::new(Before::Label(world.label(l).map_or_else(|| "charcoal".into(), |l| l.color.clone())), l.clone())).collect()
    }

    pub fn priority(p: u8, pal: &olo_theme::Palette) -> Value {
        Value::new(Before::Priority(p), words::priority(p).to_string()).ink((p == 4).then(|| style::secondary_text(pal)))
    }

    pub fn due(d: &tickbox_core::model::Due, now: &jiff::Zoned, p: &olo_theme::Palette) -> Vec<Value> {
        let ink = d.at.as_ref().map(|a| marks::near_ink(nearness(a, now), p));
        let mut rows = vec![Value::new(Before::Mark(if d.recurring { Mark::Repeat } else { Mark::Date }), words::due(d, now)).ink(ink)];
        if d.recurring && !d.string.is_empty() {
            rows.push(Value::under(d.string.clone(), p));
        }
        rows
    }
}

/// From a value's sign to its words.
pub const SIGN: f32 = 19.0;

/// A field: its name, and its value, which opens what changes it. An empty
/// one shows a plus, or why it can't be filled. It is as large as `z` says:
/// Quick Add, a small window of its own, keeps the usual size.
pub fn field(z: Sizes, name: SharedString, value: Vec<Value>, wide: f32, enabled: bool, why: Option<SharedString>, on_click: impl Fn(&ClickEvent, &mut olo_kit::WindowCx) + 'static) -> Element {
    let names = names(z);
    let empty = value.is_empty();
    let said = if empty { why.clone().unwrap_or_else(|| if enabled { w("Add…") } else { w("None") }).to_string() } else { value.iter().map(|v| v.said.clone()).collect::<Vec<_>>().join(", ") };
    let rows = value.len().max(1);
    let (line, under) = (z.field(), z.grown(20.0, 1.5));
    let high = line + under * (rows as f32 - 1.0);
    let (label, word) = (name.clone(), said.clone());
    let key = style::key((&name, &said, format!("{value:?}"), crate::faces::turn()));
    control(SharedString::from(format!("field-{name}")), wide, high, move |g, b, s| {
        let p = theme::palette();
        let b = style::snap(g, b);
        let mut ground = p.panel_background;
        if s.hovered && s.enabled {
            ground = style::hovered_ground(&p, ground);
            let r = Bounds { origin: point(b.left() - px(6.0), b.top()), size: size(b.size.width + px(12.0), b.size.height) };
            g.paint_quad(olo_kit::fill(style::snap(g, r), style::c(ground)).corner_radii(px(m::CARD_RADIUS)));
        }
        let first = b.top() + px(line / 2.0);
        let quiet = style::secondary_text(&p);
        style::label_fit(g, b.left(), first, style::Align::Left, label.clone(), z.plain(), marks::plain(), quiet, px(names - 8.0));
        let from = b.left() + px(names);
        let x = from + px(SIGN);
        if empty {
            if s.enabled {
                marks::mark(g, Mark::Plus, from, first, quiet);
            }
            if s.hovered || s.focused || !s.enabled {
                style::label_fit(g, if s.enabled { x } else { from }, first, style::Align::Left, word.clone(), z.plain(), marks::plain(), quiet, b.right() - x);
            }
        }
        for (n, v) in value.iter().enumerate() {
            let cy = first + px(under * n as f32);
            let ink = v.ink.unwrap_or(style::c(p.panel_text));
            match &v.before {
                Before::Nothing => {}
                Before::Mark(k) => marks::mark(g, *k, from, cy, if v.ink.is_some() { ink } else { quiet }),
                Before::Project(icon, color) => {
                    let c = marks::colour(color, ground);
                    match icon {
                        Some(i) => _ = crate::signs::paint(g, style::snap_centred(g, point(from + px(5.5), cy), 14.0, 14.0), i, style::c(c), ground),
                        None => marks::disc(g, point(from + px(5.5), cy), 9.0, style::c(c)),
                    }
                }
                Before::Label(c) => marks::tag(g, from, cy, 12.0, marks::colour(c, ground), ground),
                Before::Priority(4) => marks::mark(g, Mark::NoFlag, from, cy, quiet),
                Before::Priority(n) => marks::mark(g, Mark::Flag, from, cy, style::c(marks::priority(*n, ground, &p))),
                Before::Person(name) => marks::person(g, point(from + px(6.0), cy), 16.0, name, name, ground),
            }
            style::label_fit(g, x, cy, style::Align::Left, v.said.clone(), z.plain(), marks::plain(), ink, b.right() - x);
        }
        if s.focused {
            let y = b.bottom() - px(3.0);
            style::hline(g, from, b.right(), y, style::c(p.control_highlight));
        }
    })
    .look(key)
    .focusable()
    .enabled(enabled)
    .unfaded()
    .agent_value("Button", name, said)
    .on_click(on_click)
    .into_element()
}

fn fields(v: &Main, t: &Arc<Task>, wide: f32, cx: &mut Cx<Main>) -> Element {
    let p = theme::palette();
    let w_ = v.shown();
    let may = may(v, &t.id);
    let limits = w_.limits_of(&t.project);
    let red = style::c(p.hue_text(olo_theme::Hue::Red));
    let lacks = |has: bool| (!has).then(|| w("Not in your plan"));
    let mut col = div().w_full().flex().flex_col();
    let places = v.card.as_ref().map(|c| c.at.clone()).unwrap_or_default();
    let seen = |about: About, field: Element| panel::seen(places[about as usize].clone(), field);
    let section = t.section.as_ref().and_then(|s| w_.sections.get(s)).map(|s| Value::under(s.name.clone(), &p));
    let place = Value::project(w_, &t.project).into_iter().chain(section).collect();
    col = col.child(seen(About::Project, field(sized(), w("Project"), place, wide, may, None, does_here(cx, "move"))));
    if w_.projects.get(&t.project).is_some_and(|p| p.assigns()) {
        let who = t.responsible.as_ref().map(|r| marks::whose(w_, t).or_else(|| w_.person(r).map(|p| p.name)).unwrap_or_else(|| w("Someone").into()));
        let who = who.map(|n| Value::new(Before::Person(n.clone()), n)).into_iter().collect();
        col = col.child(seen(About::Person, field(sized(), w("Assignee"), who, wide, may, None, does_here(cx, "assign"))));
    }
    let date = t.due.as_ref().map(|d| Value::due(d, &v.now, &p)).unwrap_or_default();
    col = col.child(seen(About::Date, field(sized(), w("Date"), date, wide, may, None, does_here(cx, "date"))));
    let deadline = t.deadline.map(|d| Value::new(Before::Mark(Mark::Deadline), words::day(d, v.now.date())).ink((d < v.now.date()).then_some(red)));
    let press = does_here(cx, "deadline");
    col = col.child(seen(About::Deadline, field(sized(), w("Deadline"), deadline.into_iter().collect(), wide, may && limits.deadlines, lacks(limits.deadlines), press)));
    let lasts = t.duration.filter(|d| !d.days).map(|d| d.amount);
    let long = t.duration.map(|d| Value::new(Before::Mark(Mark::Clock), words::duration(d)));
    col = col.child(field(
        sized(),
        w("Duration"),
        long.into_iter().collect(),
        wide,
        may && limits.durations,
        lacks(limits.durations),
        cx.listener(move |_: &mut Main, _: &ClickEvent, cx| durations(lasts, cx.listener_bounds(), cx)),
    ));
    col = col.child(field(
        sized(),
        w("Priority"),
        vec![Value::priority(t.p(), &p)],
        wide,
        may,
        None,
        cx.listener(|v: &mut Main, _: &ClickEvent, cx| {
            let at = cx.listener_bounds();
            v.priorities(at, cx);
        }),
    ));
    col = col.child(seen(About::Labels, field(sized(), w("Labels"), Value::labels(w_, &t.labels), wide, may, None, does_here(cx, "labels"))));
    let (spots, bells): (Vec<_>, Vec<_>) = w_.reminders_of(&t.id).into_iter().partition(|r| matches!(r.when, Remind::Place(_)));
    let rows = |all: &[Arc<Reminder>], k: Mark| all.iter().map(|r| Value::new(Before::Mark(k), words::remind(&r.when, &v.now))).collect::<Vec<_>>();
    col = col.child(seen(About::Reminders, field(sized(), w("Reminders"), rows(&bells, Mark::Bell), wide, may, None, does_here(cx, "reminders"))));
    if limits.places > 0 || !spots.is_empty() {
        col = col.child(field(sized(), w("Location"), rows(&spots, Mark::Pin), wide, may, None, does(cx, "location")));
    }
    col.into_element()
}

/// The durations people use, and a way to any other.
fn durations(now: Option<i64>, at: Bounds<Pixels>, cx: &mut Cx<Main>) {
    let mut menu = Menu::new(w("Duration"));
    for n in [15, 30, 45, 60, 120] {
        menu = menu.item(words::minutes(n), format!("duration:{n}")).checked(now == Some(n));
    }
    menu = menu.item(w("Other…"), "date").separator().item(w("No Duration"), "duration:0");
    crate::view::under(menu, at, cx);
}
