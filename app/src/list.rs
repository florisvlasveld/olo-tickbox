//! A place as a list: its tasks under their headings, the line a new one
//! is typed in, and the places that hold something else (labels, archived
//! projects, changes that wait). Rows are made as they come into view and
//! drawn again when what they show changes.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use jiff::{Timestamp, ToSpan, civil::Date};
use olo_kit::{
    Bounds, Cx, Element, Hsla, InteractiveElement as _, IntoElement as _, KeyDownEvent, Menu, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Painter, ParentElement as _, Pixels, Point,
    Styled as _, View as _, agent, canvas, div, metrics as m, point, px, size, style, theme,
    widgets::{EmptyState, ScrollView, StringView},
};
use olo_theme::{Hue, Palette, Rgba};
use tickbox_core::{
    Id, State,
    command::Queued,
    edit::{self, Did, Step, To},
    model::Task,
    places::{self, By, Group, Heading, Named, Place, Row},
    sync::Failure,
    when::plus,
};

use crate::{
    acts::{self, Act},
    card,
    hub::hub,
    markdown::Rich,
    marks::{self, CHECK, CHECK_X, Fact, INDENT, Mark, Part, TEXT_X},
    motion::{self, Slide, Tick},
    panel::Sign,
    say,
    sizes::{Sizes, sized},
    win::{After, Main, Msg, Spot, Which, with_command},
    words::{self, count, w},
};

const PAD: f32 = 4.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub row: Row,
    pub facts: Vec<Fact>,
    pub project: Option<marks::Home>,
    pub waiting: bool,
    /// Whose it is, in a project with others.
    pub who: Option<String>,
    /// What a row in Completed says at its right.
    pub at: Option<String>,
    /// Whether it was completed when it was last laid out: on its way out
    /// it is drawn as it stood.
    done: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Heading {
        of: Heading,
        said: String,
        n: usize,
        first: bool,
        folded: bool,
        /// What a section is about, on a line of its own.
        about: String,
    },
    Task(Box<Item>),
    /// Click it and a task can be typed there.
    New(Heading),
    /// The line one is typed in.
    Entry(usize),
    Found(Named, String),
    Label {
        id: Id,
        name: String,
        color: String,
        n: usize,
        favorite: bool,
    },
    Filter {
        id: Id,
        name: String,
        color: String,
        n: usize,
        favorite: bool,
        query: String,
        frozen: bool,
    },
    /// The way to the tasks that are this person's.
    Mine(usize),
    Archived {
        id: Id,
        name: String,
        color: String,
        icon: Option<String>,
    },
    Change {
        seq: i64,
        what: String,
        name: String,
        why: Option<String>,
        waits: bool,
    },
    Lost {
        kind: String,
        id: Id,
        name: String,
    },
    Event(Arc<tickbox_core::web::Event>),
    Notice(Arc<tickbox_core::model::Notice>),
    /// A line about the list itself, with something to do about it.
    Say {
        text: String,
        does: Option<(String, &'static str)>,
    },
}

impl Line {
    pub fn id(&self) -> Option<&Id> {
        match self {
            Line::Task(i) => Some(&i.row.task.id),
            _ => None,
        }
    }

    /// What it counts, for one that stands for a place.
    fn counts(&self) -> Option<usize> {
        match self {
            Line::Label { n, .. } | Line::Filter { n, .. } | Line::Mine(n) => Some(*n),
            _ => None,
        }
    }

    fn depth(&self) -> usize {
        match self {
            Line::Task(i) => i.row.depth,
            _ => 0,
        }
    }
}

/// How far back completed tasks were fetched.
#[derive(Default)]
pub struct Reaching {
    pub run: u64,
    pub busy: bool,
    /// Busy for long enough to say so.
    slow: bool,
    pub ended: bool,
    pub trouble: Option<String>,
    at: Option<Older>,
}

/// Where the next page of completed tasks begins.
#[derive(Debug, Clone, Default)]
pub struct Older {
    pub until: Option<Timestamp>,
    pub cursor: Option<String>,
    pub ended: bool,
}

/// Where dragged tasks would go.
#[derive(Debug, Clone, PartialEq)]
pub enum Drop {
    Slot {
        to: To,
        after: Option<Id>,
        line: usize,
        depth: usize,
    },
    Today {
        after: Option<Id>,
        line: usize,
    },
    /// Under another heading, which a line has: it gets what that says.
    Into(Heading, usize),
    Tomorrow,
    Place(Place),
}

impl Drag {
    pub fn new(ids: Vec<Id>, from: Point<Pixels>, depth: usize) -> Drag {
        Drag { ids, from, at: None, to: None, depth, scrolls: false, said: false, date: false }
    }
}

pub struct Drag {
    pub ids: Vec<Id>,
    pub from: Point<Pixels>,
    /// Where the pointer is, once it has gone far enough to be a drag.
    pub at: Option<Point<Pixels>>,
    pub to: Option<Drop>,
    depth: usize,
    scrolls: bool,
    said: bool,
    /// The press was on the row's date: let go there, it is changed.
    date: bool,
}

pub fn trouble(e: &Failure) -> String {
    use tickbox_core::net::Fault;
    match e {
        Failure::Net(Fault::Unreachable(_) | Fault::Server(_)) => w("Can't reach Todoist.").to_string(),
        Failure::Net(Fault::Token) => w("Todoist no longer accepts the token.").to_string(),
        Failure::Net(Fault::Wait(s)) => say!("Todoist asked to wait until {}.", words::moment_of(crate::hub::seconds() + s, &crate::hub::now())),
        Failure::Net(Fault::Stopped) => w("Stopped.").to_string(),
        Failure::Net(Fault::Unknown) => w("Todoist doesn't have it any more.").to_string(),
        Failure::Net(Fault::Refused(_, why)) => say!("Todoist refused it: {}", why),
        Failure::Net(e) => e.to_string(),
        Failure::Store(e) => words::disk(e),
        Failure::Busy => w("The app is busy with another sync.").to_string(),
    }
}

pub fn heading_words(v: &Main, h: &Heading) -> String {
    match h {
        Heading::Plain => String::new(),
        Heading::Section(id) => v.world.sections.get(id).map(|s| s.name.clone()).unwrap_or_default(),
        Heading::Overdue => w("Overdue").into(),
        Heading::Day(d) => words::day_heading(*d, v.now.date()),
        Heading::Tasks => w("Tasks").into(),
        Heading::NoDate => w("No Date").into(),
        Heading::Added(d) => words::day_heading(*d, v.now.date()),
        Heading::Deadline(Some(d)) => words::day_heading(*d, v.now.date()),
        Heading::Deadline(None) => w("No Deadline").into(),
        Heading::Priority(p) => words::priority(*p).into(),
        Heading::Label(Some(l)) => l.clone(),
        Heading::Label(None) => w("No Label").into(),
        Heading::Who(Some(p)) => v.world.person(p).map_or_else(|| w("Someone").into(), |p| p.name),
        Heading::Who(None) => w("Nobody").into(),
        Heading::In(p) => marks::project_of(&v.world, p).map(|p| p.0).unwrap_or_default(),
        Heading::Query(q) | Heading::Unread(q, _) => q.clone(),
        Heading::Filters => w("Filters").into(),
        Heading::TeamFilters(t) => v.world.workspaces.get(t).map(|t| say!("Filters of {}", t.name)).unwrap_or_default(),
        Heading::SharedLabels => w("Shared Labels").into(),
        Heading::News => w("New").into(),
        Heading::Earlier => w("Earlier").into(),
        Heading::Projects => w("Projects").into(),
        Heading::Sections => w("Sections").into(),
        Heading::Labels => w("Labels").into(),
        Heading::Comments => w("Comments").into(),
    }
}

/// What a change that waits is.
fn change_words(q: &Queued) -> String {
    let c = &q.command;
    let has = |k: &str| c.args.get(k).is_some();
    let what = match c.kind.as_str() {
        "item_add" => w("New task"),
        "item_update" if has("content") => w("New title"),
        "item_update" if has("description") => w("New description"),
        "item_update" if has("due") => w("New date"),
        "item_update" if has("deadline") => w("New deadline"),
        "item_update" if has("priority") => w("New priority"),
        "item_update" if has("labels") => w("Other labels"),
        "item_update" if has("duration") => w("New duration"),
        "item_move" => w("Moved"),
        "item_complete" | "item_close" => w("Completed"),
        "item_uncomplete" => w("Reopened"),
        "item_delete" => w("Deleted"),
        "item_reorder" | "item_update_day_orders" | "user_item_order_update" => w("New order"),
        "note_add" | "project_note_add" => w("New comment"),
        "note_update" | "note_delete" => w("Changed comment"),
        "reminder_add" => w("New reminder"),
        "reminder_update" | "reminder_delete" => w("Changed reminder"),
        "project_add" => w("New project"),
        "section_add" => w("New section"),
        "label_add" => w("New label"),
        k if k.starts_with("project_") => w("Changed project"),
        k if k.starts_with("section_") => w("Changed section"),
        k if k.starts_with("label_") => w("Changed label"),
        "filter_add" | "workspace_filter_add" => w("New filter"),
        k if k.contains("filter_") => w("Changed filter"),
        k if k.starts_with("folder_") => w("Changed folder"),
        k if k.contains("invitation") => w("Answer to an invitation"),
        "share_project" => w("Invitation"),
        "delete_collaborator" | "project_leave" => w("Changed sharing"),
        k if k.starts_with("live_notifications") => w("Read notifications"),
        k if k.starts_with("user") || k.starts_with("view") || k.starts_with("workspace") || k == "update_goals" => w("Changed settings"),
        _ => w("Change"),
    };
    let to = c.args.get("content").or_else(|| c.args.get("name")).and_then(serde_json::Value::as_str).filter(|_| c.kind != "item_add");
    match to {
        Some(t) => say!("{}: “{}”", what, crate::markdown::plain(t)),
        None => what.to_string(),
    }
}

/// Whether a new task can be typed there.
pub fn takes_tasks(p: &Place) -> bool {
    matches!(p, Place::Inbox | Place::Today | Place::Upcoming | Place::Project(_) | Place::Label(_) | Place::Filter(_))
}

/// What names each line, whatever else about it changes. A task that is
/// there twice, under two labels, is two lines.
fn keys(v: &Main, lines: &[Line]) -> Vec<u64> {
    let mut seen: HashMap<u64, usize> = HashMap::new();
    let one = |l: &Line| match l {
        Line::Heading { of, .. } => motion::key(("heading", crate::win::heading_word(of))),
        Line::Task(it) => motion::key(("task", v.book.now(&it.row.task.id))),
        Line::New(h) => motion::key(("new", crate::win::heading_word(h))),
        Line::Entry(_) => motion::key("entry"),
        Line::Label { name, .. } => motion::key(("label", name)),
        Line::Filter { id, .. } => motion::key(("filter", id)),
        Line::Mine(_) => motion::key("mine"),
        Line::Archived { id, .. } => motion::key(("archived", id)),
        Line::Change { seq, .. } => motion::key(("change", seq)),
        Line::Lost { kind, id, .. } => motion::key(("lost", kind, id)),
        Line::Notice(n) => motion::key(("notice", &n.id)),
        l => motion::key(format!("{l:?}")),
    };
    (lines.iter())
        .map(|l| {
            let k = one(l);
            let n = seen.entry(k).or_default();
            *n += 1;
            motion::key((k, *n))
        })
        .collect()
}

