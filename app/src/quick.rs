//! Quick Add: a line that is read as it is typed, and under it the fields
//! its words set. What the line in the list shares with it is here too:
//! how a task is made of a line, and the names a sign offers.

use std::{ops::Range, rc::Rc, sync::Arc};

use jiff::Zoned;
use olo_kit::{
    Bounds, Child, ClickEvent, Cx, Element, InteractiveElement as _, IntoElement as _, KeyDownEvent, Messenger, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, ScrollHandle,
    SharedString, Styled as _, View, WindowCx, WindowHandle, div, metrics as m, open_window, point, px, size, style, theme,
    widgets::{ScrollView, StringView, TextField, TextFieldEvent, control, open_alert, text_field},
};
use olo_sync::Mutex;
use serde::{Deserialize, Serialize};
use tickbox_core::{
    Book, Id, World,
    edit::{self, New, Step, To},
    model::{Person, Project, Remind},
    places::nearness,
    quick::{self, Kind, Mark, Meant, Quick, Typed},
    when::{Context, fold},
};

use crate::{
    acts::{self, Act},
    card::{Before, SIGN, Value, field},
    hub::{Ear, Not, Told, hub, now},
    lit,
    marks::{self, Fact},
    panel::{self, Item, List, Sign},
    say,
    sizes::USUAL,
    words::{self, count, w},
};

const WIDE: f32 = 460.0;
const MOST: usize = 6;
/// The lines that the task and its description show before they scroll.
const LINES: usize = 6;

/// The task a line describes, over what its place gives it.
pub fn made(q: &Quick, into: &New, world: &World) -> New {
    let mut n = into.clone();
    n.title = q.title.clone();
    // (Two ways to say it, and what was typed in one never hides the other.)
    if !q.description.is_empty() {
        n.description = if n.description.trim().is_empty() { q.description.clone() } else { format!("{}\n{}", n.description.trim_end(), q.description) };
    }
    n.due = if q.undated { None } else { q.due.clone().or(n.due) };
    n.deadline = q.deadline.or(n.deadline);
    n.minutes = q.minutes.or(n.minutes);
    n.priority = q.priority.unwrap_or(n.priority.max(1));
    if let Some(p) = &q.project
        && n.project.as_ref() != Some(p)
    {
        (n.project, n.section, n.parent, n.before, n.after) = (Some(p.clone()), None, None, None, None);
    }
    if let Some(s) = &q.section {
        if n.section.as_ref() != Some(s) {
            (n.parent, n.before, n.after) = (None, None, None);
        }
        n.section = Some(s.clone());
        n.project = world.sections.get(s).map(|s| s.project.clone()).or(n.project);
    }
    for l in &q.labels {
        if !n.labels.contains(l) {
            n.labels.push(l.clone());
        }
    }
    for r in &q.reminders {
        if !n.reminders.contains(r) {
            n.reminders.push(r.clone());
        }
    }
    n.who = q.who.clone().or(n.who);
    // (Nobody can be given a task of a project they aren't in.)
    if let Some(who) = &n.who
        && !n.project.as_ref().is_some_and(|p| world.projects.get(p).is_some_and(|p| p.assigns()) && world.assignable(p).iter().any(|x| x.id == *who))
    {
        n.who = None;
    }
    n
}

/// What the line in the list has read, for its second line.
pub fn facts(q: &Quick, world: &World, now: &Zoned) -> Vec<Fact> {
    let mut out = Vec::new();
    if let Some(d) = &q.due {
        let mut said = words::due(d, now);
        if let Some(m) = q.minutes {
            said = format!("{said} ({})", words::minutes(m));
        }
        out.push(Fact::Date { said, repeats: d.recurring, at: d.at.as_ref().map(|a| nearness(a, now)) });
    } else if q.undated {
        out.push(Fact::Date { said: w("No date").to_string(), repeats: false, at: None });
    }
    if q.due.is_none() {
        out.extend(q.minutes.map(|m| Fact::Long(words::minutes(m))));
    }
    if let Some(d) = q.deadline {
        out.push(Fact::Deadline { said: words::day(d, now.date()), late: d < now.date() });
    }
    if !q.reminders.is_empty() {
        out.push(Fact::Reminder);
    }
    if let Some(mut home) = q.project.as_ref().and_then(|p| marks::Home::of(world, p)) {
        let section = q.section.as_ref().and_then(|s| world.sections.get(s)).map(|s| format!(" / {}", s.name)).unwrap_or_default();
        home.name.push_str(&section);
        out.push(Fact::Project(home));
    } else if let Some(s) = q.section.as_ref().and_then(|s| world.sections.get(s)) {
        out.push(Fact::Note(s.name.clone()));
    }
    if let Some(p) = q.who.as_ref().and_then(|w| world.person(w)) {
        out.push(Fact::Note(say!("Assigned to {}", p.name)));
    }
    for l in &q.labels {
        out.push(Fact::Label(l.clone(), world.label(l).map_or_else(|| "charcoal".into(), |l| l.color.clone())));
    }
    if !q.description.is_empty() {
        out.push(Fact::Note(crate::markdown::plain(&q.description)));
    }
    out
}

/// One name on offer.
#[derive(Debug, Clone, PartialEq)]
struct Name {
    /// Which one it is: two projects can have one name. None for a label,
    /// which is its name.
    id: Option<Id>,
    name: String,
    sign: Sign,
    /// What tells it from another of the same name, dim at the right.
    more: String,
}

impl Name {
    fn new(id: Option<&Id>, name: &str, sign: Sign, more: &str) -> Name {
        Name { id: id.cloned(), name: name.to_owned(), sign, more: more.to_owned() }
    }

