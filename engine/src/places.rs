//! What each place shows: which tasks, under which headings, in what
//! order. The window draws these and `--print` writes them.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use jiff::{Zoned, civil::Date};

use crate::{
    edit::New,
    filter::{Against, Fault, Node},
    look::{By as Pile, Layout, Only},
    model::{At, Id, Task, ViewOption, World, by_key},
    when::{Context, fold, plus},
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    Inbox,
    Today,
    Upcoming,
    /// The lists of filters and labels.
    Labels,
    Completed,
    Project(Id),
    /// By its name, which is how tasks have it.
    Label(String),
    Filter(Id),
    /// This person's tasks in the projects they share.
    Mine,
    Search(String),
    /// What happened, in a project or everywhere.
    Activity,
    Notices,
    Archived,
    /// Changes that wait or were refused.
    Unsent,
    /// What Todoist no longer has.
    Lost,
}

impl Place {
    /// The project it stands for: the Inbox is one too.
    pub fn project<'a>(&'a self, w: &'a World) -> Option<&'a Id> {
        match self {
            Place::Inbox => w.inbox(),
            Place::Project(id) => Some(id),
            _ => None,
        }
    }

    /// The key its view options are kept under.
    pub fn view_key(&self, w: &World) -> Option<String> {
        Some(match self {
            Place::Today => "today".into(),
            Place::Upcoming => "upcoming".into(),
            Place::Inbox | Place::Project(_) => ViewOption::name("project", self.project(w).map(|p| &**p)),
            // (A label of somebody else's has no ID, so Todoist keeps no
            // view of it.)
            Place::Label(name) => ViewOption::name("label", Some(&*w.label(name)?.id)),
            Place::Filter(id) => ViewOption::name(w.filters.get(id)?.kind(), Some(id)),
            Place::Mine => "assigned_to_me".into(),
            _ => return None,
        })
    }

    /// Todoist's names for it: the kind of view, and which one.
    pub fn view_name(&self, w: &World) -> Option<(String, Option<String>)> {
        let key = self.view_key(w)?;
        Some(key.split_once(':').map_or((key.clone(), None), |(k, o)| (k.to_owned(), Some(o.to_owned()))))
    }

    /// How it is looked at: the person's own way, or for a project the way
    /// that was set for everybody in it.
    pub fn view(&self, w: &World) -> Arc<ViewOption> {
        let own = self.view_key(w).and_then(|k| w.views.get(k.as_str()));
        let of_all = || self.project(w).and_then(|p| w.views.get(ViewOption::name("", Some(p)).as_str()));
        own.or_else(of_all).cloned().unwrap_or_default()
    }

    pub fn layout(&self, w: &World) -> Layout {
        let layout = match self {
            Place::Inbox | Place::Project(_) => self.project(w).and_then(|p| w.projects.get(p)).map_or(Layout::List, |p| Layout::read(&p.view)),
            Place::Today | Place::Upcoming | Place::Label(_) | Place::Filter(_) | Place::Mine => self.view(w).mode.as_deref().map_or(Layout::List, Layout::read),
            _ => Layout::List,
        };
        // (One that was set on a better plan is a list on this one.)
        if self.allows(layout, w) { layout } else { Layout::List }
    }

    pub fn allows(&self, layout: Layout, w: &World) -> bool {
        let limits = self.project(w).map_or(&w.limits, |p| w.limits_of(p));
        match layout {
            Layout::List | Layout::Board => true,
            Layout::Calendar => limits.calendar,
            Layout::Table => limits.table,
        }
    }

    /// Whether its tasks stand under one another as they do in the project.
    /// Elsewhere each stands by itself, and shows its subtasks when asked.
    pub fn nests(&self, w: &World) -> bool {
        let view = self.view(w);
        matches!(self, Place::Inbox | Place::Project(_)) && Pile::of(self, w).is_none() && view.filtered_by.is_none() && view.deadline.is_none()
    }

    /// Whether its order can be changed by hand.
    pub fn by_hand(&self, w: &World) -> bool {
        let view = self.view(w);
        if Pile::of(self, w).is_some() || view.filtered_by.is_some() || view.deadline.is_some() {
            return false;
        }
        let sort = Sort::of(self, w);
        match self {
            Place::Inbox | Place::Project(_) => sort.by == By::Manual,
            // (Today is smart by itself: a drag there turns Manual on.)
            Place::Today => sort.by == By::Manual,
            _ => false,
        }
    }