/// The lines of the place, and how tall each is. With `moves`, those that
/// change because of an edit made here make room for each other.
pub fn lay(v: &mut Main, moves: bool) {
    let mut lines: Vec<Line> = Vec::new();
    let world = v.world.clone();
    let may = !v.read_only() && v.account.is_some() && takes_tasks(&v.place) && v.project().is_none_or(|p| v.may_change(&p));
    let (refused, stuck, bells) = (v.refused(), v.stuck(), marks::with_reminders(&world));
    let mut comments: HashMap<&Id, usize> = Default::default();
    for t in world.notes.values().filter_map(|n| n.task.as_ref()) {
        *comments.entry(t).or_default() += 1;
    }
    let elsewhere = !matches!(v.place, Place::Inbox | Place::Project(_));
    let item = |row: &Row, day: Option<Date>| {
        let t = &row.task;
        let shown = marks::facts(&world, t, &v.now, row.kids, refused.contains(&t.id), day, comments.get(&t.id).copied().unwrap_or(0), bells.contains(&t.id));
        Box::new(Item {
            row: row.clone(),
            done: t.checked || v.lingering.contains_key(&t.id),
            facts: shown,
            // (A subtask is in the project of the task over it.)
            project: (elsewhere && row.depth == 0).then(|| marks::Home::of(&world, &t.project)).flatten(),
            waiting: stuck.contains(&t.id),
            // (Where all of them are this person's, nobody needs saying.)
            who: marks::whose(&world, t).filter(|_| v.place != Place::Mine),
            at: (v.place == Place::Completed).then(|| t.completed.map(|c| words::time(c.to_zoned(v.now.time_zone().clone()).time()))).flatten(),
        })
    };
    let entry = v.adding.as_ref().map(|a| &a.at);
    for g in &v.groups {
        let named = g.heading != Heading::Plain && !(v.place == Place::Today && v.groups.len() == 1 && matches!(g.heading, Heading::Day(_)));
        if named {
            let all = matches!(v.place, Place::Completed | Place::Search(_));
            let n = g.own().filter(|r| all || !r.task.checked).count();
            lines.push(Line::Heading { of: g.heading.clone(), said: heading_words(v, &g.heading), n, first: lines.is_empty(), folded: g.folded, about: about_words(v, &g.heading) });
        }
        if g.folded {
            continue;
        }
        if let Heading::Unread(_, fault) = &g.heading {
            lines.push(Line::Say { text: words::fault(fault), does: (!v.read_only()).then(|| (w("Edit…").into(), "edit-filter")) });
            continue;
        }
        let day = match g.heading {
            Heading::Day(d) if v.place != Place::Completed => Some(d),
            _ => None,
        };
        // (Under “Overdue” a row's own date is what it needs to say.)
        for (n, r) in g.rows.iter().enumerate() {
            let id = &r.task.id;
            if matches!(entry, Some(Spot::Before(b)) if b == id) {
                lines.push(Line::Entry(r.depth));
            }
            lines.push(Line::Task(item(r, day)));
            // (After a row and all that is under it.)
            let last = g.rows.get(n + 1).is_none_or(|next| next.depth <= r.depth);
            match entry {
                Some(Spot::Under(u)) if u == id && last => lines.push(Line::Entry(r.depth + 1)),
                Some(Spot::After(u)) if u == id && last => lines.push(Line::Entry(r.depth)),
                Some(Spot::Under(u) | Spot::After(u)) if !last || u != id => {
                    // Its subtree ends here, when the row that asked for
                    // it is further up.
                    let next = g.rows.get(n + 1).map_or(0, |x| x.depth);
                    if let Some(up) = g.rows[..n].iter().rposition(|x| x.task.id == *u)
                        && g.rows[up + 1..=n].iter().all(|x| x.depth > g.rows[up].depth)
                        && (g.rows.get(n + 1).is_none() || next <= g.rows[up].depth)
                    {
                        lines.push(Line::Entry(g.rows[up].depth + matches!(entry, Some(Spot::Under(_))) as usize));
                    }
                }
                _ => {}
            }
        }
        if matches!(entry, Some(Spot::End(h)) if *h == g.heading) {
            lines.push(Line::Entry(0));
        } else if may && g.heading != Heading::Overdue {
            lines.push(Line::New(g.heading.clone()));
        }
    }
    // (A place put together by something, and empty, has no heading yet.)
    if let Some(Spot::End(h)) = entry
        && !v.groups.iter().any(|g| g.heading == *h)
    {
        lines.push(Line::Entry(0));
    }
    match &v.place {
        Place::Search(text) if !text.trim().is_empty() => {
            let mut last: Option<Heading> = None;
            let found = places::named(&world, text, true);
            for n in &found {
                let (h, more) = match n {
                    Named::Project(..) => (Heading::Projects, String::new()),
                    Named::Section(_, _, p) => (Heading::Sections, marks::project_of(&world, p).map(|p| p.0).unwrap_or_default()),
                    Named::Label(_) => (Heading::Labels, String::new()),
                    Named::Filter(id, _) => (Heading::Filters, world.filters.get(id).map(|f| f.query.clone()).unwrap_or_default()),
                    Named::Comment(_, t, p, _) => {
                        let on = t.as_ref().and_then(|t| world.tasks.get(t)).map(|t| crate::markdown::plain(t.name()));
                        (Heading::Comments, on.or_else(|| p.as_ref().and_then(|p| marks::project_of(&world, p)).map(|p| p.0)).unwrap_or_default())
                    }
                };
                if last.as_ref() != Some(&h) {
                    let n = found.iter().filter(|f| std::mem::discriminant(*f) == std::mem::discriminant(n)).count();
                    lines.push(Line::Heading { of: h.clone(), said: heading_words(v, &h), n, first: lines.is_empty(), folded: false, about: String::new() });
                    last = Some(h);
                }
                lines.push(Line::Found(n.clone(), more));
            }
        }
        Place::Labels => {
            let teams = world.workspaces_in_order();
            for t in std::iter::once(None).chain(teams.iter().map(Some)) {
                let all = world.filters_in_order(t.map(|t| &*t.id));
                let h = t.map_or(Heading::Filters, |t| Heading::TeamFilters(t.id.clone()));
                let mine = t.is_none() && world.shares();
                let adds = !v.read_only() && t.is_none_or(|t| !t.guest());
                if all.is_empty() && !mine && !adds {
                    continue;
                }
                lines.push(Line::Heading { of: h.clone(), said: heading_words(v, &h), n: all.len(), first: lines.is_empty(), folded: false, about: String::new() });
                if mine {
                    lines.push(Line::Mine(v.counts.mine));
                }
                for f in &all {
                    let n = v.counts.filters.get(&f.id).copied().unwrap_or(0);
                    lines.push(Line::Filter { id: f.id.clone(), name: f.name.clone(), color: f.color.clone(), n, favorite: f.favorite, query: f.query.clone(), frozen: f.frozen });
                }
                if adds {
                    lines.push(Line::New(h));
                }
            }
            let all = world.labels_in_order();
            if !all.is_empty() || !v.read_only() {
                lines.push(Line::Heading { of: Heading::Labels, said: w("Labels").into(), n: all.len(), first: lines.is_empty(), folded: false, about: String::new() });
            }
            for l in &all {
                lines.push(Line::Label { id: l.id.clone(), name: l.name.clone(), color: l.color.clone(), n: v.counts.labels.get(&l.name).copied().unwrap_or(0), favorite: l.favorite });
            }
            if !v.read_only() {
                lines.push(Line::New(Heading::Labels));
            }
            let shared = world.shared_labels();
            if !shared.is_empty() {
                lines.push(Line::Heading { of: Heading::SharedLabels, said: w("Shared Labels").into(), n: shared.len(), first: lines.is_empty(), folded: false, about: String::new() });
            }
            for name in shared {
                let n = v.counts.labels.get(&name).copied().unwrap_or(0);
                lines.push(Line::Label { id: "".into(), name, color: "charcoal".into(), n, favorite: false });
            }
        }
        Place::Archived => {
            let mut all: Vec<_> = world.projects.values().filter(|p| p.archived).collect();
            all.sort_by_key(|p| p.name.to_lowercase());
            lines.extend(all.into_iter().map(|p| Line::Archived { id: p.id.clone(), name: p.name.clone(), color: p.color.clone(), icon: p.icon.clone() }));
        }
        Place::Unsent => {
            for q in v.book.queue.iter().filter(|q| q.unsent() || q.refusal.is_some()) {
                let name = changed(&world, q);
                let waits = matches!(q.state, State::Waiting | State::Sent);
                lines.push(Line::Change { seq: q.seq, what: change_words(q), name, why: q.refusal.as_ref().map(|r| r.to_string()), waits });
            }
        }
        Place::Activity => crate::log::lay_events(v, &mut lines),
        Place::Notices => crate::log::lay_notices(v, &mut lines),
        Place::Lost => lines.extend(v.book.lost.iter().map(|l| Line::Lost { kind: l.kind.clone(), id: l.id.clone(), name: crate::markdown::plain(&l.name) })),
        _ => {}
    }
    if matches!(v.place, Place::Completed | Place::Archived) || v.place_is_search() && v.found_done {
        if let Some(t) = &v.older.trouble {
            lines.push(Line::Say { text: t.clone(), does: Some((w("Try Again").into(), "older")) });
        } else if v.older.busy && v.older.slow {
            let text = if v.place == Place::Archived { w("Getting the archived projects…") } else { w("Getting completed tasks…") };
            lines.push(Line::Say { text: text.into(), does: Some((w("Stop").into(), "stop-older")) });
        }
    }
    let scale = v.scale;
    let whole = |p: f32| (p * scale).round().max(1.0) / scale;
    let entry = entry_height(v);
    let table = v.is_table();
    let z = sized();
    let tops = olo_kit::row_tops(lines.iter().map(|l| {
        whole(match l {
            _ if table => z.table_row(),
            Line::Heading { first, about, .. } => z.head(*first) + if about.is_empty() { 0.0 } else { marks::about_high() },
            Line::Task(i) if !i.facts.is_empty() => z.row_two(),
            Line::Entry(_) => entry,
            Line::Change { .. } | Line::Event(_) | Line::Notice(_) => z.row_two(),
            Line::Found(Named::Comment(..), _) => z.row_two(),
            _ => z.row(),
        })
    }));
    v.lines_count_to = lines.iter().filter_map(Line::counts).max().unwrap_or(0);
    v.lines_have_people = lines.iter().any(|l| matches!(l, Line::Task(i) if i.who.is_some()));
    let (old, was) = (std::mem::replace(&mut v.lines, lines), std::mem::replace(&mut v.tops, tops));
    let way = v.slide.take();
    if moves && (v.here.is() || way.is_some()) {
        let (mut names, new) = (keys(v, &old), keys(v, &v.lines));
        // (What was typed stays where it is and is a task now: the line for
        // the next one opens under it. Once, not again when Todoist gives the
        // task its real ID.)
        let typed = v.typed_in.as_ref().map(|id| v.book.now(id));
        if let Some(n) = old.iter().position(|l| matches!(l, Line::Entry(_)))
            && let Some(k) = v.lines.windows(2).position(|l| matches!(l[1], Line::Entry(_)) && l[0].id().is_some() && l[0].id() == typed.as_ref())
            && !names.contains(&new[k])
        {
            names[n] = new[k];
        }
        let stood = names.into_iter().zip(old).zip(was.windows(2)).map(|((key, what), t)| motion::Row { key, high: t[1] - t[0], what }).collect();
        let now = new.into_iter().zip(&v.lines).zip(v.tops.windows(2)).map(|((key, l), t)| motion::To { key, high: t[1] - t[0], still: matches!(l, Line::Entry(_)) }).collect();
        v.slide = Slide::on(way, stood, now, f32::from(scroller(v).bounds().size.height), scale);
    }
}

impl Main {
    pub fn place_is_search(&self) -> bool {
        matches!(self.place, Place::Search(_))
    }
}

/// The name of what a change is about.
pub fn changed(world: &tickbox_core::World, q: &tickbox_core::Queued) -> String {
    let known = crate::win::about_of(&q.command).iter().find_map(|id| world.tasks.get(id).or_else(|| world.done.get(id))).map(|t| crate::markdown::plain(t.name()));
    let args = &q.command.args;
    known.or_else(|| args.get("content").or_else(|| args.get("name")).and_then(serde_json::Value::as_str).map(str::to_owned)).unwrap_or_default()
}

/// The line for a new task is taller once it has read something.
pub fn entry_height(v: &Main) -> f32 {
    if typed_facts(v).is_empty() { sized().row() } else { sized().row_two() }
}

fn typed_facts(v: &Main) -> Vec<Fact> {
    crate::quick::facts(&v.typed, v.shown(), &v.now)
}

/// Fetches the next completed tasks from Todoist.
pub fn reach(v: &mut Main, cx: &mut Cx<Main>) {
    if v.older.busy || v.older.ended || v.account.is_none() {
        return;
    }
    v.older.run += 1;
    (v.older.busy, v.older.slow, v.older.trouble) = (true, false, None);
    let (run, from) = (v.older.run, v.older.at.clone().unwrap_or_default());
    cx.after_do(Duration::from_millis(500), move |v: &mut Main, cx| {
        if v.older.busy && v.older.run == run {
            v.older.slow = true;
            v.rework(cx);
        }
    });
    cx.work(
        move || {
            let r = crate::hub::ask(|store, api| {
                let mut at = from;
                // (Months may go by with nothing completed: a year of
                // them is the end.)
                for _ in 0..5 {
                    let until = at.until.unwrap_or_else(|| Timestamp::from_second(crate::hub::seconds() + 60).unwrap_or_default());
                    let since = until.checked_sub((80 * 24).hours()).unwrap_or(Timestamp::MIN);
                    let (found, next) = tickbox_core::sync::completed(api, tickbox_core::sync::Of::All, since, until, at.cursor.as_deref()).map_err(Failure::Net)?;
                    at = if next.is_some() { Older { until: Some(until), cursor: next, ended: false } } else { Older { until: Some(since), cursor: None, ended: false } };
                    if !found.is_empty() {
                        store.keep_completed(&found).map_err(Failure::Store)?;
                        return Ok(at);
                    }
                }
                Ok(Older { ended: true, ..at })
            });
            hub().refresh();
            r.map_err(|e| trouble(&e))
        },
        move |r| Msg::Older(run, r),
    );
}

pub fn reached(v: &mut Main, run: u64, r: Result<Older, String>, cx: &mut Cx<Main>) {
    if run != v.older.run {
        return;
    }
    v.older.busy = false;
    match r {
        Ok(at) => {
            v.older.ended = at.ended;
            v.older.at = Some(at);
        }
        Err(why) => v.older.trouble = Some(why),
    }
    v.rework(cx);
}

/// A list is no wider than this, in the usual text: its rows stay lines
/// that can be read across. (Todoist's has about as much.)
const MOST: f32 = 800.0;

pub fn most() -> f32 {
    sized().wide(MOST)
}

/// What is left on each side of the list, in a window with more room.
pub fn margin(v: &Main, wide: f32, scale: f32) -> f32 {
    if v.is_table() || v.is_board() || v.is_calendar() {
        return 0.0;
    }
    ((wide - most()).max(0.0) / 2.0 * scale).floor() / scale
}

/// Where the rows begin in the window, and how wide they are.
fn sheet(v: &Main) -> (Pixels, f32) {
    let b = scroller(v).bounds();
    (b.left() + px(v.margin), f32::from(b.size.width) - 2.0 * v.margin)
}

/// What scrolls the lines: the list, or the table's rows.
fn scroller(v: &Main) -> olo_kit::ScrollHandle {
    if v.is_table() { v.table.model.scroll() } else { v.scroll.clone() }
}