    fn person(p: &Person) -> Name {
        Name::new(Some(&p.id), &p.name, Sign::Person(p.name.clone()), &p.email)
    }
}

/// Only names that are there twice need more than the name.
fn told_apart(mut all: Vec<Name>) -> Vec<Name> {
    let twice: Vec<bool> = all.iter().map(|n| all.iter().filter(|o| fold(&o.name) == fold(&n.name)).count() > 1).collect();
    for (n, _) in all.iter_mut().zip(twice).filter(|(_, twice)| !twice) {
        n.more.clear();
    }
    all
}

/// The names that go with a sign being typed.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggest {
    span: Range<usize>,
    sign: char,
    items: Vec<Name>,
    at: usize,
}

pub fn suggest(line: &str, cursor: usize, world: &World, into: Option<&str>, q: &Quick) -> Option<Suggest> {
    // (A sign in the description is only a sign.)
    if q.marks.iter().any(|m| m.kind == Kind::Description && m.span.start < cursor) {
        return None;
    }
    let asked = quick::asking(line, cursor)?;
    let sought = fold(&asked.so_far);
    let (sign, all): (char, Vec<Name>) = match asked.kind {
        Kind::Project => {
            let over = |p: &Project| p.parent.as_ref().and_then(|q| world.projects.get(q)).map(|q| q.name.clone());
            let all = crate::pick::places(world, false, &|_| true).into_iter().filter_map(|i| {
                let p = world.projects.get(i.key.strip_prefix("project:")?)?;
                Some(Name::new(Some(&p.id), &p.name, i.sign, &over(p).unwrap_or(i.more)))
            });
            ('#', all.collect())
        }
        Kind::Section => {
            let p = q.project.as_deref().or(into).or(world.inbox().map(|i| &**i))?;
            ('/', world.sections_of(p).iter().map(|s| Name::new(Some(&s.id), &s.name, Sign::None, "")).collect())
        }
        Kind::Person => {
            let p = q.project.as_deref().or(into).filter(|p| world.projects.get(*p).is_some_and(|p| p.assigns()))?;
            ('+', world.assignable(p).iter().map(Name::person).collect())
        }
        _ => ('@', world.labels_in_order().iter().map(|l| Name::new(None, &l.name, Sign::Label(l.color.clone()), "")).collect()),
    };
    let begins = |n: &&Name| fold(&n.name).starts_with(&sought);
    let mut items: Vec<_> = all.iter().filter(begins).chain(all.iter().filter(|n| !sought.is_empty() && !begins(n) && fold(&n.name).contains(&sought))).cloned().collect();
    items.truncate(MOST);
    // (A name typed in full needs no list, unless a longer one begins
    // with it.)
    if items.is_empty() || items.len() == 1 && fold(&items[0].name) == sought {
        return None;
    }
    Some(Suggest { span: asked.span, sign, items: told_apart(items), at: 0 })
}

/// The people an "@" in a comment can mean.
pub fn mention(line: &str, cursor: usize, world: &World, project: &str) -> Option<Suggest> {
    let asked = quick::asking(line, cursor).filter(|a| a.kind == Kind::Label)?;
    let sought = fold(&asked.so_far);
    let items: Vec<Name> = world
        .assignable(project)
        .into_iter()
        .filter(|p| p.id != world.user.id && fold(&p.name).split_whitespace().chain([fold(&p.name).as_str()]).any(|n| n.starts_with(&sought)))
        .map(|p| Name::person(&p))
        .take(MOST)
        .collect();
    if items.is_empty() || items.len() == 1 && fold(&items[0].name) == sought { None } else { Some(Suggest { span: asked.span, sign: '@', items: told_apart(items), at: 0 }) }
}

impl Suggest {
    /// Up, Down, Tab and Return while the list is open. The name to put
    /// in, when one was taken.
    pub fn key(&mut self, key: &str) -> Option<Option<usize>> {
        match key {
            "up" => self.at = self.at.checked_sub(1).unwrap_or(self.items.len() - 1),
            "down" => self.at = (self.at + 1) % self.items.len(),
            "tab" | "enter" => return Some(Some(self.at)),
            _ => return None,
        }
        Some(None)
    }

    /// The line with this name in it, and where the cursor goes.
    pub fn take(&self, line: &str, i: usize) -> Option<(String, usize)> {
        let name = &self.items.get(i)?.name;
        let (before, after) = (line.get(..self.span.start)?, line.get(self.span.end..)?);
        let word = format!("{}{name} ", self.sign);
        let at = before.len() + word.len();
        Some((format!("{before}{word}{}", after.trim_start()), at))
    }

    pub fn high(&self) -> f32 {
        self.items.len() as f32 * 24.0 + 2.0
    }

    /// Where the list begins beside a line from `top` to `foot`: under it, or
    /// above it when there is no room. Lines show from `from` to `end`, and a
    /// line that is scrolled out of that has no list.
    pub fn beside(&self, (top, foot): (f32, f32), (from, end): (f32, f32)) -> Option<f32> {
        let y = if foot + self.high() <= end || top < self.high() { foot } else { top - self.high() };
        (foot > from && top < end).then_some(y)
    }