    pub fn board(&self, w: &World) -> bool {
        self.layout(w) == Layout::Board
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Manual,
    Smart,
    Name,
    Date,
    Added,
    Deadline,
    Priority,
    Project,
    Assignee,
    Label,
}

impl By {
    pub const ALL: [By; 10] = [By::Manual, By::Smart, By::Name, By::Date, By::Added, By::Deadline, By::Priority, By::Project, By::Assignee, By::Label];

    /// Todoist has two words for some, one of them from before.
    fn read(s: &str) -> Option<By> {
        match s {
            "created_at" => Some(By::Added),
            "task_order" => Some(By::Manual),
            _ => By::ALL.into_iter().find(|b| b.word() == s),
        }
    }

    /// Todoist's word for it.
    pub fn word(self) -> &'static str {
        match self {
            By::Manual => "manual",
            By::Smart => "smart",
            By::Name => "alphabetically",
            By::Date => "due_date",
            By::Added => "added_date",
            By::Deadline => "deadline",
            By::Priority => "priority",
            By::Project => "project",
            By::Assignee => "assignee",
            By::Label => "label",
        }
    }

    /// Which way it goes until a person turns it round. Todoist counts a
    /// priority up from P4 to P1, and begins with P1.
    pub fn descends(self) -> bool {
        self == By::Priority
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub by: By,
    pub descending: bool,
}

impl Sort {
    /// How a place is sorted: as the person set it, else Todoist's own way
    /// for that kind of place.
    pub fn of(place: &Place, w: &World) -> Sort {
        let view = place.view(w);
        let set = view.sorted_by.as_deref().and_then(By::read);
        let by = set.unwrap_or(if matches!(place, Place::Inbox | Place::Project(_)) { By::Manual } else { By::Smart });
        Sort { by, descending: set.is_some() && view.descending }
    }
}

/// What a heading says. The window finds the words for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Heading {
    /// None: the tasks outside a project's sections, a label's tasks.
    Plain,
    Section(Id),
    Overdue,
    Day(Date),
    NoDate,
    /// What tasks were put together by.
    Added(Date),
    Deadline(Option<Date>),
    Priority(u8),
    Label(Option<String>),
    Who(Option<Id>),
    In(Id),
    /// One of a filter's lists, by its query.
    Query(String),
    /// One that can't be read, and why.
    Unread(String, Fault),
    Tasks,
    Projects,
    Sections,
    Labels,
    Filters,
    TeamFilters(Id),
    SharedLabels,
    Comments,
    /// Notifications that weren't read, and the others.
    News,
    Earlier,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub task: Arc<Task>,
    pub depth: usize,
    /// Subtasks that are done, and all of them.
    pub kids: (usize, usize),
    /// It has open subtasks that the row can show or hide.
    pub folds: bool,
    pub folded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub heading: Heading,
    pub rows: Vec<Row>,
    /// Folded by the person: its rows are still here, to count.
    pub folded: bool,
}

impl Group {
    pub fn new(heading: Heading) -> Group {
        Group { heading, rows: Vec::new(), folded: false }
    }

    /// The rows that stand here by themselves, without those under them.
    pub fn own(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|r| r.depth == 0)
    }
}

/// How the place is looked at.
#[derive(Debug, Clone, Default)]
pub struct Look {
    pub show_completed: bool,
    /// The first day Upcoming shows; today unless the person went on.
    pub from: Option<Date>,
    /// The tasks whose subtasks are shown under them, where each task
    /// stands by itself.
    pub open: HashSet<Id>,
}

/// What is asked about each task's place in the whole, once.
struct Whole<'a> {
    w: &'a World,
    now: &'a Zoned,
    /// Where each project stands in the sidebar.
    projects: HashMap<Id, usize>,
    kids: HashMap<Id, (usize, usize)>,
}