/// Lays the rows out in other sizes than they were in: what is looked at
/// stays where it is.
pub fn refit(v: &mut Main, sizes: Sizes, cx: &mut Cx<Main>) {
    let was = v.tops.clone();
    lay(v, false);
    let lower = crate::view::lower(v, sizes);
    let now: Vec<f32> = v.tops.iter().map(|y| y + lower).collect();
    let s = scroller(v);
    let at = v.on.as_ref().and_then(|id| v.lines.iter().position(|l| l.id() == Some(id)));
    let y = crate::sizes::stays(&was, &now, f32::from(s.offset().y), f32::from(s.bounds().size.height), at);
    s.set_offset_once_laid_out(cx, point(s.offset().x, px(y)));
}

/// The room over the first line.
fn pad(v: &Main) -> f32 {
    if v.is_table() { 0.0 } else { PAD }
}

/// Where a line's top and foot are now.
pub fn span(v: &Main, i: usize) -> (f32, f32) {
    match &v.slide {
        Some(s) if i < s.at.own.len() => (pad(v) + s.at.tops[i], pad(v) + s.at.tops[i] + s.at.own[i]),
        _ => rest(v, i),
    }
}

/// Where they are once nothing moves.
fn rest(v: &Main, i: usize) -> (f32, f32) {
    let at = |n: usize| pad(v) + v.tops.get(n).copied().unwrap_or(0.0);
    (at(i), at(i + 1))
}

/// The line of a task: the one with the keyboard, when it has more.
fn line_of(v: &Main, id: &Id) -> Option<usize> {
    let mut all = v.lines.iter().enumerate().filter(|(_, l)| l.id().is_some());
    let on = all.clone().nth(v.on_row).filter(|(_, l)| l.id() == Some(id));
    on.or_else(|| all.find(|(_, l)| l.id() == Some(id))).map(|(i, _)| i)
}

pub fn reveal(v: &Main, id: &Id) {
    if let Some(i) = line_of(v, id) {
        let from = if i > 0 && matches!(v.lines[i - 1], Line::Heading { .. }) { i - 1 } else { i };
        scroller(v).reveal_span(px(rest(v, from).0), px(rest(v, i).1));
    }
}

/// Brings the line for a new task into view, and the names under it.
pub fn reveal_entry(v: &Main) {
    if v.is_board() {
        crate::board::reveal_entry(v);
    } else if let Some(i) = v.lines.iter().position(|l| matches!(l, Line::Entry(_))) {
        let s = rest(v, i);
        // (Over a table they aren't among the rows.)
        let names = v.names.as_ref().filter(|_| !v.is_table()).map_or(0.0, |n| n.high());
        scroller(v).reveal_span(px(s.0), px(s.1 + names + PAD));
    }
}

fn reveal_heading(v: &Main, h: &Heading, cx: &mut Cx<Main>) {
    if let Some(i) = v.lines.iter().position(|l| matches!(l, Line::Heading { of, .. } if of == h)) {
        let y = if i == 0 { 0.0 } else { rest(v, i).0 };
        scroller(v).set_offset(cx, point(px(0.0), px(-y)));
    }
}

/// Where a row stands in the window: for a menu opened with a key.
pub fn place_of(v: &Main, id: &Id) -> Option<Point<Pixels>> {
    let i = line_of(v, id)?;
    let s = scroller(v);
    let x = if v.is_table() { crate::table::cell_left(v) } else { sheet(v).0 + px(TEXT_X) };
    Some(point(x, s.bounds().top() + s.offset().y + px(span(v, i).1)))
}

/// Where a row's title and its second line begin, from its left.
fn text_x(it: &Item) -> f32 {
    TEXT_X + INDENT * it.row.depth.min(5) as f32
}

/// The row of a task from its title on, or for a `date` from there: what a
/// panel about it hangs under. None when it can't be seen.
pub fn part_of(v: &Main, id: &Id, date: bool) -> Option<Bounds<Pixels>> {
    let i = line_of(v, id)?;
    let Line::Task(it) = &v.lines[i] else { return None };
    let (b, (top, foot)) = (scroller(v).bounds(), span(v, i));
    let y = b.top() + scroller(v).offset().y;
    let (left, wide) = if v.is_table() {
        (crate::table::cell_left(v), 1.0)
    } else {
        let (from, to) = marks::part_in(&it.facts, Part::Date, f32::MAX).filter(|_| date).unwrap_or((0.0, 1.0));
        (sheet(v).0 + px(text_x(it) + from), to - from)
    };
    let r = Bounds { origin: point(left, y + px(top)), size: size(px(wide), px(foot - top)) };
    Some(r.intersect(&b)).filter(|r| r.size.height > px(0.0))
}

/// The parts of a row's second line that a click is for: a date that can
/// be changed, and subtasks to show or hide.
fn parts(v: &Main, it: &Item) -> Vec<Part> {
    let date = v.date_opens(&it.row.task).then_some(Part::Date);
    date.into_iter().chain(it.row.folds.then_some(Part::Subtasks)).collect()
}

/// Which of them a point `x` and `y` from a row's top left is on.
fn on_part(v: &Main, it: &Item, x: f32, y: f32) -> Option<Part> {
    if v.is_table() {
        return None;
    }
    marks::part_at(&it.facts, &parts(v, it), point(px(x), px(y)), px(text_x(it)), px(sheet(v).1 - CHECK_X), px(sized().second()))
}

/// Where a row's title begins, and its middle, in the window, once nothing
/// moves, and how wide it can be. None when it can't be seen.
fn title_at(v: &Main, id: &Id) -> Option<(Point<Pixels>, f32)> {
    let i = line_of(v, id).filter(|_| !v.is_board() && !v.is_calendar())?;
    let s = scroller(v);
    let (b, (top, foot), depth) = (s.bounds(), rest(v, i), v.lines[i].depth().min(5) as f32);
    let two = !v.is_table() && matches!(&v.lines[i], Line::Task(it) if !it.facts.is_empty());
    let y = b.top() + s.offset().y + px(if two { top + sized().first() } else { (top + foot) / 2.0 });
    let (left, right, step) = match v.is_table() {
        true => crate::table::titles(v),
        false => (sheet(v).0 + px(TEXT_X), sheet(v).0 + px(sheet(v).1 - CHECK_X), INDENT),
    };
    let x = left + px(step * depth);
    // (Less what a project's name takes at most.)
    let project = if matches!(&v.lines[i], Line::Task(it) if it.project.is_some()) && !v.is_table() { marks::PROJECT } else { 0.0 };
    let room = f32::from(right - x) - project;
    (b.top() < y && y < b.bottom()).then_some((point(x, y), room))
}

/// The line a point is on, beside it or not, and how far it is from its
/// left and top.
pub fn line_at(v: &Main, at: Point<Pixels>) -> Option<(usize, f32, f32)> {
    let s = scroller(v);
    let b = s.bounds();
    if !b.contains(&at) {
        return None;
    }
    let y = f32::from(at.y - b.top() - s.offset().y) - pad(v);
    // (Rows that make room are found where they are at the moment, and one
    // that goes isn't found any more.)
    let tops = v.slide.as_ref().map_or(&v.tops, |s| &s.at.tops);
    let i = tops.get(1..).unwrap_or_default().partition_point(|end| *end <= y);
    let on = i < v.lines.len() && y >= tops[i] && v.slide.as_ref().is_none_or(|s| y < tops[i] + s.at.own[i]);
    on.then(|| (i, f32::from(at.x - sheet(v).0 - s.offset().x), y - tops[i]))
}

/// The line under a point.
fn line_under(v: &Main, at: Point<Pixels>) -> Option<(usize, f32, f32)> {
    line_at(v, at).filter(|(_, x, _)| (0.0..sheet(v).1).contains(x))
}

/// The ground of a row, and its one ink when it is selected.
pub fn ground(v: &Main, on: bool, hover: bool, p: &Palette) -> (Rgba, Option<Hsla>) {
    if on {
        let ground = style::selection_ground(p, p.document_background, v.focused);
        (ground, v.focused.then(|| style::c(p.list_selected_item_text)))
    } else if hover {
        (style::hovered_ground(p, p.document_background), None)
    } else {
        (p.document_background, None)
    }
}

pub fn selected(v: &Main, id: &Id) -> bool {
    v.chosen.contains(id) || (v.chosen.is_empty() && v.on.as_ref() == Some(id))
}

pub fn line_key(v: &Main, i: usize) -> u64 {
    let way = v.slide.as_ref().filter(|s| i < s.at.own.len()).and_then(|s| s.stands(i)).map(|(own, strong)| (own.to_bits(), strong.to_bits()));
    let lit = v.lines.get(i).and_then(Line::id).map(|id| v.light(id).to_bits());
    style::key((line_shows(v, i), crate::faces::turn(), way, lit))
}

fn line_shows(v: &Main, i: usize) -> u64 {
    let hover = v.hover == Some(i);
    match v.lines.get(i) {
        None => 0,
        Some(Line::Task(it)) => {
            let t = &it.row.task;
            style::key((
                (&t.title, v.done(t).key(), t.priority, t.uncompletable()),
                (&it.facts, &it.project, it.waiting, &it.at, &it.who),
                (it.row.depth, it.row.folds, it.row.folded),
                (selected(v, &t.id), v.on.as_ref() == Some(&t.id), v.focused, hover, hover && v.on_circle, v.on_part.filter(|_| hover)),
                (held(v, &t.id), lands(v, &t.id)),
                v.renaming.as_ref().is_some_and(|r| r.0 == t.id),
                v.now.date(),
            ))
        }
        Some(l) => style::key((format!("{l:?}"), hover, v.on_part.filter(|_| hover), l.counts().map(|_| v.lines_count_to))),
    }
}

/// A task's title in its ink, and in the quiet one with a line through it
/// as far as it is completed.
pub fn title(g: &mut Painter, t: &Task, x: Pixels, right: Pixels, cy: Pixels, inks: (Hsla, Hsla), done: Tick) {
    marks::title(g, &Rich::line(t.name()), x, cy, sized().plain(), right - x, inks, done);
}

fn paint(v: &Main, g: &mut Painter, b: Bounds<Pixels>, i: usize) {
    let b = style::snap(g, b);
    let Some(line) = v.lines.get(i) else { return };
    let (hover, next) = (v.hover == Some(i), v.lines.get(i + 1));
    let way = v.slide.as_ref().filter(|s| i < s.at.own.len()).and_then(|s| s.stands(i));
    match way {
        None => {
            paint_line(v, g, b, line, hover, false);
            between(g, b, line, next);
        }
        // (It is as tall as it will be, and as much of that shows as there
        // is room for.)
        Some((own, strong)) => motion::partly(g, b, own, strong, theme::palette().document_background, |g| {
            paint_line(v, g, Bounds { origin: b.origin, size: size(b.size.width, px(v.tops[i + 1] - v.tops[i])) }, line, hover, false);
            between(g, Bounds { origin: b.origin, size: size(b.size.width, px(own)) }, line, next);
        }),
    }
    let lit = line.id().map_or(0.0, |id| v.light(id));
    if lit > 0.0 {
        let high = way.map_or(b.size.height, |w| px(w.0)) - px(2.0);
        motion::light(g, Bounds { origin: point(b.left() + px(4.0), b.top() + px(1.0)), size: size(b.size.width - px(8.0), high.max(px(0.0))) }, lit);
    }
}

/// The rows of a run that goes, in the room it still has.
fn paint_gone(v: &Main, g: &mut Painter, b: Bounds<Pixels>, n: usize) {
    let Some((s, gone)) = v.slide.as_ref().and_then(|s| Some((s, s.gone.get(n)?))) else { return };
    let b = style::snap(g, b);
    motion::partly(g, b, f32::from(b.size.height), 1.0 - s.far, theme::palette().document_background, |g| {
        let mut y = b.top();
        for (k, r) in gone.rows.iter().enumerate() {
            let row = Bounds { origin: point(b.left(), y), size: size(b.size.width, px(r.high)) };
            paint_line(v, g, row, &r.what, false, true);
            y += px(r.high);
            if y >= b.bottom() {
                // (Its foot is where the next one begins.)
                between(g, b, &r.what, Some(&r.what));
                break;
            }
            between(g, row, &r.what, gone.rows.get(k + 1).map(|r| &r.what));
        }
    });
}

/// A light line from a task to the next line, under the titles.
fn between(g: &mut Painter, b: Bounds<Pixels>, line: &Line, next: Option<&Line>) {
    let Line::Task(it) = line else { return };
    if let Some(next) = next.filter(|l| matches!(l, Line::Task(_) | Line::New(_) | Line::Entry(_))) {
        let depth = if let Line::Task(n) = next { n.row.depth.min(it.row.depth) } else { 0 };
        style::hline_above(g, b.left() + px(TEXT_X + INDENT * depth.min(5) as f32), b.right() - px(CHECK_X), b.bottom(), marks::between(&theme::palette()));
    }
}

/// Agents aren't told of what is on its way out: nobody can use it.
fn tell(g: &mut Painter, gone: bool, node: agent::Node) {
    if !gone {
        g.agent(node);
    }
}