    /// The list, as wide as it is given.
    pub fn view(&self, wide: f32, on_pick: impl Fn(&usize, &mut WindowCx) + 'static) -> Element {
        let on_pick = Rc::new(on_pick);
        let mut col = div().w(px(wide)).flex().flex_col();
        for (i, Name { name, sign, more, .. }) in self.items.iter().enumerate() {
            let on = i == self.at;
            let (said, sign, beside, pick) = (name.clone(), sign.clone(), more.clone(), on_pick.clone());
            let row = control(SharedString::from(format!("name-{i}")), wide - 2.0, 24.0, move |g, b, s| {
                let p = theme::palette();
                let b = style::snap(g, b);
                let mut ground = p.document_background;
                if on {
                    ground = style::selection_ground(&p, ground, true);
                } else if s.hovered {
                    ground = style::hovered_ground(&p, ground);
                }
                style::fill_rect(g, b, style::c(ground));
                let ink = style::c(if on { style::selection_text(&p, p.document_text, true) } else { p.document_text });
                let mut x = b.left() + px(8.0);
                match &sign {
                    Sign::None => {}
                    sign => {
                        sign.paint(g, x - px(2.0), b.center().y, ground);
                        x += px(20.0);
                    }
                }
                let mut end = b.right() - px(8.0);
                if !beside.is_empty() {
                    let quiet = if on { ink } else { style::secondary_text(&p) };
                    let long = px(style::text_width_app(&beside, style::DETAIL_SIZE, &marks::plain()).min(f32::from(b.size.width) * 0.4));
                    style::label_fit(g, end - long, b.center().y, style::Align::Left, beside.clone(), style::DETAIL_SIZE, marks::plain(), quiet, long);
                    end -= long + px(8.0);
                }
                style::label_fit(g, x, b.center().y, style::Align::Left, said.clone(), style::PLAIN_SIZE, marks::plain(), ink, end - x);
            })
            .look((name, more, on))
            .agent_value("ListItem", name.clone(), more.clone())
            .on_click(move |_: &ClickEvent, cx| pick(&i, cx));
            col = col.child(row);
        }
        let rim = olo_kit::canvas(|g, b| {
            let p = theme::palette();
            style::frame_rect(g, style::snap(g, b), marks::line(&p));
        })
        .paint_key(3)
        .absolute()
        .inset_0();
        div().relative().w(px(wide)).p(px(1.0)).occlude().child(col).child(rim).into_element()
    }
}

/// Puts a name into a field, the cursor after it, and says which one it is.
pub fn put<V: View>(f: &Child<TextField>, s: &Suggest, i: usize, cx: &mut Cx<V>) -> Option<String> {
    let line = f.read(cx).text().to_owned();
    let (line, at) = s.take(&line, i)?;
    f.update(cx, |f, cx| {
        f.replace_all(&line, cx);
        f.set_selection(at..at, cx);
    });
    s.items[i].id.as_ref().map(|id| id.to_string())
}

/// A click on a word that was read makes it ordinary text. Of a
/// description only its sign does: the rest of it is text already, and a
/// click there is to change it.
pub fn toggled(text: &str, caret: Range<usize>, marks: &[Mark]) -> Option<String> {
    let m = marks.iter().find(|m| caret.is_empty() && m.span.start < caret.start && caret.start < m.span.end)?;
    if m.kind == Kind::Description {
        return (caret.start < m.span.start + quick::ABOUT.len()).then(|| quick::ABOUT.to_owned());
    }
    text.get(m.span.clone()).map(str::to_owned)
}

/// A title that is typed in: of the open task, in its row, or of a new
/// subtask. It is read as a new line is, and the words it had stay in it.
pub struct Title {
    pub field: Child<TextField>,
    typed: Typed,
    meant: Meant,
    pub read: Quick,
    pub names: Option<Suggest>,
    over: lit::Over,
    /// Where it stands with its names, before anything it is in scrolls.
    pub at: panel::Seen,
}

/// What is kept of one while the app becomes a newer one, or while the disk
/// takes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedTitle {
    typed: Typed,
    meant: Meant,
}

impl Title {
    /// `field` has the title as it is.
    pub fn new(field: Child<TextField>, title: &str) -> Title {
        Title { field, typed: Typed::new(title), meant: Meant::default(), read: Quick::default(), names: None, over: lit::Over::default(), at: panel::Seen::default() }
    }

    pub fn save(&self) -> SavedTitle {
        SavedTitle { typed: self.typed.clone(), meant: self.meant.clone() }
    }

    /// The field as it was in the app this one replaced.
    pub fn restore<V: View>(&mut self, text: String, saved: Option<SavedTitle>, cx: &mut Cx<V>) {
        if let Some(s) = saved {
            (self.typed, self.meant) = (s.typed, s.meant);
        }
        self.field.update(cx, |f, cx| f.set_text(text, cx));
    }

    /// Reads what the field has now. `project` is the task's.
    pub fn reread<V: View>(&mut self, world: &World, context: &Context, project: &str, cx: &mut Cx<V>) {
        let f = self.field.read(cx);
        let (caret, undone) = (f.selection().end, f.can_redo());
        self.typed.now(f.text(), caret, undone);
        self.read = quick::reread(&self.typed, world, context, Some(project), &self.meant);
        self.names = suggest(&self.typed.seen(), caret, world, Some(project), &self.read);
        let colors = self.over.colors(&self.read.marks);
        self.field.update(cx, |f, cx| f.set_colors(colors, cx));
    }

    /// What was in the field, which is free for the next one.
    pub fn hand_over<V: View>(&mut self, cx: &mut Cx<V>) -> (String, SavedTitle) {
        let was = (self.typed.line().to_owned(), self.save());
        (self.typed, self.meant) = (Typed::default(), Meant::default());
        self.field.update(cx, |f, cx| f.set_text("", cx));
        was
    }