impl<'a> Whole<'a> {
    fn new(w: &'a World, now: &'a Zoned) -> Whole<'a> {
        let mut kids: HashMap<Id, (usize, usize)> = HashMap::new();
        for t in w.tasks.values().chain(w.done.values()) {
            if let Some(p) = &t.parent {
                let k = kids.entry(p.clone()).or_default();
                k.0 += t.checked as usize;
                k.1 += 1;
            }
        }
        // (Completed ones that weren't fetched yet count too.)
        for (task, n) in &w.done_under {
            let k = kids.entry(task.clone()).or_default();
            let more = n.saturating_sub(k.0);
            (k.0, k.1) = (k.0 + more, k.1 + more);
        }
        let projects = w.inbox().cloned().into_iter().chain(w.project_tree().into_iter().map(|(p, _)| p.id.clone())).enumerate().map(|(n, p)| (p, n)).collect();
        Whole { w, now, projects, kids }
    }

    fn row(&self, task: Arc<Task>, depth: usize) -> Row {
        let kids = self.kids.get(&task.id).copied().unwrap_or_default();
        Row { kids, folds: false, folded: false, depth, task }
    }

    /// Tasks that stand by themselves, each with its subtasks under it
    /// when it is open.
    fn stand(&self, tasks: impl IntoIterator<Item = Arc<Task>>, look: &Look, out: &mut Vec<Row>) {
        for t in tasks {
            self.with_subtasks(t, 0, look, out);
        }
    }

    fn with_subtasks(&self, t: Arc<Task>, depth: usize, look: &Look, out: &mut Vec<Row>) {
        let mut row = self.row(t.clone(), depth);
        let open = look.open.contains(&t.id) && depth < 12;
        // (Only an open one's are looked for. One that was completed a
        // moment ago still has its row.)
        let under = if open && !t.checked { self.w.children(&t.id) } else { Vec::new() };
        row.folds = !under.is_empty() || !t.checked && row.kids.0 < row.kids.1;
        row.folded = row.folds && !open;
        let shows = row.folds && open;
        out.push(row);
        if shows {
            for k in under {
                self.with_subtasks(k, depth + 1, look, out);
            }
            if look.show_completed {
                out.extend(self.done(|d| d.parent.as_ref() == Some(&t.id)).into_iter().map(|d| self.row(d, depth + 1)));
            }
        }
    }

    /// When it comes: the date and time, or the deadline when it has no
    /// date. Undated ones come last.
    fn when(&self, t: &Task) -> (bool, Date, Option<jiff::civil::Time>) {
        let tz = self.now.time_zone();
        match t.due.as_ref().and_then(|d| d.at.as_ref()) {
            Some(at) => (false, at.day(tz), at.time(tz)),
            None => (t.deadline.is_none(), t.deadline.unwrap_or(Date::MAX), None),
        }
    }

    fn compare(&self, s: Sort, a: &Task, b: &Task) -> Ordering {
        // (A task with a time comes before those that have the whole day.)
        let time = |a: &Task, b: &Task| {
            let ((n, d, t), (m, e, u)) = (self.when(a), self.when(b));
            n.cmp(&m).then(d.cmp(&e)).then(t.is_none().cmp(&u.is_none())).then(t.cmp(&u))
        };
        let priority = |a: &Task, b: &Task| b.priority.cmp(&a.priority);
        let deadline = |a: &Task, b: &Task| (a.deadline.is_none(), a.deadline).cmp(&(b.deadline.is_none(), b.deadline));
        let project = |a: &Task, b: &Task| {
            let of = |t: &Task| self.projects.get(&t.project).copied().unwrap_or(usize::MAX);
            of(a).cmp(&of(b))
        };
        let place = |a: &Task, b: &Task| by_key((&a.key, a.order), (&b.key, b.order));
        let who = |t: &Task| t.responsible.as_ref().and_then(|r| self.w.person(r)).map(|p| fold(&p.name));
        let label = |t: &Task| t.labels.iter().map(|l| fold(l)).min();
        let by_hand = |a: &Task, b: &Task| {
            let (x, y) = (self.w.day_keys.get(&a.id), self.w.day_keys.get(&b.id));
            (x.is_none(), x).cmp(&(y.is_none(), y)).then(a.day_order.cmp(&b.day_order))
        };
        let first = match s.by {
            By::Manual | By::Smart => Ordering::Equal,
            By::Name => fold(a.name()).cmp(&fold(b.name())),
            By::Date => time(a, b),
            By::Added => a.added.cmp(&b.added),
            By::Deadline => deadline(a, b),
            // (Todoist's ascending is from P4 to P1.)
            By::Priority => priority(b, a),
            By::Project => project(a, b),
            By::Assignee => (who(a).is_none(), who(a)).cmp(&(who(b).is_none(), who(b))),
            By::Label => (label(a).is_none(), label(a)).cmp(&(label(b).is_none(), label(b))),
        };
        let first = if s.descending { first.reverse() } else { first };
        match s.by {
            By::Manual => by_hand(a, b).then_with(|| project(a, b)).then_with(|| place(a, b)),
            _ => first.then_with(|| time(a, b)).then_with(|| priority(a, b)).then_with(|| deadline(a, b)).then_with(|| by_hand(a, b)),
        }
        .then_with(|| a.added.cmp(&b.added))
        .then_with(|| a.id.cmp(&b.id))
    }

    fn sought(&self, text: &str) -> Vec<Arc<Task>> {
        if let Some(t) = addressed(self.w, text).filter(|t| self.w.listed(t)) {
            return vec![t.clone()];
        }
        let words = words_of(text);
        let mut found: Vec<_> = self.w.tasks.values().filter(|t| !words.is_empty() && self.w.listed(t) && fits(&words, &[&t.title, &t.description])).cloned().collect();
        found.sort_by(|a, b| self.by_weight(a, b));
        found
    }

    /// Todoist's order for labels, and for filters that say nothing of
    /// dates.
    fn by_weight(&self, a: &Task, b: &Task) -> Ordering {
        let of = |t: &Task| self.projects.get(&t.project).copied().unwrap_or(usize::MAX);
        b.priority
            .cmp(&a.priority)
            .then_with(|| self.when(a).cmp(&self.when(b)))
            .then_with(|| (a.deadline.is_none(), a.deadline).cmp(&(b.deadline.is_none(), b.deadline)))
            .then_with(|| of(a).cmp(&of(b)))
            .then_with(|| by_key((&a.key, a.order), (&b.key, b.order)))
            .then_with(|| a.id.cmp(&b.id))
    }

    /// A project's tasks with those under them.
    fn tree(&self, of: Vec<Arc<Task>>, depth: usize, sort: Sort, look: &Look, out: &mut Vec<Row>) {
        let mut of = of;
        if sort.by != By::Manual {
            of.sort_by(|a, b| self.compare(sort, a, b));
        }
        for t in of {
            let under = self.w.children(&t.id);
            let mut row = self.row(t.clone(), depth);
            (row.folds, row.folded) = (!under.is_empty(), t.collapsed && !under.is_empty());
            let folded = row.folded;
            out.push(row);
            if !folded && depth < 12 {
                self.tree(under, depth + 1, sort, look, out);
                if look.show_completed {
                    for d in self.done(|d| d.parent.as_ref() == Some(&t.id)) {
                        out.push(self.row(d, depth + 1));
                    }
                }
            }
        }
    }

    /// A project's section with the tasks that Display's filters let
    /// through. One whose parent isn't let through stands in its place.
    fn sieve(&self, of: Vec<Arc<Task>>, sort: Sort, look: &Look, keep: &dyn Fn(&Task) -> bool, out: &mut Vec<Row>) {
        let mut found = Vec::new();
        let mut next = of;
        while let Some(t) = next.pop() {
            next.extend(self.w.children(&t.id));
            if keep(&t) {
                found.push(t);
            }
        }
        if sort.by == By::Manual {
            // (By hand is the order of the whole project, from its top.)
            let mut all = Vec::new();
            fn walk(w: &World, of: Vec<Arc<Task>>, all: &mut Vec<Id>, depth: usize) {
                for t in of {
                    all.push(t.id.clone());
                    if depth < 12 {
                        walk(w, w.children(&t.id), all, depth + 1);
                    }
                }
            }
            if let Some(t) = found.first() {
                walk(self.w, self.w.roots(&t.project, t.section.as_deref()), &mut all, 0);
            }
            let at: HashMap<&Id, usize> = all.iter().enumerate().map(|(n, i)| (i, n)).collect();
            found.sort_by_key(|t| at.get(&t.id).copied().unwrap_or(usize::MAX));
        } else {
            found.sort_by(|a, b| self.compare(sort, a, b));
        }
        self.stand(found, look, out);
    }

    /// Tasks put together by what they have in common.
    fn piles(&self, by: Pile, tasks: Vec<Arc<Task>>, look: &Look) -> Vec<Group> {
        let today = self.now.date();
        let tz = self.now.time_zone();
        let labels: HashMap<String, usize> = self.w.labels_in_order().iter().enumerate().map(|(n, l)| (l.name.clone(), n)).collect();
        // Where a pile stands: a figure, then a name.
        type Place = (i64, String);
        let mut piles: std::collections::BTreeMap<Place, Group> = Default::default();
        let day = |d: Date| d.since(Date::constant(1970, 1, 1)).map_or(0, |s| s.get_days() as i64);
        for t in tasks {
            let (at, heading): (Place, Heading) = match by {
                Pile::Date => match t.day(tz) {
                    Some(d) if d < today => ((i64::MIN, String::new()), Heading::Overdue),
                    Some(d) => ((day(d), String::new()), Heading::Day(d)),
                    None => ((i64::MAX, String::new()), Heading::NoDate),
                },
                Pile::Added => {
                    let d = t.added.map_or(today, |a| a.to_zoned(tz.clone()).date());
                    ((-day(d), String::new()), Heading::Added(d))
                }
                Pile::Deadline => ((t.deadline.map_or(i64::MAX, day), String::new()), Heading::Deadline(t.deadline)),
                Pile::Priority => ((t.p() as i64, String::new()), Heading::Priority(t.p())),
                Pile::Label => {
                    // (One with several stands under the first of them.)
                    let first = t.labels.iter().min_by_key(|l| (labels.get(*l).copied().unwrap_or(usize::MAX), fold(l)));
                    match first {
                        Some(l) => ((labels.get(l).map_or(i64::MAX - 1, |n| *n as i64), fold(l)), Heading::Label(Some(l.clone()))),
                        None => ((i64::MAX, String::new()), Heading::Label(None)),
                    }
                }
                Pile::Assignee => match t.responsible.as_ref() {
                    Some(r) => (((*r != self.w.user.id) as i64, self.w.person(r).map(|p| fold(&p.name)).unwrap_or_else(|| r.to_string())), Heading::Who(Some(r.clone()))),
                    None => ((i64::MAX, String::new()), Heading::Who(None)),
                },
                Pile::Project => ((self.projects.get(&t.project).map_or(i64::MAX, |n| *n as i64), t.project.to_string()), Heading::In(t.project.clone())),
            };
            self.stand([t], look, &mut piles.entry(at).or_insert_with(|| Group::new(heading)).rows);
        }
        piles.into_values().collect()
    }

    /// Completed tasks, the last one first.
    fn done(&self, which: impl Fn(&Task) -> bool) -> Vec<Arc<Task>> {
        let mut found: Vec<_> = self.w.done.values().filter(|t| which(t)).cloned().collect();
        found.sort_by(|a, b| b.completed.cmp(&a.completed).then_with(|| a.id.cmp(&b.id)));
        found
    }
}