/// `gone`: the line isn't in the list any more, so nobody is told of it.
fn paint_line(v: &Main, g: &mut Painter, b: Bounds<Pixels>, line: &Line, hover: bool, gone: bool) {
    let p = theme::palette();
    let (left, right) = (b.left() + px(CHECK_X), b.right() - px(CHECK_X));
    let quiet = style::secondary_text(&p);
    let plain = style::c(p.document_text);
    let link = style::c(p.hue_text(Hue::Blue));
    match line {
        Line::Heading { of, said, n, folded, about, .. } => {
            olo_kit::review::own_grid(g, b);
            let base = b.bottom() - px(9.0 + if about.is_empty() { 0.0 } else { marks::about_high() });
            let ink = if *of == Heading::Overdue { style::c(p.hue_text(Hue::Red)) } else { plain };
            // (What stands at the right, first: the name has the rest.)
            let mut end = right;
            if *of == Heading::Overdue && !v.read_only() {
                let word = w("Reschedule");
                let r = style::label_on_baseline(g, right, base, style::Align::Right, word.clone(), sized().plain(), marks::plain(), link);
                tell(g, gone, agent::Node::button(word, r));
                end = r.left() - px(m::SPACING);
            } else if *of == Heading::News && !v.read_only() {
                let word = w("Mark All as Read");
                let r = style::label_on_baseline(g, right, base, style::Align::Right, word.clone(), sized().plain(), marks::plain(), link);
                tell(g, gone, agent::Node::button(word, r));
                end = r.left() - px(m::SPACING);
            } else if matches!(of, Heading::Section(_)) && hover {
                marks::mark(g, Mark::More, right - px(11.0), base - px(4.0), quiet);
                end = right - px(11.0 + m::SPACING);
            }
            if matches!(of, Heading::Section(_)) && (*folded || hover) {
                marks::mark(g, if *folded { Mark::Fold } else { Mark::Unfold }, b.left() + px(3.0), base - px(4.0), quiet);
            }
            let at = style::label_on_baseline_fit(g, left, base, style::Align::Left, said.clone(), sized().plain(), marks::bold(), ink, end - left - px(28.0));
            if *n > 0 {
                style::label_on_baseline(g, at.right() + px(8.0), base, style::Align::Left, n.to_string(), sized().plain(), marks::plain(), quiet);
            }
            style::hline_above(g, left, right, b.bottom(), marks::rule(&p));
            let under = (!about.is_empty()).then(|| {
                let ink = if hover && v.on_part == Some(Part::About) { plain } else { quiet };
                marks::about(g, about, left, right, about_level(b.bottom()), ink)
            });
            tell(
                g,
                gone,
                agent::Node {
                    role: "Heading",
                    name: Some(said.clone().into()),
                    value: Some(if *folded { say!("{}, folded", n) } else { n.to_string() }.into()),
                    bounds: at,
                    enabled: true,
                    clickable: matches!(of, Heading::Section(_)),
                    ..Default::default()
                },
            );
            if let Some(at) = under {
                tell(g, gone, marks::about_node(about, at, about_opens(v)));
            }
        }
        Line::Task(it) => task(v, g, b, it, hover, gone, &p),
        Line::New(h) => {
            let ink = if hover { plain } else { quiet };
            marks::mark(g, Mark::Plus, left + px((CHECK - 10.0) / 2.0), b.center().y, ink);
            let said = match h {
                Heading::Labels => w("New Label…"),
                Heading::Filters | Heading::TeamFilters(_) => w("New Filter…"),
                _ => w("New Task"),
            };
            let makes = matches!(h, Heading::Labels | Heading::Filters | Heading::TeamFilters(_));
            let at = style::label(g, b.left() + px(TEXT_X), b.center().y, style::Align::Left, said.clone(), sized().plain(), marks::plain(), ink);
            let name = match heading_words(v, h) {
                s if s.is_empty() || makes => said,
                s => say!("New Task in {}", s).into(),
            };
            tell(g, gone, agent::Node::button(name, Bounds::from_corners(point(left, b.top()), point(at.right(), b.bottom()))));
        }
        Line::Entry(_) => {}
        Line::Found(..) | Line::Label { .. } | Line::Archived { .. } | Line::Filter { .. } | Line::Mine(_) => {
            let (ground, _) = ground(v, false, hover, &p);
            style::fill_rect(g, b, style::c(ground));
            let tag = |c: Option<String>| Sign::Label(c.unwrap_or_else(|| "charcoal".into()));
            let of = |id: &Id| v.world.projects.get(id).map_or(Sign::None, |p| Sign::of(p));
            let figures = |n: usize, favorite: bool| match (n, favorite) {
                (0, false) => String::new(),
                (0, true) => w("favourite").into(),
                (n, true) => say!("{}, favourite", n),
                (n, false) => n.to_string(),
            };
            // (What a line counts stands at its end: the figures of all of
            // them under each other, as in the sidebar.)
            let n = line.counts();
            let more_of = |favorite: bool| if favorite { w("favourite").to_string() } else { String::new() };
            let mine = w("Assigned to Me").to_string();
            let (name, sign, more, two) = match line {
                Line::Found(Named::Project(id, name), _) => (name, of(id), String::new(), false),
                Line::Found(Named::Section(_, name, p), more) => (name, of(p), more.clone(), false),
                Line::Found(Named::Label(name), _) => (name, tag(v.world.label(name).map(|l| l.color.clone())), String::new(), false),
                Line::Found(Named::Filter(id, name), more) => (name, Sign::Funnel(v.world.filters.get(id).map(|f| f.color.clone()).unwrap_or_default()), more.clone(), false),
                Line::Found(Named::Comment(_, _, _, text), more) => (text, Sign::None, more.clone(), true),
                Line::Label { name, color, favorite, .. } => (name, tag(Some(color.clone())), more_of(*favorite), false),
                Line::Filter { name, color, favorite, .. } => (name, Sign::Funnel(color.clone()), more_of(*favorite), false),
                Line::Mine(_) => (&mine, Sign::Icon("people"), String::new(), false),
                Line::Archived { name, color, icon, .. } => (name, Sign::Project(icon.clone(), color.clone()), String::new(), false),
                _ => return,
            };
            let mut end = right;
            if matches!(line, Line::Archived { .. }) && !v.read_only() {
                let word = w("Unarchive");
                let r = style::label(g, right, b.center().y, style::Align::Right, word.clone(), sized().plain(), marks::plain(), link);
                tell(g, gone, agent::Node::button(word, r));
                end = r.left() - px(m::SPACING);
            }
            if n.is_some_and(|n| n > 0) {
                let said = n.unwrap_or(0).to_string();
                let at = style::label(g, right, b.center().y, style::Align::Right, said.clone(), sized().plain(), marks::plain(), quiet);
                tell(g, gone, agent::Node::label(said, at));
            }
            if n.is_some() && v.lines_count_to > 0 {
                end -= px(style::text_width_app(&v.lines_count_to.to_string(), sized().plain(), &marks::plain()).ceil() + m::STACK);
            }
            // (A filter's query stands before it, in a column of its own.)
            if let Line::Filter { query, frozen, .. } = line {
                if *frozen {
                    marks::mark(g, Mark::Lock, end - px(10.0), b.center().y, quiet);
                    end -= px(16.0);
                }
                let room = px((f32::from(b.size.width) * 0.45).min(360.0));
                if b.size.width >= px(420.0) {
                    let at = style::label_fit(g, end, b.center().y, style::Align::Right, query.clone(), sized().detail(), marks::plain(), quiet, room);
                    olo_kit::cut::note(g, query.clone().into(), at);
                    end = end - room - px(m::SPACING);
                }
            }
            let first = crate::markdown::plain(name.lines().next().unwrap_or_default());
            let x = b.left() + px(TEXT_X);
            if two {
                marks::mark(g, Mark::Comments, left + px(4.0), b.top() + px(sized().first()), quiet);
                style::label_fit(g, x, b.top() + px(sized().first()), style::Align::Left, first.clone(), sized().plain(), marks::plain(), plain, end - x);
                style::label_fit(g, x, b.top() + px(sized().second()), style::Align::Left, more, sized().detail(), marks::plain(), quiet, end - x);
            } else {
                match &sign {
                    Sign::Project(None, c) => marks::big_dot(g, Bounds { origin: point(left + px(1.0), b.center().y - px(8.0)), size: size(px(16.0), px(16.0)) }, marks::colour(c, ground), &p),
                    Sign::Icon(_) => sign.paint(g, left + px(1.0), marks::level(g, b.center().y, sized().plain()), ground),
                    s => s.paint(g, left + px(1.0), b.center().y, ground),
                }
                let at = style::label_fit(g, x, b.center().y, style::Align::Left, first.clone(), sized().plain(), marks::plain(), plain, end - x);
                if !more.is_empty() {
                    let from = at.right() + px(8.0);
                    style::label_fit(g, from, b.center().y, style::Align::Left, more, sized().plain(), marks::plain(), quiet, end - from);
                }
            }
            let favorite = matches!(line, Line::Label { favorite: true, .. } | Line::Filter { favorite: true, .. });
            let value = n.map(|n| figures(n, favorite)).filter(|v| !v.is_empty()).map(Into::into);
            tell(g, gone, agent::Node { role: "ListItem", name: Some(first.into()), value, bounds: b, enabled: true, clickable: true, ..Default::default() });
        }
        Line::Change { what, name, why, waits, .. } => {
            let mut end = right;
            let mut does: Vec<&'static str> = vec!["Discard Change"];
            if !waits {
                does.push("Retry");
            }
            for d in does {
                let word = if d == "Retry" { w("Retry") } else { w("Discard Change") };
                let r = style::label(g, end, b.top() + px(sized().first()), style::Align::Right, word.clone(), sized().plain(), marks::plain(), link);
                tell(g, gone, agent::Node::button(word, r));
                end = r.left() - px(m::SPACING + 4.0);
            }
            style::label_fit(g, left, b.top() + px(sized().first()), style::Align::Left, if name.is_empty() { what.clone() } else { name.clone() }, sized().plain(), marks::plain(), plain, end - left);
            let mut x = left;
            if why.is_some() {
                olo_kit::widgets::error_mark(g, x, style::baseline_at(g, b.top() + px(sized().second()), sized().detail()));
                x += px(16.0);
            }
            let below = match why {
                Some(y) => say!("{}. Todoist refused it: {}", what, y),
                None if *waits => say!("{}. Waits for the next sync.", what),
                None => say!("{}. It isn't known whether Todoist got it.", what),
            };
            let ink = if why.is_some() { style::c(p.hue_text(Hue::Red)) } else { quiet };
            style::label_fit(g, x, b.top() + px(sized().second()), style::Align::Left, below.clone(), sized().detail(), marks::plain(), ink, right - x);
            tell(g, gone, agent::Node { role: "ListItem", name: Some(name.clone().into()), value: Some(below.into()), bounds: b, enabled: true, ..Default::default() });
        }
        Line::Event(e) => crate::log::paint_event(v, g, b, e, hover, &p),
        Line::Notice(n) => crate::log::paint_notice(v, g, b, n, hover, &p),
        Line::Lost { name, .. } => {
            let mut end = right;
            for word in [w("Remove"), w("Copy as Text")] {
                let r = style::label(g, end, b.center().y, style::Align::Right, word.clone(), sized().plain(), marks::plain(), link);
                tell(g, gone, agent::Node::button(word, r));
                end = r.left() - px(m::SPACING + 4.0);
            }
            style::label_fit(g, left, b.center().y, style::Align::Left, name.clone(), sized().plain(), marks::plain(), plain, end - left);
            tell(g, gone, agent::Node { role: "ListItem", name: Some(name.clone().into()), bounds: b, enabled: true, ..Default::default() });
        }
        Line::Say { text, does } => {
            let mut end = right;
            if let Some((word, _)) = does {
                let r = style::label(g, right, b.center().y, style::Align::Right, word.clone(), sized().plain(), marks::plain(), link);
                tell(g, gone, agent::Node::button(word.clone(), r));
                end = r.left() - px(m::SPACING);
            }
            let at = style::label_fit(g, left, b.center().y, style::Align::Left, text.clone(), sized().plain(), marks::plain(), quiet, end - left);
            tell(g, gone, agent::Node::label(text.clone(), at));
        }
    }
}

fn task(v: &Main, g: &mut Painter, b: Bounds<Pixels>, it: &Item, hover: bool, gone: bool, p: &Palette) {
    let t = &it.row.task;
    let on = !gone && selected(v, &t.id);
    let (ground, one) = ground(v, on, hover, p);
    if on || hover {
        style::fill_rect(g, b, style::c(ground));
    }
    if v.focused && !v.chosen.is_empty() && v.on.as_ref() == Some(&t.id) {
        // (Where the keyboard is, among those that are chosen.)
        style::frame_rect(g, b, style::c(p.control_highlight));
    }
    let done = if gone { it.done } else { t.checked || v.lingering.contains_key(&t.id) };
    let tick = if gone { done.into() } else { v.done(t) };
    let quiet = one.unwrap_or_else(|| style::secondary_text(p));
    let ink = if held(v, &t.id) { quiet } else { one.unwrap_or_else(|| style::c(p.document_text)) };
    let two = !it.facts.is_empty();
    let cy = if two { b.top() + px(sized().first()) } else { b.center().y };
    let shift = px(INDENT * it.row.depth.min(5) as f32);
    let x = b.left() + px(TEXT_X) + shift;
    let circle = point(b.left() + px(CHECK_X + CHECK / 2.0) + shift, cy);
    if it.row.folds {
        marks::mark(g, if it.row.folded { Mark::Fold } else { Mark::Unfold }, circle.x - px(CHECK / 2.0 + 13.0), cy, quiet);
    }
    if !t.uncompletable() {
        marks::check(g, circle, CHECK, t.p(), tick, ground, p);
        v.cheer.drawn(&t.id, circle, || vec![scroller(v)]);
        if hover && v.on_circle && !done && v.may_change(&t.project) {
            marks::check_over(g, circle, CHECK, t.p(), ground, p);
        }
    }
    let mut end = b.right() - px(CHECK_X);
    if it.waiting {
        marks::mark(g, Mark::Waiting, end - px(10.0), cy, quiet);
        end -= px(10.0 + 8.0);
    }
    if let Some(at) = &it.at {
        end = style::label(g, end, cy, style::Align::Right, at.clone(), sized().detail(), marks::plain(), quiet).left() - px(10.0);
    }
    if let Some(name) = &it.who {
        marks::person(g, point(end - px(marks::PERSON / 2.0), cy), marks::PERSON, name, &say!("Assigned to {}", name), ground);
    }
    // (The column stands in a place where any row has somebody.)
    if v.lines_have_people {
        end -= px(marks::PERSON + 8.0);
    }
    if let Some(home) = &it.project {
        end = marks::project_at(g, end, cy, b.size.width, home, ground, quiet);
    }
    if v.renaming.as_ref().is_none_or(|r| r.0 != t.id) && (gone || !lands(v, &t.id)) {
        title(g, t, x, end, cy, (ink, quiet), tick);
    }
    if two {
        let (right, cy) = (b.right() - px(CHECK_X), b.top() + px(sized().second()));
        if let Some(part) = v.on_part.filter(|_| hover && !gone) {
            marks::part_over(g, &it.facts, part, x, right, cy, ground, p);
        }
        marks::second_line(g, &it.facts, x, right, cy, ground, p, one);
    }
    if gone {
        return;
    }
    // (The row before its circle: `told` says why.)
    let name = crate::markdown::plain(t.name());
    g.agent(agent::Node {
        role: "ListItem",
        name: Some(name.clone().into()),
        value: marks::told(t.p(), &it.facts, it.project.as_ref(), it.who.as_deref(), it.waiting),
        bounds: b,
        enabled: true,
        clickable: true,
        selected: Some(on),
        focused: v.on.as_ref() == Some(&t.id) && v.focused,
        ..Default::default()
    });
    if !t.uncompletable() {
        g.agent(agent::Node {
            role: "CheckBox",
            name: Some(name.clone().into()),
            bounds: Bounds { origin: point(circle.x - px(CHECK / 2.0), circle.y - px(CHECK / 2.0)), size: size(px(CHECK), px(CHECK)) },
            enabled: v.may_change(&t.project),
            clickable: true,
            checked: Some(done),
            ..Default::default()
        });
    }
    if it.row.folds {
        marks::tell_arrow(g, say!("Subtasks of {}", name), it.row.folded, circle.x - px(CHECK / 2.0 + 16.0), 15.0, cy);
    }
    marks::tell_parts(g, &it.facts, &parts(v, it), it.row.folded, b.left() + px(text_x(it)), b.right() - px(CHECK_X), b.top() + px(sized().second()));
}