    /// That stands in the field again, before what was typed since.
    pub fn put_back<V: View>(&mut self, line: String, was: SavedTitle, cx: &mut Cx<V>) {
        self.meant.plain.extend(was.meant.plain);
        self.meant.picked.extend(was.meant.picked);
        let line = crate::win::before(line, self.field.read(cx).text());
        self.field.update(cx, |f, cx| f.set_text(line, cx));
    }

    /// The title it makes.
    pub fn said(&self) -> String {
        if self.read.marks.is_empty() { lit::unbroken(self.typed.line()).trim().to_owned() } else { self.read.title.clone() }
    }

    /// Puts an offered name in the field. The field says that it changed.
    pub fn take<V: View>(&mut self, i: usize, cx: &mut Cx<V>) {
        if let Some(n) = self.names.take() {
            self.meant.picked.extend(put(&self.field, &n, i, cx));
            self.field.focus(cx);
        }
    }

    /// The word the cursor was put in is an ordinary one, if it was read.
    pub fn unread_word<V: View>(&mut self, cx: &mut Cx<V>) -> bool {
        let word = toggled(self.typed.line(), self.field.read(cx).selection(), &self.read.marks);
        self.meant.plain.extend(word.clone());
        word.is_some()
    }

    /// The field with the grounds of the words that were understood, to fill
    /// its box. `one` when it is a field of one line.
    pub fn view<V: View>(&self, font: (olo_kit::Font, f32), one: bool, cx: &Cx<V>) -> Element {
        let marked = lit::under(self.field.read(cx).text(), &self.read.marks, font, one.then_some(&self.over));
        div().relative().size_full().children(marked).child(&self.field).into_element()
    }
}

pub enum Msg {
    Told(Told),
    Made(Result<Step, Not>, Id, bool),
    Act(Act),
    Changed,
    Described,
    Entered,
}

pub struct Add {
    book: Arc<Book>,
    signed_in: bool,
    line: Child<TextField>,
    line_scroll: ScrollHandle,
    /// The description: what was typed here, and what the line says of it.
    about: Child<TextField>,
    about_scroll: ScrollHandle,
    read: Quick,
    /// What was set in a field, or is the window's own project.
    into: New,
    meant: Meant,
    names: Option<Suggest>,
    picker: Option<Box<dyn Fn()>>,
    /// The field that was pressed for the command that runs now.
    pressed_at: Option<Bounds<Pixels>>,
    /// The window that asked for it hears of the new task.
    from: Option<Messenger<crate::win::Msg>>,
    trouble: Option<String>,
    _ear: Ear,
}

static OPEN: Mutex<Option<WindowHandle<Add>>> = Mutex::new(None);

/// What Quick Add keeps while the app becomes a newer one.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Saved {
    text: String,
    #[serde(flatten)]
    meant: Meant,
    into: serde_json::Value,
}

pub fn open(cx: &Cx<crate::win::Main>, into: Option<Id>) {
    window(into, Some(cx.messenger()));
}

pub fn is_open() -> bool {
    OPEN.lock().unwrap().as_ref().is_some_and(WindowHandle::is_open)
}

/// One Quick Add at a time: the one that is open comes forward.
pub fn window(into: Option<Id>, from: Option<Messenger<crate::win::Msg>>) {
    show(New { priority: 1, project: into, ..New::default() }, Saved::default(), from);
}

/// Quick Add as it was in the app this one replaced.
pub fn restore(saved: Saved, from: Option<Messenger<crate::win::Msg>>) {
    show(New::restore(&saved.into), saved, from);
}

fn show(into: New, saved: Saved, from: Option<Messenger<crate::win::Msg>>) {
    panel::opens();
    let mut open = OPEN.lock().unwrap();
    if olo_kit::raise(open.as_ref()) {
        return;
    }
    *open = Some(open_window(panel::small(w("Quick Add"), WIDE), move |cx| Add::new(cx, into, saved, from)));
}