/// The groups of a place, with their rows.
pub fn lay(w: &World, place: &Place, look: &Look, now: &Zoned) -> Vec<Group> {
    let all = Whole::new(w, now);
    let sort = Sort::of(place, w);
    let today = now.date();
    let tz = now.time_zone();
    let against = Against::new(w, now);
    let context = Context::new(now.clone(), &w.user);
    let only = Only::of(place, w);
    let sieves: Vec<Node> = only.nodes(&context);
    let sifted = !sieves.is_empty();
    let keep = |t: &Task| sieves.iter().all(|n| against.holds(n, t));
    let pile = Pile::of(place, w);
    // Tasks in piles, each in the place's order.
    let piled = |by: Pile, mut tasks: Vec<Arc<Task>>, sort: Sort| {
        let sort = Sort { by: if sort.by == By::Manual { By::Smart } else { sort.by }, ..sort };
        tasks.sort_by(|a, b| all.compare(sort, a, b));
        all.piles(by, tasks, look)
    };
    match place {
        Place::Inbox | Place::Project(_) if pile.is_some() => {
            let (Some(p), Some(by)) = (place.project(w), pile) else { return Vec::new() };
            let mut tasks: Vec<_> = w.tasks.values().filter(|t| t.project == *p && !t.checked && keep(t)).cloned().collect();
            if look.show_completed {
                tasks.extend(all.done(|t| t.project == *p && keep(t)));
            }
            piled(by, tasks, sort)
        }
        Place::Inbox | Place::Project(_) => {
            let Some(p) = place.project(w) else { return Vec::new() };
            let mut out = Vec::new();
            for s in std::iter::once(None).chain(w.sections_of(p).into_iter().map(Some)) {
                let id = s.as_ref().map(|s| &*s.id);
                let mut g = Group::new(s.as_ref().map_or(Heading::Plain, |s| Heading::Section(s.id.clone())));
                g.folded = s.as_ref().is_some_and(|s| s.collapsed);
                if sifted {
                    all.sieve(w.roots(p, id), sort, look, &keep, &mut g.rows);
                } else {
                    all.tree(w.roots(p, id), 0, sort, look, &mut g.rows);
                }
                if look.show_completed {
                    let done = all.done(|t| t.project == *p && t.section.as_deref() == id && keep(t) && (sifted || t.parent.as_ref().is_none_or(|q| !w.tasks.contains_key(q))));
                    g.rows.extend(done.into_iter().map(|t| all.row(t, 0)));
                }
                out.push(g);
            }
            out
        }
        Place::Today if pile.is_some() => {
            let mut tasks: Vec<_> = w.tasks.values().filter(|t| w.listed(t) && w.mine(t) && t.day(tz).is_some_and(|d| d <= today) && keep(t)).cloned().collect();
            if look.show_completed {
                tasks.extend(all.done(|t| w.in_use(t) && w.mine(t) && t.completed.is_some_and(|c| c.to_zoned(tz.clone()).date() == today) && keep(t)));
            }
            piled(pile.unwrap(), tasks, sort)
        }
        Place::Today | Place::Upcoming => {
            let mut late = Group::new(Heading::Overdue);
            let mut days: std::collections::BTreeMap<Date, Vec<Arc<Task>>> = Default::default();
            let from = if *place == Place::Today { today } else { look.from.unwrap_or(today) };
            let last = if *place == Place::Today { today } else { plus(from, 730) };
            // (Upcoming always has the week it begins with, to add to.)
            let shown = if *place == Place::Today { 1 } else { 7 };
            for n in 0..shown {
                days.entry(plus(from, n)).or_default();
            }
            let mut old = Vec::new();
            for t in w.tasks.values().filter(|t| w.listed(t) && w.mine(t) && keep(t)) {
                match t.day(tz) {
                    Some(d) if d < today => old.push(t.clone()),
                    Some(d) if d >= from && d <= last => days.entry(d).or_default().push(t.clone()),
                    _ => {}
                }
            }
            // (Overdue is never sorted by hand.)
            let smart = Sort { by: if sort.by == By::Manual { By::Smart } else { sort.by }, ..sort };
            old.sort_by(|a, b| all.compare(smart, a, b));
            all.stand(old, look, &mut late.rows);
            let mut out = Vec::new();
            if !late.rows.is_empty() && from == today {
                out.push(late);
            }
            for (d, mut tasks) in days {
                tasks.sort_by(|a, b| all.compare(sort, a, b));
                let mut g = Group::new(Heading::Day(d));
                all.stand(tasks, look, &mut g.rows);
                if look.show_completed {
                    let done = all.done(|t| w.in_use(t) && w.mine(t) && t.completed.is_some_and(|c| c.to_zoned(tz.clone()).date() == d) && keep(t));
                    g.rows.extend(done.into_iter().map(|t| all.row(t, 0)));
                }
                out.push(g);
            }
            out
        }
        Place::Label(_) | Place::Mine | Place::Filter(_) => {
            // Its lists: a filter may have several, each with its own
            // default order.
            let holds = |name: &str, t: &Task| t.labels.iter().any(|l| l == name);
            type Holds<'a> = Box<dyn Fn(&Task) -> bool + 'a>;
            let lists: Vec<(Heading, bool, Holds)> = match place {
                Place::Label(name) => vec![(Heading::Plain, false, Box::new(move |t| holds(name, t)))],
                Place::Filter(id) => {
                    let Some(f) = w.filters.get(id) else { return Vec::new() };
                    let parts = crate::filter::read(&f.query, &context);
                    let several = parts.len() > 1;
                    let against = &against;
                    parts
                        .into_iter()
                        .map(|p| -> (Heading, bool, Holds) {
                            match p.what {
                                Ok(n) => (if several { Heading::Query(p.text) } else { Heading::Plain }, p.dates, Box::new(move |t| against.holds(&n, t))),
                                Err(e) => (Heading::Unread(p.text, e), false, Box::new(|_| false)),
                            }
                        })
                        .collect()
                }
                _ => vec![(Heading::Plain, true, Box::new(|t| t.responsible.as_ref() == Some(&w.user.id)))],
            };
            let one = lists.len() == 1;
            let mut out = Vec::new();
            for (heading, dates, holds) in lists {
                let mut tasks: Vec<_> = w.tasks.values().filter(|t| w.listed(t) && holds(t) && keep(t)).cloned().collect();
                let done = if look.show_completed { all.done(|t| w.in_use(t) && holds(t) && keep(t)) } else { Vec::new() };
                if let Some(by) = pile.filter(|_| one && !matches!(heading, Heading::Unread(..))) {
                    tasks.extend(done);
                    return piled(by, tasks, sort);
                }
                if sort.by == By::Smart && !dates {
                    tasks.sort_by(|a, b| all.by_weight(a, b))
                } else {
                    tasks.sort_by(|a, b| all.compare(sort, a, b))
                }
                let mut g = Group::new(heading);
                all.stand(tasks.into_iter().chain(done), look, &mut g.rows);
                out.push(g);
            }
            out
        }
        Place::Completed => {
            let mut out: Vec<Group> = Vec::new();
            for t in all.done(|_| true) {
                let d = t.completed.map_or(today, |c| c.to_zoned(tz.clone()).date());
                if out.last().is_none_or(|g| g.heading != Heading::Day(d)) {
                    out.push(Group::new(Heading::Day(d)));
                }
                out.last_mut().unwrap().rows.push(all.row(t, 0));
            }
            out
        }
        Place::Search(text) => {
            let words = words_of(text);
            if words.is_empty() {
                return Vec::new();
            }
            let mut g = Group::new(Heading::Tasks);
            all.stand(all.sought(text), look, &mut g.rows);
            if look.show_completed {
                g.rows.extend(all.done(|t| fits(&words, &[&t.title, &t.description])).into_iter().map(|t| all.row(t, 0)));
            }
            if g.rows.is_empty() { Vec::new() } else { vec![g] }
        }
        Place::Labels | Place::Archived | Place::Unsent | Place::Lost | Place::Activity | Place::Notices => Vec::new(),
    }
}