/// What an empty place says, and whether its New Task helps.
fn empty(v: &Main) -> Option<(String, bool)> {
    if v.adding.is_some() || !v.loaded {
        return None;
    }
    let none = v.groups.iter().all(|g| g.rows.is_empty() && !matches!(g.heading, Heading::Section(_)));
    let may = v.may_add();
    let name = v.project().and_then(|p| v.world.projects.get(&p).map(|p| p.name.clone())).unwrap_or_default();
    // (Tasks that Display leaves out aren't gone.)
    if none && !tickbox_core::look::Only::of(&v.place, v.shown()).is_empty() {
        return Some((w("No tasks fit what Display is set to show.").into(), false));
    }
    let unread = v.groups.iter().any(|g| matches!(g.heading, Heading::Unread(..)));
    Some(match &v.place {
        Place::Filter(id) if none && !unread => (say!("No tasks match “{}”.", v.shown().filters.get(id).map(|f| f.query.clone()).unwrap_or_default()), false),
        Place::Mine if none => (w("Nothing is assigned to you.").into(), false),
        Place::Inbox if none && !may => (w("Nothing in the Inbox.").into(), false),
        Place::Inbox if none => (w("Nothing in the Inbox. Press ⌘N to add a task.").into(), true),
        Place::Today if none => (w("Nothing left for today.").into(), true),
        Place::Upcoming if none && v.from.is_none() => (w("Nothing planned. Give a task a date and it shows here.").into(), true),
        // (Todoist doesn't send what is in an archived project.)
        Place::Project(p) if none && v.world.projects.get(p).is_some_and(|p| p.archived) => (say!("This computer has no tasks of {}.", name), false),
        Place::Project(_) if none && !may => (say!("No tasks in {}.", name), false),
        Place::Project(_) if none => (say!("No tasks in {}. Press ⌘N to add one.", name), true),
        Place::Label(l) if none => (say!("No tasks have the label “{}”.", l), true),
        Place::Completed if none && !v.older.busy && v.older.trouble.is_none() => (w("Nothing completed yet.").into(), false),
        Place::Labels if v.lines.is_empty() => (w("No labels. New Label… makes one.").into(), false),
        Place::Archived if v.lines.is_empty() && !v.older.busy => (w("No archived projects.").into(), false),
        Place::Activity => return crate::log::empty(v).map(|t| (t.into(), false)),
        Place::Notices if v.lines.is_empty() => (w("No notifications.").into(), false),
        Place::Search(t) if t.trim().is_empty() => (w("Type a word from a title, a description, a comment or a name.").into(), false),
        Place::Search(t) if v.lines.is_empty() => (say!("Nothing found for “{}”.", t.trim()), false),
        _ => return None,
    })
}

fn icon(p: &Place) -> &'static str {
    match p {
        Place::Search(_) => "query",
        Place::Upcoming => "calendar",
        Place::Archived => "archive",
        Place::Completed => "todo-done",
        Place::Filter(_) => "query",
        Place::Mine => "people",
        Place::Activity => "activity",
        Place::Notices => "notifications",
        _ => "todo",
    }
}

/// An empty place: what it says, and a button for what helps.
pub fn nothing(v: &Main, cx: &mut Cx<Main>) -> Option<Element> {
    // (A list says under a query what is wrong with it. A board has no line
    // for that.)
    let unread = match &v.groups[..] {
        [Group { heading: Heading::Unread(query, fault), .. }] if v.is_board() && v.adding.is_none() => Some((query.trim(), words::fault(fault))),
        _ => None,
    };
    let (mut e, new) = match unread {
        Some(("", why)) => (EmptyState::new(why), false),
        Some((query, why)) => (EmptyState::new(query.to_owned()).detail(why), false),
        None => empty(v).map(|(text, new)| (EmptyState::new(text), new))?,
    };
    e = e.icon(icon(&v.place));
    if new && v.may_add() && v.account.is_some() {
        e = e.action(w("New Task"), crate::view::does(cx, "new"));
    } else if v.place_is_search() && !v.found_done && !v.lines_text().is_empty() {
        e = e.action(w("Search Completed Tasks"), crate::view::does(cx, "show-completed"));
    } else if !tickbox_core::look::Only::of(&v.place, v.shown()).is_empty() {
        e = e.action(w("Display…"), crate::view::does(cx, "display"));
    } else if matches!(v.place, Place::Filter(_)) && !v.read_only() {
        e = e.action(w("Edit Filter…"), crate::view::does(cx, "edit-filter"));
    } else if v.place == Place::Labels && !v.read_only() {
        e = e.action(w("New Label…"), crate::view::does(cx, "new-label"));
    }
    Some(e.into_element())
}

pub fn view(v: &mut Main, wide: f32, cx: &mut Cx<Main>) -> Element {
    if v.scale != cx.scale_factor() {
        v.scale = cx.scale_factor();
        lay(v, false);
    }
    let beside = px(v.margin);
    let week = (v.place == Place::Upcoming).then(|| week(v, cx));
    // (The last row goes before the place says that it is empty.)
    let nothing = if v.slide.is_none() { nothing(v, cx) } else { None };
    let body = match nothing {
        Some(e) => e,
        None if v.is_table() => crate::table::view(v, wide, cx),
        None => rows(v, cx),
    };
    let bar = (v.place == Place::Activity && v.account.is_some() && v.shown().limits.activity)
        .then(|| [div().w_full().flex_shrink_0().px(beside).child(crate::log::bar(v, cx)).into_element(), crate::log::rule()]);
    div().size_full().flex().flex_col().children(week).children(bar.into_iter().flatten()).child(div().flex_1().min_h_0().child(body)).into_element()
}

impl Main {
    fn lines_text(&self) -> &str {
        match &self.place {
            Place::Search(t) => t.trim(),
            _ => "",
        }
    }
}

fn rows(v: &mut Main, cx: &mut Cx<Main>) -> Element {
    let tops = v.slide.as_ref().map_or(&v.tops, |s| &s.at.tops).clone();
    let rows =
        olo_kit::sized_rows(tops.clone(), move |near| near.map(|i| olo_kit::view_canvas::<Main>(move |v, g, b| paint(v, g, b, i)).key_by::<Main>(move |v| line_key(v, i)).id(i).w_full()).collect())
            .row_key_by::<Main>(line_key)
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .top(px(PAD));
    let entry_at = v.lines.iter().enumerate().find_map(|(i, l)| if let Line::Entry(d) = l { Some((i, *d)) } else { None });
    // (The names offered under the new-task line need room to stand in.)
    let names = entry_at.zip(v.names.as_ref()).map(|((i, _), n)| span(v, i).1 + n.high() + PAD).unwrap_or_default();
    // (While rows make room, there is enough for how they stand and for how
    // they will: what is brought into view can be scrolled to at once.)
    let foot = |tops: &[f32]| tops.last().copied().unwrap_or(0.0);
    let high = (foot(&tops).max(foot(&v.tops)) + 2.0 * PAD).max(names);
    let gone = v.slide.as_ref().map(|s| s.at.gone.clone()).unwrap_or_default().into_iter().enumerate().filter(|(_, (_, high))| *high > 0.0).map(|(n, (top, high))| {
        olo_kit::view_canvas::<Main>(move |v, g, b| paint_gone(v, g, b, n))
            .key_by::<Main>(move |v| style::key((n, v.slide.as_ref().map(|s| s.far.to_bits()))))
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .top(px(PAD + top))
            .h(px(high))
    });
    // (The room beside the rows is the list's too: a click there is one
    // beside them, and it scrolls.)
    let whole = div()
        .relative()
        .w_full()
        .h(px(high))
        .min_h_full()
        .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| press(v, e, cx)))
        .on_mouse_down(MouseButton::Right, cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| menu(v, e, cx)))
        .on_mouse_move(cx.listener(|v: &mut Main, e: &MouseMoveEvent, cx| {
            let at = line_under(v, e.position);
            let over = at.map(|l| l.0);
            let circle = at.is_some_and(|(i, x, _)| matches!(v.lines.get(i), Some(Line::Task(it)) if on_circle(it, x)));
            let part = at.and_then(|(i, x, y)| match v.lines.get(i) {
                Some(Line::Task(it)) => on_part(v, it, x, y),
                Some(l) => on_about(v, l, i, x, y).then_some(Part::About),
                None => None,
            });
            if (v.hover, v.on_circle, v.on_part) != (over, circle, part) && e.pressed_button.is_none() {
                (v.hover, v.on_circle, v.on_part) = (over, circle, part);
                cx.invalidate();
            }
        }))
        .on_hover(cx.listener(|v: &mut Main, on: &bool, cx| {
            if !on && v.hover.take().is_some() {
                cx.invalidate();
            }
        }));
    let mut inner = div().absolute().top(px(0.0)).bottom(px(0.0)).left(px(v.margin)).right(px(v.margin)).child(canvas(olo_kit::review::own_grid).absolute().inset_0()).children(gone).child(rows);
    if let Some((i, depth)) = entry_at {
        let (top, foot) = span(v, i);
        // (While it opens, as much of it shows as there is room for.)
        let line = entry(v, depth, cx).absolute().left(px(0.0)).right(px(0.0)).top(px(0.0)).h(px(v.tops[i + 1] - v.tops[i]));
        let room = div().absolute().left(px(0.0)).right(px(0.0)).top(px(top)).h(px(foot - top)).child(line);
        inner = inner.child(if v.slide.is_some() { room.overflow_hidden() } else { room });
        if let Some(n) = &v.names {
            let pick = cx.listener(|v: &mut Main, i: &usize, cx| v.take_name(*i, cx));
            inner = inner.child(div().absolute().left(px(TEXT_X + INDENT * depth as f32)).top(px(foot - 2.0)).child(n.view(260.0, pick)));
        }
    }
    if let Some((id, title)) = &v.renaming
        && let Some(i) = v.lines.iter().position(|l| l.id() == Some(id))
    {
        let two = matches!(&v.lines[i], Line::Task(t) if !t.facts.is_empty());
        let (top, left) = (span(v, i).0 + if two { sized().first() } else { sized().row() / 2.0 } - m::CONTROL_HEIGHT / 2.0, TEXT_X + INDENT * v.lines[i].depth() as f32);
        inner = inner.child(renamed(title, cx).absolute().left(px(left)).right(px(CHECK_X)).top(px(top)).h(px(m::CONTROL_HEIGHT)));
        let from = -f32::from(v.scroll.offset().y);
        if let Some(n) = &title.names
            && let Some(y) = n.beside((top, top + m::CONTROL_HEIGHT), (from, from + f32::from(v.scroll.bounds().size.height)))
        {
            let pick = cx.listener(|v: &mut Main, i: &usize, cx| v.take_title_name(Which::Own, *i, cx));
            inner = inner.child(div().absolute().left(px(left)).top(px(y)).child(n.view(260.0, pick)));
        }
    }
    // Where a drag would drop.
    let foot = v.drag.as_ref().filter(|d| d.at.is_some()).and_then(|d| d.to.clone());
    let line = match &foot {
        Some(Drop::Slot { line, depth, .. }) => Some((span(v, *line).0, TEXT_X - CHECK - 10.0 + INDENT * *depth as f32)),
        Some(Drop::Today { line, .. }) => Some((span(v, *line).0, CHECK_X)),
        _ => None,
    };
    if let Some((y, x)) = line {
        inner = inner.child(
            canvas(|g, b| {
                let p = theme::palette();
                let r = style::snap_centred(g, b.center(), f32::from(b.size.width), 2.0);
                style::fill_rect(g, r, style::c(p.control_highlight));
            })
            .absolute()
            .left(px(x))
            .right(px(CHECK_X))
            .top(px((y - 2.0).max(0.0)))
            .h(px(4.0)),
        );
    }
    if let Some(Drop::Into(_, i)) = &foot {
        let (a, b) = span(v, *i);
        inner = inner.child(
            canvas(|g, b| {
                let p = theme::palette();
                let b = style::snap(g, b);
                style::frame_rect(g, b, style::c(p.control_highlight));
            })
            .absolute()
            .left(px(CHECK_X - 6.0))
            .right(px(CHECK_X - 6.0))
            .top(px(a + 2.0))
            .h(px(b - a - 2.0)),
        );
    }
    let scroll = v.scroll.clone();
    let list = ScrollView::new(&v.scroll).border(false).auto_hide(true).child(whole.child(inner));
    let mut out = div().relative().size_full().on_scroll_of(&scroll, cx.listener(|v: &mut Main, _: &Point<Pixels>, cx| scrolled(v, cx))).child(list);
    // (While a task of Today is dragged, the foot of the list is tomorrow.)
    if v.place == Place::Today && v.drag.as_ref().is_some_and(|d| d.at.is_some()) {
        let (on, from) = (foot == Some(Drop::Tomorrow), v.margin + TEXT_X);
        out = out.child(
            canvas(move |g, b| {
                let p = theme::palette();
                let b = style::snap(g, b);
                style::fill_rect(g, b, style::c(if on { p.list_selected_background } else { p.panel_background }));
                style::hline(g, b.left(), b.right(), b.top(), marks::line(&p));
                let ink = style::c(if on { p.list_selected_item_text } else { p.panel_text });
                style::label(g, b.left() + px(from), b.center().y, style::Align::Left, w("Tomorrow"), sized().plain(), marks::plain(), ink);
            })
            .paint_key(on as u64)
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .h(px(sized().row())),
        );
    }
    out.into_element()
}