impl Add {
    fn new(cx: &mut Cx<Self>, into: New, saved: Saved, from: Option<Messenger<crate::win::Msg>>) -> Add {
        let line_scroll = ScrollHandle::new();
        let line = text_field(cx, |f| f.name(w("Task")).hint(w("Task, “fri 9:00”, #project, @label, p1")).multiline(true).scrolled_by(&line_scroll));
        cx.subscribe(&line, |_: &mut Add, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Changed => cx.send(Msg::Changed),
            TextFieldEvent::Entered => cx.send(Msg::Entered),
            _ => {}
        });
        let about_scroll = ScrollHandle::new();
        let about = text_field(cx, |f| f.name(w("Description")).hint(w("Description")).multiline(true).scrolled_by(&about_scroll));
        cx.subscribe(&about, |_: &mut Add, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Changed => cx.send(Msg::Described),
            TextFieldEvent::Entered => cx.send(Msg::Entered),
            _ => {}
        });
        line.focus(cx);
        let to = cx.messenger();
        let ear = hub().listen(move |t| _ = to.send(Msg::Told(t)));
        let mut v = Add {
            book: hub().book(),
            signed_in: !hub().loaded() || hub().account().is_some(),
            line,
            line_scroll,
            about,
            about_scroll,
            read: Quick::default(),
            into,
            meant: saved.meant,
            names: None,
            picker: None,
            pressed_at: None,
            from,
            trouble: None,
            _ear: ear,
        };
        if !saved.text.is_empty() {
            v.line.update(cx, |f, cx| {
                f.replace_all(&saved.text, cx);
                f.caret_to_end(cx);
            });
        }
        v.reread(cx);
        v
    }

    fn context(&self) -> Context {
        crate::words::reads(now(), &self.book.shown.user)
    }

    fn reread(&mut self, cx: &mut Cx<Self>) {
        let text = self.line.read(cx).text().to_owned();
        let cursor = self.line.read(cx).selection().end;
        let world = &self.book.shown;
        self.read = quick::read(&text, world, &self.context(), self.into.project.as_deref(), &self.meant);
        self.names = suggest(&text, cursor, world, self.into.project.as_deref(), &self.read);
        let said = self.task().description;
        if self.about.read(cx).text() != said {
            self.about.update(cx, |f, cx| f.set_text(said, cx));
        }
        self.trouble = None;
        cx.invalidate();
    }

    /// Something was typed in the description's field. What the line said
    /// of it is the field's from then on.
    fn described(&mut self, cx: &mut Cx<Self>) {
        let said = self.about.read(cx).text().to_owned();
        if said != self.task().description {
            self.into.description = said;
            self.unsay(&[Kind::Description], None, cx);
        }
    }

    fn task(&self) -> New {
        made(&self.read, &self.into, &self.book.shown)
    }

    fn may(&self) -> bool {
        self.signed_in && !hub().read_only()
    }

    fn enter(&mut self, open: bool, cx: &mut Cx<Self>) {
        self.reread(cx);
        let mut n = self.task();
        n.description.truncate(n.description.trim_end().len());
        if n.title.is_empty() || n.title.chars().count() > edit::TITLE || n.description.chars().count() > edit::DESCRIPTION || !self.may() {
            return;
        }
        let world = &self.book.shown;
        if let Some(why) = n.project.as_ref().or(world.inbox()).and_then(|p| acts::no_room_for_task(world, p)) {
            self.trouble = Some(why);
            cx.invalidate();
            return;
        }
        let (step, id) = edit::add(world, &n);
        let to = cx.messenger();
        hub().change(step, move |r| _ = to.send(Msg::Made(r, id, open)));
    }

    /// Takes the words of a kind out of the line: a field says it now.
    fn unsay(&mut self, kinds: &[Kind], only: Option<&str>, cx: &mut Cx<Self>) {
        let mut text = self.line.read(cx).text().to_owned();
        for k in self.read.marks.clone().iter().rev() {
            if kinds.contains(&k.kind) && only.is_none_or(|o| text.get(k.span.clone()).is_some_and(|w| w[1..].eq_ignore_ascii_case(o))) {
                text.replace_range(k.span.clone(), "");
            }
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.line.update(cx, |f, cx| {
            f.replace_all(&text, cx);
            f.caret_to_end(cx);
        });
        self.reread(cx);
    }

    fn act(&mut self, act: Act, cx: &mut Cx<Self>) {
        let n = self.task();
        match act {
            Act::Due(d) => {
                self.unsay(&[Kind::Date], None, cx);
                self.into.due = d;
            }
            Act::Day(day) => {
                let t = tickbox_core::model::Task { due: n.due, ..Default::default() };
                self.unsay(&[Kind::Date], None, cx);
                self.into.due = Some(acts::on_day(&t, day, &now()));
            }
            Act::Deadline(d) => {
                self.unsay(&[Kind::Deadline], None, cx);
                self.into.deadline = d;
            }
            Act::Duration(m) => {
                self.unsay(&[Kind::Duration], None, cx);
                self.into.minutes = m;
            }
            Act::Priority(p) => {
                self.unsay(&[Kind::Priority], None, cx);
                self.into.priority = 5 - p.clamp(1, 4);
            }
            Act::Move(to) => {
                self.unsay(&[Kind::Project, Kind::Section], None, cx);
                (self.into.project, self.into.section) = match to {
                    To::Section(s) => (self.book.shown.sections.get(&s).map(|s| s.project.clone()), Some(s)),
                    To::Project(p) => (Some(p), None),
                    To::Under(_) => return,
                };
            }
            Act::Label(l, true) => {
                if !n.labels.contains(&l) {
                    self.into.labels.push(l);
                }
            }
            Act::Label(l, false) => {
                self.unsay(&[Kind::Label], Some(&l), cx);
                self.into.labels.retain(|x| *x != l);
            }
            Act::Assign(who) => {
                self.unsay(&[Kind::Person], None, cx);
                self.into.who = who;
            }
            Act::Remind(_) | Act::DropReminder(_) => {
                // (Those the line says are the field's from now on.)
                let mut all = n.reminders;
                match act {
                    Act::Remind(r) if !all.contains(&r) => all.push(r),
                    Act::DropReminder(at) => {
                        if let Some(i) = at.parse().ok().filter(|i: &usize| *i < all.len()) {
                            all.remove(i);
                        }
                    }
                    _ => {}
                }
                self.unsay(&[Kind::Reminder], None, cx);
                self.into.reminders = all;
            }
            _ => {}
        }
        self.reread(cx);
    }

    /// Leaving asks only when there is more to lose than a title.
    fn leave(&mut self, cx: &mut Cx<Self>) {
        let n = self.task();
        let more = !n.description.trim().is_empty() || !n.title.is_empty() && (!self.read.marks.is_empty() || self.into.due.is_some() || !self.into.labels.is_empty() || self.into.deadline.is_some());
        if !more {
            cx.close_window();
            return;
        }
        open_alert(cx, &w("Quick Add"), "warning", &w("Leave without adding this task?"), &[&w("Cancel"), &w("Leave")], |c, cx| {
            if *c == Some(1) {
                cx.close_window();
            }
        });
    }

    fn menu(&mut self, menu: olo_kit::Menu, cx: &mut Cx<Self>) {
        let (at, view) = (cx.listener_bounds(), cx.view_ref());
        olo_kit::menu::popup(cx, menu, at, olo_kit::Corner::BottomLeft, move |cmd, cx| {
            let cmd = cmd.to_owned();
            view.update(cx, move |v: &mut Add, cx| _ = v.command(&cmd, cx));
        });
    }

    fn fields(&mut self, cx: &mut Cx<Self>) -> Vec<Element> {
        let p = theme::palette();
        let (n, z) = (self.task(), now());
        let world = self.book.shown.clone();
        let wide = WIDE - 2.0 * m::WINDOW_INSET;
        let mut out = Vec::new();
        macro_rules! does {
            ($command:literal, $cx:expr) => {
                $cx.listener(move |v: &mut Add, _: &ClickEvent, cx| {
                    v.pressed_at = Some(cx.listener_bounds());
                    _ = v.command($command, cx);
                    v.pressed_at = None;
                })
            };
        }
        // (Date, project, priority and labels are always there: the window
        // stays as it is while the line is typed, and shows what can be
        // said. The others come when they are named.)
        out.push(field(USUAL, w("Date"), n.due.as_ref().map(|d| Value::due(d, &z, &p)).unwrap_or_default(), wide, true, None, does!("date", cx)));
        if let Some(d) = n.deadline {
            out.push(field(USUAL, w("Deadline"), vec![Value::new(Before::Mark(marks::Mark::Deadline), words::day(d, z.date()))], wide, true, None, does!("deadline", cx)));
        }
        if let Some(d) = n.minutes {
            out.push(field(USUAL, w("Duration"), vec![Value::new(Before::Mark(marks::Mark::Clock), words::minutes(d))], wide, true, None, does!("durations", cx)));
        }
        let project = n.project.as_ref().or(world.inbox()).and_then(|id| Value::project(&world, id));
        let section = n.section.as_ref().and_then(|s| world.sections.get(s)).map(|s| Value::under(s.name.clone(), &p));
        out.push(field(USUAL, w("Project"), project.into_iter().chain(section).collect(), wide, true, None, does!("move", cx)));
        if let Some(who) = n.who.as_ref().and_then(|w| world.person(w)) {
            out.push(field(USUAL, w("Assignee"), vec![Value::new(Before::Person(who.name.clone()), who.name)], wide, true, None, does!("assign", cx)));
        }
        let priority = (n.priority > 1).then(|| Value::priority(5 - n.priority, &p));
        out.push(field(USUAL, w("Priority"), priority.into_iter().collect(), wide, true, None, does!("priorities", cx)));
        out.push(field(USUAL, w("Labels"), Value::labels(&world, &n.labels), wide, true, None, does!("labels", cx)));
        if !n.reminders.is_empty() {
            let rows = n.reminders.iter().map(|r| Value::new(Before::Mark(marks::Mark::Bell), words::remind(r, &z))).collect();
            out.push(field(USUAL, w("Reminders"), rows, wide, true, None, does!("reminders", cx)));
        }
        // (What else a task can have, one click away: nobody has to know the
        // words for it.)
        let shared = n.project.as_ref().and_then(|p| world.projects.get(p)).is_some_and(|p| p.assigns());
        let mut more = Vec::new();
        if n.deadline.is_none() && world.limits.deadlines {
            more.push(adds(w("Deadline"), does!("deadline", cx)));
        }
        if n.reminders.is_empty() && (world.limits.reminders || world.limits.reminders_at_due) {
            more.push(adds(w("Reminder"), does!("reminders", cx)));
        }
        if n.minutes.is_none() && world.limits.durations {
            more.push(adds(w("Duration"), does!("durations", cx)));
        }
        if n.who.is_none() && shared {
            more.push(adds(w("Assignee"), does!("assign", cx)));
        }
        if !more.is_empty() {
            out.push(div().w(px(wide)).pl(px(crate::card::names(USUAL))).flex().flex_row().flex_wrap().gap_x(px(14.0)).children(more).into_element());
        }
        out
    }
}