/// The heading a new task comes under in a place that is grouped by
/// something: it may be the first one there.
pub fn heading_of_new(w: &World, place: &Place, new: &New, now: &Zoned) -> Option<Heading> {
    let by = Pile::of(place, w)?;
    let task = Task {
        project: new.project.clone().or_else(|| w.inbox().cloned()).unwrap_or_default(),
        priority: new.priority,
        due: new.due.clone(),
        deadline: new.deadline,
        labels: new.labels.clone(),
        responsible: new.who.clone(),
        ..Task::default()
    };
    Whole::new(w, now).piles(by, vec![Arc::new(task)], &Look::default()).pop().map(|g| g.heading)
}

fn words_of(text: &str) -> Vec<String> {
    fold(text).split_whitespace().map(str::to_owned).collect()
}

/// The open tasks that Search finds for a text, in its order.
pub fn sought(w: &World, text: &str, now: &Zoned) -> Vec<Arc<Task>> {
    Whole::new(w, now).sought(text)
}

/// The task a text names: its ID, or a link to it in Todoist. (Todoist
/// writes the title before the ID: “…/app/task/order-the-tiles-6X7rM8997g3RQmvh”.)
pub fn addressed<'a>(w: &'a World, text: &str) -> Option<&'a Arc<Task>> {
    let text = text.trim();
    let link = ["app.", "www.", ""].iter().find_map(|host| text.strip_prefix("https://")?.strip_prefix(host)?.strip_prefix("todoist.com/app/task/"));
    let id = link.map_or(text, |l| l.split(['/', '?', '#']).next().unwrap_or(l));
    w.tasks.get(id).or_else(|| w.tasks.get(link.and(id.rsplit('-').next())?))
}