/// Completed: the older ones are fetched as their place comes near.
fn scrolled(v: &mut Main, cx: &mut Cx<Main>) {
    let left = f32::from(v.scroll.max_offset().height) + f32::from(v.scroll.offset().y);
    if v.place == Place::Activity && left < 400.0 {
        crate::log::near_end(v, cx);
        return;
    }
    if v.place != Place::Completed && !(v.place_is_search() && v.found_done) || v.older.trouble.is_some() {
        return;
    }
    if left < 400.0 {
        reach(v, cx);
    }
}

/// The field a title is changed in, in its row or its cell.
pub fn renamed(title: &crate::quick::Title, cx: &mut Cx<Main>) -> olo_kit::Element {
    div()
        .child(title.view((marks::plain(), sized().plain()), true, cx))
        .capture_key_down(cx.listener(|v: &mut Main, e: &KeyDownEvent, cx| v.title_key(Which::Own, e, cx)))
        .on_mouse_up(MouseButton::Left, cx.listener(|v: &mut Main, _: &MouseUpEvent, cx| v.unread_title_word(Which::Own, cx)))
}

/// The line a new task is typed in, and what it read below it.
fn entry(v: &Main, depth: usize, cx: &mut Cx<Main>) -> olo_kit::Element {
    let facts = typed_facts(v);
    let p4 = v.typed.priority.map_or(4, |a| 5 - a);
    let x = INDENT * depth as f32;
    let key = style::key((&facts, p4, depth));
    let two = !facts.is_empty();
    let face = canvas(move |g, b| {
        let p = theme::palette();
        let b = style::snap(g, b);
        let cy = if two { b.top() + px(sized().first()) } else { b.center().y };
        marks::check(g, point(b.left() + px(CHECK_X + CHECK / 2.0 + x), cy), CHECK, p4, false, p.document_background, &p);
        marks::second_line(g, &facts, b.left() + px(TEXT_X + x), b.right() - px(CHECK_X), b.top() + px(sized().second()), p.document_background, &p, None);
        style::hline_above(g, b.left() + px(CHECK_X), b.right() - px(CHECK_X), b.bottom(), marks::rule(&p));
    })
    .paint_key(key)
    .absolute()
    .inset_0();
    let hint = v
        .entry
        .read(cx)
        .text()
        .is_empty()
        .then(|| div().absolute().inset_0().flex().flex_row().items_center().child(StringView::new(w("Task, “fri 9:00”, #project, @label, p1")).size(sized().plain()).dim(true).cut(true)));
    let top = if two { sized().first() } else { sized().row() / 2.0 } - m::CONTROL_HEIGHT / 2.0;
    div().child(face).child(
        div()
            .absolute()
            .left(px(TEXT_X + x))
            .right(px(CHECK_X))
            .top(px(top))
            .h(px(m::CONTROL_HEIGHT))
            .children(hint)
            .child(div().absolute().inset_0().children(v.understood(cx)).child(&v.entry))
            .capture_key_down(cx.listener(name_key))
            // (A click on a word that was read makes it an ordinary one.)
            .on_mouse_up(MouseButton::Left, cx.listener(|v: &mut Main, _: &MouseUpEvent, cx| v.unread_word(cx))),
    )
}

/// A key in the new-task line while names are offered under it.
pub fn name_key(v: &mut Main, e: &KeyDownEvent, cx: &mut Cx<Main>) {
    let k = e.keystroke.key.as_str();
    match v.names.as_mut() {
        Some(_) if k == "escape" => v.names = None,
        Some(n) => match n.key(k) {
            Some(Some(i)) => v.take_name(i, cx),
            Some(None) => {}
            None => return,
        },
        None => return,
    }
    cx.stop_propagation();
    cx.invalidate();
}

/// The seven days Upcoming begins with; a click goes to one.
fn week(v: &Main, cx: &mut Cx<Main>) -> Element {
    let first = v.from.unwrap_or_else(|| v.now.date());
    let today = v.now.date();
    let days: Vec<(Date, bool)> = (0..7).map(|n| plus(first, n)).map(|d| (d, v.groups.iter().any(|g| g.heading == Heading::Day(d) && !g.rows.is_empty()))).collect();
    let (key, beside) = (style::key((&days, today, v.margin.to_bits())), v.margin);
    // (As wide as the list below it.)
    let within = move |b: Bounds<Pixels>| Bounds { origin: point(b.left() + px(beside), b.top()), size: size(b.size.width - px(2.0 * beside), b.size.height) };
    let paint = canvas(move |g, b| {
        let p = theme::palette();
        olo_kit::review::own_grid(g, b);
        style::hline_above(g, b.left(), b.right(), b.bottom(), marks::rule(&p));
        let (b, z) = (style::snap(g, within(b)), sized());
        let step = (f32::from(b.size.width) - 2.0 * CHECK_X) / 7.0;
        for (n, (d, has)) in days.iter().enumerate() {
            let x = b.left() + px(CHECK_X + step * (n as f32 + 0.5));
            let weekday = olo_kit::clock::weekday_name(tickbox_core::when::weekday(*d) as u8 - 1, true);
            let here = *d == today;
            style::label(g, x, b.top() + px(z.grown(12.0, 0.75)), style::Align::Center, weekday, z.small(), marks::plain(), style::secondary_text(&p));
            if here {
                marks::today(g, point(x, b.top() + px(z.grown(27.0, 2.0))), &d.day().to_string(), &p);
            } else {
                style::label(g, x, b.top() + px(z.grown(27.0, 2.0)), style::Align::Center, d.day().to_string(), sized().plain(), marks::plain(), style::c(p.document_text));
            }
            if *has {
                marks::disc(g, point(x, b.top() + px(z.grown(41.0, 3.0))), 4.0, style::secondary_text(&p));
            }
            let cell = Bounds { origin: point(b.left() + px(CHECK_X + step * n as f32), b.top()), size: size(px(step), b.size.height) };
            g.agent(agent::Node::button(words::day_in_full(*d, today), cell));
        }
    })
    .paint_key(key)
    .size_full();
    let area = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
    let seen = area.clone();
    div()
        .w_full()
        .h(px(sized().week()))
        .flex_shrink_0()
        .relative()
        .child(paint)
        .child(canvas(move |_, b| seen.set(b)).absolute().inset_0())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v: &mut Main, e: &MouseDownEvent, cx| {
                let b: Bounds<Pixels> = within(area.get());
                let step = (f32::from(b.size.width) - 2.0 * CHECK_X) / 7.0;
                let n = ((f32::from(e.position.x - b.left()) - CHECK_X) / step).floor();
                if (0.0..7.0).contains(&n) {
                    reveal_heading(v, &Heading::Day(plus(first, n as i32)), cx);
                    cx.invalidate();
                }
            }),
        )
        .on_scroll_wheel(cx.listener(crate::sweep::swept))
        .into_element()
}

/// Whether a point `x` from the left of a line whose words at the right
/// are `words` (the last first) is on one of them.
pub fn at_right(v: &Main, x: f32, words: &[olo_kit::SharedString]) -> Option<usize> {
    let mut end = sheet(v).1 - CHECK_X;
    for (i, w) in words.iter().enumerate() {
        let wide = style::text_width_app(w, sized().plain(), &marks::plain());
        if x <= end + 6.0 && x >= end - wide - 6.0 {
            return Some(i);
        }
        end -= wide + m::SPACING + 4.0;
    }
    None
}

fn press(v: &mut Main, e: &MouseDownEvent, cx: &mut Cx<Main>) {
    // (A click beside the line: an empty one goes, words stay in it.)
    let typing = v.adding.is_some() && !v.entry.read(cx).text().trim().is_empty();
    let hit = line_under(v, e.position);
    if let Some((i, ..)) = hit
        && matches!(v.lines[i], Line::Entry(_))
    {
        return;
    }
    if v.renaming.is_some() {
        v.renamed(cx);
    }
    if let Some((i, ..)) = hit {
        v.on_row = v.lines[..i].iter().filter(|l| l.id().is_some()).count();
    }
    let line = hit.map(|(i, x, y)| (v.lines[i].clone(), x, y));
    if v.adding.is_some() && !typing {
        v.adding = None;
        v.rework(cx);
    }
    v.focus.focus(cx);
    let Some((line, x, y)) = line else {
        v.on = None;
        cx.invalidate();
        return;
    };
    if let (Some((i, ..)), Line::Heading { of: Heading::Section(id), .. }) = (hit, &line)
        && on_about(v, &line, i, x, y)
    {
        _ = v.command(&format!("section-describe:{id}"), cx);
        return;
    }
    let part = if let Line::Task(it) = &line { on_part(v, it, x, y) } else { None };
    if let (Some(Part::Subtasks), Line::Task(it)) = (part, &line)
        && !with_command(&e.modifiers)
        && !e.modifiers.shift
    {
        v.fold(&it.row.task.id.clone(), !it.row.folded, cx);
        return;
    }
    press_line(v, line, x, e.position, cx);
    if let Some(d) = &mut v.drag {
        d.date = part == Some(Part::Date);
    }
}

/// What the section of a heading is about.
pub fn about_words(v: &Main, h: &Heading) -> String {
    let Heading::Section(id) = h else { return String::new() };
    v.world.sections.get(id).map(|s| marks::gist(&s.description)).unwrap_or_default()
}

/// The middle of that line, over the foot of the heading.
fn about_level(foot: Pixels) -> Pixels {
    foot - px((marks::about_high() / 2.0).round() + 5.0)
}

/// Whether a click on what a section is about changes it.
fn about_opens(v: &Main) -> bool {
    v.project().is_some_and(|p| v.may_change(&p))
}

/// Whether a point in line `i` is on what its section is about.
fn on_about(v: &Main, line: &Line, i: usize, x: f32, y: f32) -> bool {
    let Line::Heading { about, .. } = line else { return false };
    let (top, foot) = rest(v, i);
    !about.is_empty() && about_opens(v) && y >= foot - top - marks::about_high() - 5.0 && (CHECK_X..=(CHECK_X + marks::about_wide(about)).min(sheet(v).1 - CHECK_X)).contains(&x)
}

/// Whether `x` from a row's left is on the circle that completes it.
fn on_circle(it: &Item, x: f32) -> bool {
    let left = CHECK_X + INDENT * it.row.depth.min(5) as f32;
    !it.row.task.uncompletable() && (left - 4.0..=left + CHECK + 5.0).contains(&x)
}