/// A field of Quick Add: a line high, and higher with its text until it has
/// `LINES`. Then it scrolls.
fn grown(f: &Child<TextField>, scroll: &ScrollHandle, under: Option<Element>, wide: f32, which: fn(&Add) -> &Child<TextField>, cx: &mut Cx<Add>) -> Element {
    let (scale, p) = (cx.scale_factor(), theme::palette());
    let line = f32::from(TextField::line_height_for(scale, style::PLAIN_SIZE));
    let rows = f.read(cx).rows_at(px(wide - 2.0 * m::TEXT_INSET)).clamp(1, LINES) as f32;
    // (The frame is part of the room round the text.)
    let frame = style::line_pixels(scale) * 2.0 / scale;
    let room = ((m::CONTROL_HEIGHT - line) / 2.0 * scale).round() / scale;
    div()
        .h(px(rows * line + 2.0 * room))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v: &mut Add, _: &MouseDownEvent, cx| which(v).focus(cx)))
        // (Its frame shows the keyboard.)
        .on_focus_changed(cx.listener(|_: &mut Add, _: &bool, cx| cx.invalidate()))
        .child(
            ScrollView::new(scroll)
                .auto_hide(true)
                .focused(f.is_focused(cx))
                .background(p.document_background)
                .margin(room - frame, room - frame)
                .child(div().px(px(m::TEXT_INSET - frame)).child(div().relative().children(under).child(f))),
        )
}