/// Whether every word stands somewhere in one of these texts, whatever
/// the case and the accents.
fn fits(words: &[String], texts: &[&str]) -> bool {
    let texts: Vec<String> = texts.iter().map(|t| fold(t)).collect();
    words.iter().all(|w| texts.iter().any(|t| t.contains(w.as_str())))
}

/// Something with a name that Search finds.
#[derive(Debug, Clone, PartialEq)]
pub enum Named {
    Project(Id, String),
    Section(Id, String, Id),
    Label(String),
    Filter(Id, String),
    /// A comment: its task, or its project.
    Comment(Id, Option<Id>, Option<Id>, String),
}

/// Projects, sections, labels, filters and comments with these words. Names that
/// begin with them come first.
pub fn named(w: &World, text: &str, comments: bool) -> Vec<Named> {
    let words = words_of(text);
    let whole = fold(text.trim());
    let mut found: Vec<(bool, u8, String, Named)> = Vec::new();
    let mut take = |name: &str, kind: u8, it: Named| {
        if fits(&words, &[name]) {
            let n = fold(name);
            found.push((!n.starts_with(&whole), kind, n, it));
        }
    };
    let live = |p: &Id| w.projects.get(p).is_some_and(|p| !p.archived);
    for p in w.projects.values().filter(|p| !p.archived) {
        take(&p.name, 0, Named::Project(p.id.clone(), p.name.clone()));
    }
    for s in w.sections.values().filter(|s| !s.archived && live(&s.project)) {
        take(&s.name, 1, Named::Section(s.id.clone(), s.name.clone(), s.project.clone()));
    }
    for l in w.labels.values() {
        take(&l.name, 2, Named::Label(l.name.clone()));
    }
    for l in w.shared_labels() {
        take(&l, 2, Named::Label(l.clone()));
    }
    for f in w.filters.values() {
        take(&f.name, 3, Named::Filter(f.id.clone(), f.name.clone()));
    }
    if comments && !words.is_empty() {
        for n in w.notes.values().filter(|n| n.task.as_ref().is_none_or(|t| w.tasks.contains_key(t))) {
            take(&n.text, 4, Named::Comment(n.id.clone(), n.task.clone(), n.project.clone(), n.text.clone()));
        }
    }
    found.sort_by(|a, b| (a.1, a.0, &a.2).cmp(&(b.1, b.0, &b.2)));
    found.into_iter().map(|f| f.3).collect()
}