/// A click on a line, `x` from its left.
pub fn press_line(v: &mut Main, line: Line, x: f32, at: Point<Pixels>, cx: &mut Cx<Main>) {
    let keys = cx.modifiers();
    match line {
        Line::Task(it) => {
            let id = it.row.task.id.clone();
            let shift = INDENT * it.row.depth.min(5) as f32;
            if it.row.folds && (CHECK_X + shift - 16.0..CHECK_X + shift - 1.0).contains(&x) {
                v.fold(&id, !it.row.folded, cx);
                return;
            }
            if on_circle(&it, x) {
                v.on = Some(id.clone());
                v.check(&id, cx);
                cx.invalidate();
                return;
            }
            if with_command(&keys) || keys.shift {
                v.choose(&id, keys.shift, cx);
                return;
            }
            // (Opened when the button is let go: until then it may be the
            // beginning of a drag.)
            let ids = if v.chosen.contains(&id) { v.chosen.clone() } else { vec![id.clone()] };
            v.on = Some(id);
            v.drag = Some(Drag::new(ids, at, it.row.depth));
            cx.invalidate();
        }
        Line::Heading { of: Heading::Overdue, .. } if at_right(v, x, &[w("Reschedule")]).is_some() => {
            v.pressed_at = v.lines.iter().position(|l| matches!(l, Line::Heading { of: Heading::Overdue, .. })).map(|i| {
                let (b, (top, foot), (left, wide)) = (scroller(v).bounds(), span(v, i), sheet(v));
                let word = style::text_width_app(&w("Reschedule"), sized().plain(), &marks::plain());
                Bounds { origin: point(left + px(wide - CHECK_X - word), b.top() + scroller(v).offset().y + px(top)), size: size(px(word), px(foot - top)) }
            });
            _ = v.command("reschedule", cx);
            v.pressed_at = None;
        }
        Line::Heading { of: Heading::News, .. } if at_right(v, x, &[w("Mark All as Read")]).is_some() => _ = v.command("notice-all", cx),
        Line::Event(e) => crate::log::press_event(v, &e, cx),
        Line::Notice(n) => crate::log::press_notice(v, &n, x, cx),
        Line::Heading { of: Heading::Section(id), folded, .. } => {
            if x > sheet(v).1 - CHECK_X - 18.0 {
                section_menu(v, &id, at, cx);
            } else {
                v.fold(&id, !folded, cx);
            }
        }
        Line::New(Heading::Labels) => _ = v.command("new-label", cx),
        Line::New(Heading::Filters) => _ = v.command("new-filter", cx),
        Line::New(Heading::TeamFilters(t)) => _ = v.command(&format!("team-filter:{t}"), cx),
        Line::New(h) => v.add_at(&format!("end:{}", crate::win::heading_word(&h)), cx),
        Line::Mine(_) => v.go(Place::Mine, cx),
        Line::Filter { id, .. } => v.go(Place::Filter(id), cx),
        Line::Found(n, _) => match n {
            Named::Project(id, _) => {
                let to = if v.world.inbox() == Some(&id) { Place::Inbox } else { Place::Project(id) };
                v.go(to, cx);
            }
            Named::Section(id, ..) => _ = section_command(v, "show", &id, cx),
            Named::Label(name) => v.go(Place::Label(name), cx),
            Named::Filter(id, _) => v.go(Place::Filter(id), cx),
            Named::Comment(_, Some(t), _, _) => card::open(v, &t, cx),
            Named::Comment(_, None, Some(p), _) => _ = card::comments(v, &p, cx),
            Named::Comment(..) => {}
        },
        Line::Label { name, .. } => v.go(Place::Label(name), cx),
        Line::Archived { id, .. } => {
            if at_right(v, x, &[w("Unarchive")]).is_some()
                && !v.read_only()
                && let Some(p) = v.shown().projects.get(&id)
            {
                let step = edit::archive_project(v.shown(), p, false);
                v.change(step, After::Step, cx);
            }
        }
        Line::Change { seq, waits, .. } => {
            let words = if waits { vec![w("Discard Change")] } else { vec![w("Discard Change"), w("Retry")] };
            match at_right(v, x, &words) {
                Some(0) => ask_discard(seq, cx),
                Some(1) => _ = v.command(&format!("retry:{seq}"), cx),
                _ => {}
            }
        }
        Line::Lost { kind, id, name } => match at_right(v, x, &[w("Remove"), w("Copy as Text")]) {
            Some(0) => {
                let to = cx.messenger();
                olo_kit::widgets::open_alert(
                    cx,
                    &w("Remove"),
                    "warning",
                    &say!("Remove “{}” from this computer? Todoist no longer has it, so this is the last copy.", name),
                    &[&w("Cancel"), &w("Remove")],
                    move |c, _| {
                        if *c == Some(1) {
                            to.send(Msg::Command(format!("forget:{kind}:{id}")));
                        }
                    },
                );
            }
            Some(1) => {
                if let Some(l) = v.book.lost.iter().find(|l| l.id == id) {
                    let text = if l.description.is_empty() { l.name.clone() } else { format!("{}\n{}", l.name, l.description) };
                    crate::view::copy(text);
                }
            }
            _ => {}
        },
        Line::Say { does: Some((word, command)), .. } => {
            if at_right(v, x, &[word.into()]).is_some() {
                _ = v.command(command, cx);
            }
        }
        _ => {}
    }
}

/// Asks before a change that never reached Todoist is thrown away.
pub fn ask_discard(seq: i64, cx: &mut Cx<Main>) {
    let to = cx.messenger();
    olo_kit::widgets::open_alert(
        cx,
        &w("Discard Change"),
        "warning",
        &w("Discard this change? Todoist never gets it, and this can't be undone."),
        &[&w("Cancel"), &w("Discard Change")],
        move |c, _| {
            if *c == Some(1) {
                to.send(Msg::Command(format!("discard:{seq}")));
            }
        },
    );
}

fn menu(v: &mut Main, e: &MouseDownEvent, cx: &mut Cx<Main>) {
    let Some((i, ..)) = line_under(v, e.position) else { return };
    v.focus.focus(cx);
    match v.lines[i].clone() {
        Line::Task(it) => v.task_menu(&it.row.task.id, e.position, cx),
        Line::Heading { of: Heading::Section(id), .. } => section_menu(v, &id, e.position, cx),
        Line::Label { name, .. } => crate::side::label_menu(v, &name, e.position, cx),
        Line::Filter { id, .. } => crate::side::filter_menu(v, &id, e.position, cx),
        Line::Notice(n) => crate::log::notice_menu(v, &n, e.position, cx),
        _ => {}
    }
}

/// A section's commands, for its heading here and on the board.
pub fn section_menu(v: &mut Main, id: &Id, at: Point<Pixels>, cx: &mut Cx<Main>) {
    let Some(s) = v.shown().sections.get(id) else { return };
    let may = v.may_change(&s.project);
    let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english).enabled(may);
    let all = v.shown().sections_of(&s.project);
    let n = all.iter().position(|x| x.id == *id).unwrap_or(0);
    let mut menu = add(Menu::new(w("Section")), "New Task", "add");
    menu = add(menu, "Edit…", "edit").separator();
    menu = add(menu, "Move Up", "up").enabled(may && n > 0);
    menu = add(menu, "Move Down", "down").enabled(may && n + 1 < all.len());
    menu = add(menu, "Move to Project…", "move").separator();
    menu = add(menu, "Duplicate", "duplicate");
    menu = add(menu, "Copy Link", "link").enabled(true);
    menu = add(menu, "Archive", "archive").separator();
    menu = add(menu, "Delete…", "delete");
    let (view, id) = (cx.view_ref(), id.clone());
    olo_kit::menu::context_menu(cx, menu, at, move |cmd, cx| {
        let command = format!("section-{cmd}:{id}");
        view.update(cx, move |v: &mut Main, cx| _ = v.command(&command, cx));
    });
}

/// The section commands of that menu, and of agents.
pub fn section_command(v: &mut Main, name: &str, id: &str, cx: &mut Cx<Main>) -> bool {
    let id = v.book.now(id);
    let Some(s) = v.shown().sections.get(&id).cloned() else { return false };
    if name == "link" {
        crate::view::copy(acts::address("section", &id));
        return true;
    }
    if name == "show" {
        let to = if v.shown().inbox() == Some(&s.project) { Place::Inbox } else { Place::Project(s.project.clone()) };
        v.go(to, cx);
        reveal_heading(v, &Heading::Section(id), cx);
        return true;
    }
    if !v.may_change(&s.project) {
        return false;
    }
    let at = v.shown().sections_of(&s.project).iter().position(|x| x.id == id).unwrap_or(0);
    let step = match name {
        "add" => {
            v.add_at(&format!("end:{id}"), cx);
            return true;
        }
        "edit" | "describe" => {
            crate::forms::section(v, &s.project, Some(id), name == "describe", cx);
            return true;
        }
        "up" if at > 0 => edit::place_section(v.shown(), &s, at - 1),
        "down" => edit::place_section(v.shown(), &s, at + 1),
        "move" => {
            crate::pick::move_section(v, &id, cx);
            return true;
        }
        "duplicate" => edit::duplicate_section(v.shown(), &s, &say!("Copy of {}", s.name)).0,
        "archive" => edit::archive_section(&s),
        "delete" => {
            let n = v.shown().tasks.values().filter(|t| t.section.as_ref() == Some(&id)).count();
            let mut what = say!("Delete the section “{}”?", s.name);
            if n > 0 {
                what = format!("{what} {}", count(n, "Its task goes too.", "Its {n} tasks go too."));
            }
            what = format!("{what} {}", w("This can't be undone."));
            v.ask(&w("Delete"), &what, &w("Delete"), edit::delete_section(&id), After::Step, cx);
            return true;
        }
        _ => return false,
    };
    v.change(step, After::Step, cx);
    true
}

/// The pointer moved with the button down.
pub fn moved(v: &mut Main, e: &MouseMoveEvent, cx: &mut Cx<Main>) {
    let Some(d) = &mut v.drag else { return };
    if e.pressed_button != Some(MouseButton::Left) {
        v.drag = None;
        cx.invalidate();
        return;
    }
    if d.at.is_none() {
        let (dx, dy) = (f32::from(e.position.x - d.from.x).abs(), f32::from(e.position.y - d.from.y).abs());
        if dx.max(dy) < 5.0 {
            return;
        }
        // (What can't be changed isn't picked up.)
        let ids = d.ids.clone();
        if ids.iter().any(|i| v.shown().tasks.get(i).is_none_or(|t| !v.may_change(&t.project))) {
            v.drag = None;
            return;
        }
        // (Whatever still moved is there now.)
        v.slide = None;
    }
    let to = aim(v, e.position);
    let over_list = scroller(v).bounds().contains(&e.position);
    let sorted = to.is_none() && over_list && !v.place.by_hand(&v.world) && v.place != Place::Upcoming;
    let how = sorted.then(|| say!("Sorted by {}. Choose Manual in Display to reorder.", v.sorted_by()));
    let Some(d) = &mut v.drag else { return };
    d.at = Some(e.position);
    d.to = to;
    if let Some(how) = how
        && !std::mem::replace(&mut d.said, true)
    {
        let at = Bounds { origin: e.position, size: size(px(1.0), px(18.0)) };
        olo_kit::tip::show_now(cx, "sorted", how, at);
    }
    edge(v, cx);
    cx.invalidate();
}

/// Near the list's top or foot, a drag scrolls it.
fn edge(v: &mut Main, cx: &mut Cx<Main>) {
    let b = scroller(v).bounds();
    let Some(d) = &mut v.drag else { return };
    let Some(at) = d.at.filter(|at| b.contains(at)) else { return };
    let (up, down) = (f32::from(at.y - b.top()), f32::from(b.bottom() - at.y));
    let foot = if v.place == Place::Today { sized().row() } else { 0.0 };
    let by = if up < 24.0 {
        8.0
    } else if (foot..24.0 + foot).contains(&down) {
        -8.0
    } else {
        return;
    };
    if std::mem::replace(&mut d.scrolls, true) {
        return;
    }
    cx.after_do(Duration::from_millis(16), move |v: &mut Main, cx| {
        let Some(d) = &mut v.drag else { return };
        d.scrolls = false;
        let Some(at) = d.at else { return };
        let s = scroller(v);
        let least = -f32::from(s.max_offset().height);
        let was = f32::from(s.offset().y);
        let y = (was + by).clamp(least, 0.0);
        if y != was {
            s.set_offset(cx, point(s.offset().x, px(y)));
            let to = aim(v, at);
            if let Some(d) = &mut v.drag {
                d.to = to;
            }
            edge(v, cx);
            cx.invalidate();
        }
    });
}

/// Where the dragged tasks would go from here.
fn aim(v: &Main, at: Point<Pixels>) -> Option<Drop> {
    let d = v.drag.as_ref()?;
    if let Some(p) = crate::side::place_at(v, at) {
        return match p {
            Place::Project(ref id) if v.may_change(id) => Some(Drop::Place(p)),
            Place::Inbox | Place::Today | Place::Label(_) => Some(Drop::Place(p)),
            _ => None,
        };
    }
    let b = scroller(v).bounds();
    if !b.contains(&at) || v.is_board() {
        return None;
    }
    if v.place == Place::Today && !v.is_table() && at.y > b.bottom() - px(sized().row()) {
        return Some(Drop::Tomorrow);
    }
    let (i, _, y) = line_at(v, at).unwrap_or((v.lines.len().checked_sub(1)?, 0.0, f32::MAX));
    let tall = v.tops[i + 1] - v.tops[i];
    let heading = |k: usize| v.lines[..k].iter().rev().find_map(|l| if let Line::Heading { of, .. } = l { Some(of.clone()) } else { None });
    if !v.place.by_hand(&v.world) {
        // (Under another heading, it gets what that one says.)
        let k = v.lines[..=i].iter().rposition(|l| matches!(l, Line::Heading { .. }))?;
        let h = heading(k + 1)?;
        // (A subtask that shows under its task doesn't stand there itself.)
        let nests = v.place.nests(&v.world);
        let there = |id: &Id| v.groups.iter().any(|g| g.heading == h && g.rows.iter().any(|r| r.task.id == *id && (nests || r.depth == 0)));
        return (gives(&h) && !d.ids.iter().all(there)).then_some(Drop::Into(h, k));
    }
    // The gap the pointer is nearest to: before line `k`.
    let mut k = if y > tall / 2.0 { i + 1 } else { i };
    // (New Task stands last whatever is dropped.)
    if k > 0 && matches!(v.lines[k - 1], Line::New(_)) {
        k -= 1;
    }
    if k == 0 && matches!(v.lines.first(), Some(Line::Heading { .. })) {
        k = 1;
    }
    let mine: HashSet<Id> = d.ids.iter().flat_map(|id| std::iter::once(id.clone()).chain(v.world.under(id))).collect();
    let row = |l: &Line| match l {
        Line::Task(it) if !it.row.task.checked && !mine.contains(&it.row.task.id) => Some((it.row.task.id.clone(), it.row.depth, it.row.folded)),
        _ => None,
    };
    if v.place == Place::Today {
        // (Not between a task and what shows under it.)
        k += v.lines[k..].iter().take_while(|l| l.depth() > 0).count();
    }
    let from = v.lines[..k].iter().rposition(|l| matches!(l, Line::Heading { .. })).map_or(0, |h| h + 1);
    let above = &v.lines[from..k];
    if v.place == Place::Today {
        if heading(k).is_some_and(|h| h == Heading::Overdue) {
            return None;
        }
        return Some(Drop::Today { after: above.iter().rev().filter_map(row).find(|r| r.1 == 0).map(|r| r.0), line: k });
    }
    let last = above.iter().rev().find_map(row);
    let next = v.lines[k..].iter().take_while(|l| matches!(l, Line::Task(_))).find_map(row);
    let most = last.as_ref().map_or(0, |r| if r.2 { r.1 } else { r.1 + 1 }).min(4);
    let least = next.map_or(0, |r| r.1).min(most);
    let moved = (f32::from(at.x - d.from.x) / INDENT).round() as i32;
    let depth = (d.depth as i32 + moved).clamp(least as i32, most as i32) as usize;
    let mut to = match heading(k) {
        Some(Heading::Section(s)) => To::Section(s),
        _ => To::Project(v.project()?),
    };
    let mut after = None;
    for r in above.iter().rev().filter_map(row) {
        if r.1 == depth && after.is_none() {
            after = Some(r.0);
        } else if r.1 < depth {
            to = To::Under(r.0);
            break;
        }
    }
    Some(Drop::Slot { to, after, line: k, depth })
}