/// A plus and what it adds, in line with the plus of an empty field.
fn adds(name: SharedString, on_click: impl Fn(&ClickEvent, &mut WindowCx) + 'static) -> Element {
    let said = name.clone();
    let wide = SIGN + style::text_width_app(&name, style::PLAIN_SIZE, &marks::plain()).ceil();
    control(SharedString::from(format!("add-{name}")), wide, USUAL.field(), move |g, b, s| {
        let p = theme::palette();
        let b = style::snap(g, b);
        if s.hovered {
            let r = Bounds { origin: point(b.left() - px(6.0), b.top()), size: size(b.size.width + px(12.0), b.size.height) };
            g.paint_quad(olo_kit::fill(style::snap(g, r), style::c(style::hovered_ground(&p, p.panel_background))).corner_radii(px(m::CARD_RADIUS)));
        }
        let quiet = style::secondary_text(&p);
        marks::mark(g, marks::Mark::Plus, b.left(), b.center().y, quiet);
        let at = style::label(g, b.left() + px(SIGN), b.center().y, style::Align::Left, said.clone(), style::PLAIN_SIZE, marks::plain(), quiet);
        if s.focused {
            style::hline(g, at.left(), at.right(), b.bottom() - px(3.0), style::c(p.control_highlight));
        }
    })
    .focusable()
    .agent_value("Button", name, w("Add…"))
    .on_click(on_click)
    .into_element()
}