/// The figures in the sidebar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    pub inbox: usize,
    pub today: usize,
    pub overdue: usize,
    pub projects: HashMap<Id, usize>,
    pub labels: HashMap<String, usize>,
    pub filters: HashMap<Id, usize>,
    pub mine: usize,
}

/// How many tasks each filter finds. One that is in two of its lists
/// counts once.
pub fn found<'a>(w: &World, filters: impl Iterator<Item = &'a Arc<crate::model::Filter>>, now: &Zoned) -> HashMap<Id, usize> {
    let against = Against::new(w, now);
    let context = Context::new(now.clone(), &w.user);
    let read: Vec<(Id, Vec<Node>)> = filters.map(|f| (f.id.clone(), crate::filter::read(&f.query, &context).into_iter().filter_map(|p| p.what.ok()).collect())).collect();
    let mut out: HashMap<Id, usize> = read.iter().map(|(id, _)| (id.clone(), 0)).collect();
    for t in w.tasks.values().filter(|t| w.listed(t)) {
        for (id, lists) in &read {
            if lists.iter().any(|n| against.holds(n, t)) {
                *out.get_mut(id).unwrap() += 1;
            }
        }
    }
    out
}

pub fn counts(w: &World, now: &Zoned) -> Counts {
    let mut c = Counts::default();
    let (today, tz) = (now.date(), now.time_zone());
    for t in w.tasks.values().filter(|t| w.listed(t)) {
        *c.projects.entry(t.project.clone()).or_default() += 1;
        c.mine += (t.responsible.as_ref() == Some(&w.user.id)) as usize;
        for l in &t.labels {
            *c.labels.entry(l.clone()).or_default() += 1;
        }
        if w.mine(t)
            && let Some(d) = t.day(tz)
            && d <= today
        {
            c.today += 1;
            c.overdue += (d < today) as usize;
        }
    }
    c.inbox = w.inbox().and_then(|i| c.projects.get(i)).copied().unwrap_or(0);
    c
}

/// How a date stands to today: which colour it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Nearness {
    Overdue,
    Today,
    Tomorrow,
    ThisWeek,
    Later,
}

pub fn nearness(at: &At, now: &Zoned) -> Nearness {
    let tz = now.time_zone();
    let days = at.day(tz).since(now.date()).map_or(99, |s| s.get_days());
    match days {
        ..0 => Nearness::Overdue,
        0 if at.moment(tz).is_some_and(|t| t < now.timestamp()) => Nearness::Overdue,
        0 => Nearness::Today,
        1 => Nearness::Tomorrow,
        2..=7 => Nearness::ThisWeek,
        _ => Nearness::Later,
    }
}