/// The button was let go: a click, or a drop.
pub fn release(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(d) = v.drag.take() else { return };
    olo_kit::tip::hide(cx);
    cx.invalidate();
    if d.at.is_none() {
        if v.is_table() && crate::table::pressed(v, cx) {
            return;
        }
        if let Some(id) = v.on.clone().filter(|_| d.date) {
            v.pressed_at = part_of(v, &id, true);
            crate::date::open(v, vec![id], crate::date::What::Date, cx);
            v.pressed_at = None;
            return;
        }
        if let Some(id) = d.ids.first().filter(|_| d.ids.len() == 1).cloned().or(v.on.clone()) {
            card::open(v, &id, cx);
        }
        return;
    }
    let ghost = d.at.map(|at| at + ghost_from()).unwrap_or(d.from);
    let_go(v, &d.ids, d.to, ghost, None, cx);
}

/// A dragged label's top left, from the pointer.
fn ghost_from() -> Point<Pixels> {
    point(px(10.0), px(8.0))
}

/// Tasks that were let go, on their way from under the pointer to where
/// they stand now.
pub struct Dropped {
    pub ids: Vec<Id>,
    /// Where the label's or the card's top left was, in the window.
    pub from: Point<Pixels>,
    /// What was dragged on a board.
    pub card: Option<crate::board::Card>,
    /// The edit is being written: it isn't known yet where they go.
    pub waits: bool,
    /// Since when they are on their way.
    pub since: Option<Instant>,
    /// It is one task, and its place can be seen: it goes there. What else
    /// was dropped fades where it is.
    pub lands: bool,
}

impl Dropped {
    /// How far it is on its way.
    pub fn far(&self) -> f32 {
        motion::eased(self.since.map_or(0.0, |s| motion::progress(s, motion::SLIDE)))
    }
}

/// The open tasks of Today as they stand, but for those that are overdue.
fn day(v: &Main) -> Vec<Id> {
    v.groups.iter().filter(|g| matches!(g.heading, Heading::Day(_))).flat_map(|g| g.own().filter(|r| !r.task.checked).map(|r| r.task.id.clone())).collect()
}

/// Where a task goes that changes places with the one above it, or the one
/// below. None where there is none, and where the order isn't by hand.
pub fn beside(v: &Main, id: &Id, up: bool) -> Option<Drop> {
    if v.card.is_some() || v.is_calendar() || !v.place.by_hand(&v.world) {
        return None;
    }
    let today = v.place == Place::Today;
    let to = To::of(v.shown().tasks.get(id)?);
    let all: Vec<Id> = if today { day(v) } else { to.holds(v.shown()).iter().filter(|t| !t.checked).map(|t| t.id.clone()).collect() };
    let at = all.iter().position(|x| x == id)?;
    let after = if up {
        let above = at.checked_sub(1)?;
        above.checked_sub(1).map(|i| all[i].clone())
    } else {
        Some(all.get(at + 1)?.clone())
    };
    // (The line and how deep are for what a drag draws.)
    Some(if today { Drop::Today { after, line: 0 } } else { Drop::Slot { to, after, line: 0, depth: 0 } })
}

/// Drops what was dragged. What goes nowhere returns to where it was.
pub fn let_go(v: &mut Main, ids: &[Id], to: Option<Drop>, from: Point<Pixels>, card: Option<crate::board::Card>, cx: &mut Cx<Main>) {
    v.dropped = motion::moves().then(|| Dropped { ids: ids.to_vec(), from, card, waits: false, since: None, lands: false });
    // (What the pointer was on may be another row now.)
    (v.hover, v.board.hover) = (None, None);
    if let Some(to) = to {
        drop_on(v, ids, to, cx);
    }
    if v.dropped.as_ref().is_some_and(|d| !d.waits) {
        land(v);
    }
}

/// The list is as the drop made it: what was dropped goes to its place.
pub fn land(v: &mut Main) {
    let Some(d) = v.dropped.as_ref().filter(|d| d.since.is_none()) else { return };
    let seen = |id: &Id| if d.card.is_some() { crate::board::place_of(v, id).is_some() } else { title_at(v, id).is_some() };
    let lands = d.ids.len() == 1 && seen(&v.book.now(&d.ids[0]));
    if let Some(d) = &mut v.dropped {
        (d.since, d.lands) = (Some(Instant::now()), lands);
    }
}

/// Whether a task is on its way to its row, which is without its title (a
/// board without its card) until it is there: nobody sees it twice.
pub fn lands(v: &Main, id: &Id) -> bool {
    v.dropped.as_ref().is_some_and(|d| d.lands && v.book.now(&d.ids[0]) == *id)
}

/// Whether a task is in the person's hand, or was a moment ago.
pub fn held(v: &Main, id: &Id) -> bool {
    v.drag.as_ref().is_some_and(|d| d.at.is_some() && d.ids.contains(id)) || v.dropped.as_ref().is_some_and(|d| d.since.is_none() && d.ids.contains(id))
}

/// Puts tasks where they were dropped, in the order they stand.
pub fn drop_on(v: &mut Main, ids: &[Id], to: Drop, cx: &mut Cx<Main>) {
    let order = v.row_ids();
    let mut ids: Vec<Id> = ids.to_vec();
    ids.sort_by_key(|id| order.iter().position(|o| o == id).unwrap_or(usize::MAX));
    match to {
        Drop::Place(Place::Inbox) => {
            if let Some(p) = v.shown().inbox().cloned() {
                v.act(&ids, &Act::Move(To::Project(p)), cx);
            }
        }
        Drop::Place(Place::Project(p)) => v.act(&ids, &Act::Move(To::Project(p)), cx),
        Drop::Place(Place::Today) => v.act(&ids, &Act::Day(v.now.date()), cx),
        Drop::Place(Place::Label(l)) => v.act(&ids, &Act::Label(l, true), cx),
        Drop::Place(_) => {}
        Drop::Tomorrow => v.act(&ids, &Act::Day(plus(v.now.date(), 1)), cx),
        Drop::Into(h, _) => into(v, &ids, &h, cx),
        Drop::Today { after, .. } => {
            let (mut book, mut step, mut after) = ((*v.book).clone(), Step::new(Did::Reorder), after);
            let mut day = day(v);
            for id in &ids {
                day.retain(|x| x != id);
                let at = after.as_ref().and_then(|a| day.iter().position(|x| x == a)).map_or(0, |i| i + 1);
                let mut one = edit::place_today(&book.shown, &day, id, at);
                // (From Overdue: it is for today now.)
                if let Some(t) = book.shown.tasks.get(id).filter(|t| t.day(v.now.time_zone()) != Some(v.now.date())) {
                    one = edit::due(&book.shown, t, Some(acts::on_day(t, v.now.date(), &v.now))).and(one);
                }
                day.insert(at, id.clone());
                book.put(&one.forward, crate::hub::seconds());
                step = step.and(one);
                after = Some(id.clone());
            }
            v.change(step, After::Step, cx);
        }
        Drop::Slot { to, after, .. } => {
            let (mut book, mut step, mut after) = ((*v.book).clone(), Step::new(Did::Move), after);
            for id in &ids {
                let Some(t) = book.shown.tasks.get(id).cloned() else { continue };
                let there: Vec<Arc<Task>> = to.holds(&book.shown).into_iter().filter(|x| x.id != *id).collect();
                let at = after.as_ref().and_then(|a| there.iter().position(|x| x.id == *a)).map_or(0, |i| i + 1);
                let Some(one) = edit::move_to(&book.shown, &t, &to, Some(at)) else { continue };
                book.put(&one.forward, crate::hub::seconds());
                if one.did == Did::Reorder && ids.len() == 1 {
                    step.did = Did::Reorder;
                }
                step = step.and(one);
                after = Some(id.clone());
            }
            v.change(step, After::Step, cx);
        }
    }
}

/// Whether a task can be made to stand under this heading.
pub fn gives(h: &Heading) -> bool {
    !matches!(h, Heading::Plain | Heading::Overdue | Heading::Added(_) | Heading::Query(_) | Heading::Unread(..) | Heading::Tasks)
}

/// Gives the tasks what the heading says.
pub fn into(v: &mut Main, ids: &[Id], h: &Heading, cx: &mut Cx<Main>) {
    let act = match h {
        Heading::Section(s) => Act::Move(To::Section(s.clone())),
        Heading::Day(d) => Act::Day(*d),
        Heading::NoDate => Act::Due(None),
        Heading::Deadline(d) => Act::Deadline(*d),
        Heading::Priority(p) => Act::Priority(*p),
        Heading::Who(w) => Act::Assign(w.clone()),
        Heading::In(p) => Act::Move(To::Project(p.clone())),
        // (From one label to another: that one takes the other's place.)
        Heading::Label(to) => {
            let mut step = Step::new(Did::Labels);
            for id in ids {
                let from = v.groups.iter().find(|g| g.own().any(|r| r.task.id == *id)).map(|g| g.heading.clone());
                let mut book = (*v.book).clone();
                if let Some(Heading::Label(Some(old))) = from {
                    let one = acts::step(&book.shown, std::slice::from_ref(id), &Act::Label(old, false), &v.now);
                    book.put(&one.forward, crate::hub::seconds());
                    step = step.and(one);
                }
                if let Some(new) = to {
                    step = step.and(acts::step(&book.shown, std::slice::from_ref(id), &Act::Label(new.clone(), true), &v.now));
                }
            }
            v.change(step, After::Step, cx);
            return;
        }
        _ => return,
    };
    v.act(ids, &act, cx);
}

/// The dragged row under the pointer, or on its way from there to its
/// place: its words arrive on the row's, and its frame is gone by then.
pub fn ghost(v: &Main, origin: Point<Pixels>) -> Option<Element> {
    let high = sized().grown(26.0, 1.5);
    let dropped = v.dropped.as_ref().filter(|d| d.card.is_none());
    let (mut most, mut lands) = (260.0, false);
    let (ids, at, far) = match (&v.drag, dropped) {
        (Some(d), _) => (&d.ids, d.at? + ghost_from(), 0.0),
        (None, Some(d)) => {
            let far = d.far();
            let mut at = d.from;
            if d.lands {
                let (to, room) = title_at(v, &v.book.now(&d.ids[0]))?;
                at = d.from + (to - point(px(12.0), px(high / 2.0)) - d.from) * far;
                (most, lands) = (most + (room - most) * far, true);
            }
            (&d.ids, at, far)
        }
        _ => return None,
    };
    let first = v.task(&v.book.now(ids.first()?))?;
    let said = if ids.len() == 1 { crate::markdown::plain(first.name()) } else { count(ids.len(), "1 task", "{n} tasks") };
    let wide = (style::text_width_app(&said, sized().plain(), &marks::plain()) + 4.0).min(most) + 20.0;
    let (key, pr) = (style::key((&said, first.priority, far.to_bits(), lands)), first.p());
    Some(
        canvas(move |g, b| {
            let p = theme::palette();
            let b = style::snap(g, b);
            g.with_element_opacity(Some(1.0 - far), |g| {
                style::fill_rect(g, b, style::c(p.document_background));
                style::frame_rect(g, b, style::c(if pr < 4 { marks::priority(pr, p.document_background, &p) } else { p.control_highlight }));
            });
            g.with_element_opacity(Some(if lands { 1.0 } else { 1.0 - far }), |g| {
                style::label_fit(g, b.left() + px(12.0), b.center().y, style::Align::Left, said.clone(), sized().plain(), marks::plain(), style::c(p.document_text), b.size.width - px(20.0));
            });
        })
        .paint_key(key)
        .absolute()
        .left(at.x - origin.x)
        .top(at.y - origin.y)
        .w(px(wide))
        .h(px(high))
        .into_element(),
    )
}

/// How a place is sorted, for its Display panel.
pub fn sorts(p: &Place, w: &tickbox_core::World) -> Vec<By> {
    let project = p.project(w);
    let now = places::Sort::of(p, w).by;
    let people = project.map_or(w.shares(), |p| w.projects.get(p).is_some_and(|p| p.assigns()));
    By::ALL
        .into_iter()
        .filter(|b| match b {
            // (Set in another app, it is still what the place has.)
            b if *b == now => true,
            // (A project's own order is by hand; it has one project.)
            By::Smart | By::Project => project.is_none(),
            By::Manual => project.is_some() || *p == Place::Today,
            By::Assignee => people,
            By::Label => false,
            _ => true,
        })
        .collect()
}