impl View for Add {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Told(Told::Book(b)) => {
                self.book = b;
                self.reread(cx);
            }
            Msg::Told(Told::Account(a)) => self.signed_in = a.is_some(),
            Msg::Told(Told::Face | Told::Settings | Told::News) => {}
            Msg::Told(Told::Sync(..)) => {}
            Msg::Changed => {
                lit::keep_unbroken(&self.line, cx);
                self.reread(cx);
            }
            Msg::Described => self.described(cx),
            Msg::Entered => self.enter(false, cx),
            Msg::Act(a) => self.act(a, cx),
            Msg::Made(Ok(_), id, open) => {
                match &self.from {
                    Some(to) if open => _ = to.send(crate::win::Msg::Open(id)),
                    Some(to) => _ = to.send(crate::win::Msg::Command(format!("added:{id}"))),
                    None if open => crate::win::window(&id, self.read.title.clone()),
                    None => {}
                }
                cx.close_window();
            }
            Msg::Made(Err(why), ..) => self.trouble = crate::win::why_not(&why),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        let (name, rest) = command.split_once(':').unwrap_or((command, ""));
        let n = self.task();
        let to = cx.messenger();
        match name {
            "add" => {
                if !rest.is_empty() {
                    let rest = rest.to_owned();
                    self.line.update(cx, |f, cx| f.set_text(rest, cx));
                }
                self.enter(false, cx);
            }
            "add-open" => self.enter(true, cx),
            "type" => {
                let rest = rest.to_owned();
                self.line.update(cx, |f, cx| f.set_text(rest, cx));
                self.reread(cx);
            }
            "close" => self.leave(cx),
            "date" | "deadline" => {
                let what = if name == "date" { crate::date::What::Date } else { crate::date::What::Deadline };
                let t = tickbox_core::model::Task { due: n.due, deadline: n.deadline, duration: n.minutes.map(tickbox_core::model::Duration::minutes), ..Default::default() };
                let ask = crate::date::Ask::new(what, &[&t], &self.book.shown, self.context());
                crate::date::show(&mut self.picker, ask, self.pressed_at, cx, move |a| _ = to.send(Msg::Act(a)));
            }
            "move" => {
                let items = crate::pick::places(&self.book.shown, true, &|_| true);
                panel::pick(&mut self.picker, w("Project"), 300.0, List { items, ..crate::pick::all_places() }, self.pressed_at, cx, move |key, _| {
                    if let Some(t) = crate::pick::target(key) {
                        to.send(Msg::Act(Act::Move(t)));
                    }
                });
            }
            "assign" => {
                let Some(p) = n.project.clone() else { return false };
                let items = crate::pick::people(&self.book.shown, &p, n.who.as_ref());
                panel::pick(&mut self.picker, w("Assign To"), 280.0, crate::pick::people_list(items), self.pressed_at, cx, move |key, _| {
                    to.send(Msg::Act(Act::Assign((!key.is_empty()).then(|| key.into()))));
                });
            }
            "labels" => {
                let items: Vec<Item> = crate::pick::label_items(&self.book.shown, &|l| n.labels.iter().any(|x| x == l));
                panel::pick(&mut self.picker, w("Labels"), 280.0, crate::pick::label_list(items), self.pressed_at, cx, move |key, on| {
                    to.send(Msg::Act(Act::Label(key.strip_prefix(panel::NEW).unwrap_or(key).to_owned(), on)));
                });
            }
            "priorities" => {
                let mut menu = olo_kit::Menu::new(w("Priority"));
                for i in 1..=4u8 {
                    menu = menu.item(words::priority(i), format!("priority:{i}")).checked(5 - n.priority == i);
                }
                self.menu(menu, cx);
            }
            "priority" => {
                let Ok(p @ 1..=4) = rest.parse() else { return false };
                self.act(Act::Priority(p), cx);
            }
            "durations" => {
                let mut menu = olo_kit::Menu::new(w("Duration"));
                for i in [15, 30, 45, 60, 120] {
                    menu = menu.item(words::minutes(i), format!("duration:{i}")).checked(n.minutes == Some(i));
                }
                self.menu(menu.separator().item(w("No Duration"), "duration:0"), cx);
            }
            "duration" => self.act(Act::Duration(rest.parse().ok().filter(|m| *m > 0)), cx),
            "reminders" => {
                let timed = n.due.as_ref().is_some_and(|d| d.time(now().time_zone()).is_some());
                let of = crate::remind::Of::New(n.reminders, timed);
                crate::remind::show(&mut self.picker, self.book.clone(), of, self.pressed_at, cx, move |_, act| _ = to.send(Msg::Act(act)));
            }
            "remind" => match rest.parse() {
                Ok(m) => self.act(Act::Remind(Remind::Before(m)), cx),
                Err(_) => {
                    self.unsay(&[Kind::Reminder], None, cx);
                    self.into.reminders.clear();
                }
            },
            _ => return false,
        }
        cx.invalidate();
        true
    }

    fn window_activated(&mut self, active: bool, cx: &mut Cx<Self>) {
        if active {
            panel::catch_up(&self.line, cx);
        }
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let wide = WIDE - 2.0 * m::WINDOW_INSET;
        let may = self.may();
        let left = self.read.title.chars().count();
        let marked = lit::under(self.line.read(cx).text(), &self.read.marks, (marks::plain(), style::PLAIN_SIZE), None);
        let line = grown(&self.line, &self.line_scroll, marked, wide, |v| &v.line, cx);
        let about = grown(&self.about, &self.about_scroll, None, wide, |v| &v.about, cx).mt(px(m::TIGHT));
        let mut col = div()
            .relative()
            .w_full()
            .p(px(m::WINDOW_INSET))
            .flex()
            .flex_col()
            .on_window_mouse_down(|_, cx| panel::press_in(cx))
            .capture_key_down(cx.listener(|v: &mut Add, e: &KeyDownEvent, cx| {
                let k = e.keystroke.key.as_str();
                if k == "escape" {
                    if v.names.take().is_none() {
                        v.leave(cx);
                    }
                } else if k == "enter" && crate::win::with_command(&e.keystroke.modifiers) {
                    v.enter(true, cx);
                } else if let Some(n) = v.names.as_mut().filter(|_| v.line.is_focused(cx)) {
                    match n.key(k) {
                        Some(Some(i)) => {
                            let n = v.names.take().expect("just used");
                            v.meant.picked.extend(put(&v.line, &n, i, cx));
                            v.reread(cx);
                        }
                        Some(None) => {}
                        None => return,
                    }
                } else if !(lit::is_break(e) && v.line.is_focused(cx)) {
                    return;
                }
                cx.stop_propagation();
                cx.invalidate();
            }))
            .child(
                div()
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|v: &mut Add, _: &MouseUpEvent, cx| {
                            let (text, caret) = (v.line.read(cx).text().to_owned(), v.line.read(cx).selection());
                            if let Some(word) = toggled(&text, caret, &v.read.marks) {
                                v.meant.plain.push(word);
                                v.reread(cx);
                            }
                        }),
                    )
                    .child(line),
            );
        if let Some(n) = &self.names {
            col = col.child(div().mt(px(2.0)).child(n.view(
                wide,
                cx.listener(|v: &mut Add, i: &usize, cx| {
                    if let Some(n) = v.names.take() {
                        v.meant.picked.extend(put(&v.line, &n, *i, cx));
                        v.line.focus(cx);
                        v.reread(cx);
                    }
                }),
            )));
        }
        let red = style::c(p.hue_text(olo_theme::Hue::Red));
        if left > edit::TITLE {
            let said = count(left - edit::TITLE, "1 character too many", "{n} characters too many");
            col = col.child(div().mt(px(m::TIGHT)).child(StringView::new(said).wrap(true).color(red)));
        }
        let (said, over) = crate::card::count_of(self.about.read(cx).text().chars().count(), edit::DESCRIPTION, &p);
        col = col.child(about).children(said.map(|s| div().mt(px(m::TIGHT)).child(s)));
        let trouble = if !self.signed_in {
            Some(w("You are signed out. Open Tickbox to sign in.").into())
        } else if !may {
            Some(w("Read-only. Changes are off.").into())
        } else {
            self.trouble.clone()
        };
        if let Some(t) = trouble {
            col = col.child(div().mt(px(m::TIGHT)).child(StringView::new(t).wrap(true).color(red)));
        }
        let fields = self.fields(cx);
        if !fields.is_empty() {
            col = col.child(div().mt(px(m::STACK)).flex().flex_col().children(fields));
        }
        col.child(panel::buttons(w("Add Task"), may && left > 0 && left <= edit::TITLE && !over, cx, |v: &mut Add, cx| v.leave(cx), |v: &mut Add, cx| v.enter(false, cx)))
            .child(panel::guard())
            .into_element()
    }

    fn save_state(&mut self, cx: &mut Cx<Self>) -> Option<String> {
        let kept = Saved { text: self.line.read(cx).text().to_owned(), meant: self.meant.clone(), into: self.into.save() };
        serde_json::to_string(&crate::win::Kept::QuickAdd(kept)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was said of the words comes along to a newer Tickbox: which of two
    /// projects with one name was taken, and the words that are to stay
    /// words, also as a version before 2026.12.29-3 wrote them down.
    #[test]
    fn what_was_said_of_the_words_is_kept() {
        let old: Saved = serde_json::from_str(r#"{"text":"Today #Kitchen","plain":["Today"],"into":null}"#).unwrap();
        assert_eq!((old.text.as_str(), &old.meant.plain[..], old.meant.picked.len()), ("Today #Kitchen", &["Today".to_owned()][..], 0));
        let meant = Meant { picked: vec!["k2".into()], ..old.meant };
        let kept = serde_json::to_string(&crate::win::Kept::QuickAdd(Saved { meant: meant.clone(), ..old })).unwrap();
        let crate::win::Kept::QuickAdd(new) = serde_json::from_str(&kept).unwrap() else { panic!("{kept}") };
        assert_eq!(new.meant, meant);
    }
}
