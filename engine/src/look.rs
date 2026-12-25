//! How a place is looked at beyond its order: its layout, what its tasks
//! are put together by, and which of them are shown. These are Todoist's
//! own settings. What is shown is kept there as a filter query, which is
//! taken apart here for the menus in Display and put together again.

use crate::{
    filter::{self, Field, Glob, Moment, Node, Side, Test, Who, quote},
    model::World,
    places::Place,
    when::{Context, plus},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layout {
    List,
    Board,
    Calendar,
    Table,
}

impl Layout {
    pub const ALL: [Layout; 4] = [Layout::List, Layout::Board, Layout::Calendar, Layout::Table];

    pub fn word(self) -> &'static str {
        match self {
            Layout::List => "list",
            Layout::Board => "board",
            Layout::Calendar => "calendar",
            Layout::Table => "table",
        }
    }

    pub fn read(s: &str) -> Layout {
        Layout::ALL.into_iter().find(|l| l.word() == s).unwrap_or(Layout::List)
    }
}

/// What tasks are put together by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum By {
    Date,
    Added,
    Deadline,
    Priority,
    Label,
    Assignee,
    Project,
}

impl By {
    pub const ALL: [By; 7] = [By::Date, By::Added, By::Deadline, By::Priority, By::Label, By::Assignee, By::Project];

    pub fn word(self) -> &'static str {
        match self {
            By::Date => "due_date",
            By::Added => "added_date",
            By::Deadline => "deadline",
            By::Priority => "priority",
            By::Label => "label",
            By::Assignee => "assignee",
            By::Project => "project",
        }
    }

    /// The ones a place can have: Upcoming is by day, and a project's
    /// tasks are all in that project.
    pub fn at(place: &Place, w: &World) -> Vec<By> {
        let project = place.project(w);
        By::ALL
            .into_iter()
            .filter(|by| match by {
                _ if *place == Place::Upcoming => false,
                By::Project => project.is_none(),
                By::Assignee => project.map_or(w.shares(), |p| w.projects.get(p).is_some_and(|p| p.assigns())),
                By::Date => *place != Place::Today,
                _ => true,
            })
            .collect()
    }

    /// How the place is grouped now. A project's sections are no group in
    /// this sense, and neither are Today's two.
    pub fn of(place: &Place, w: &World) -> Option<By> {
        let view = place.view(w);
        let said = view.grouped_by.as_deref()?;
        let said = if said == "created_at" { "added_date" } else { said };
        By::at(place, w).into_iter().find(|b| b.word() == said)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Days {
    Overdue,
    Today,
    Week,
    With,
    Without,
}

impl Days {
    pub const ALL: [Days; 5] = [Days::Overdue, Days::Today, Days::Week, Days::With, Days::Without];
}

/// How long ago a task was added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Age {
    Today,
    Week,
    Month,
    Older,
}

impl Age {
    pub const ALL: [Age; 4] = [Age::Today, Age::Week, Age::Month, Age::Older];

    pub fn word(self) -> &'static str {
        match self {
            Age::Today => "today",
            Age::Week => "week",
            Age::Month => "month",
            Age::Older => "older",
        }
    }

    fn query(self) -> &'static str {
        match self {
            Age::Today => "created: today",
            Age::Week => "created after: -7 days",
            Age::Month => "created after: -30 days",
            Age::Older => "created before: -30 days",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Whose {
    Me,
    MeOrNobody,
    Others,
    Nobody,
    /// By name.
    Person(String),
}

/// Which tasks a place shows, as Display's menus have it. Empty is all.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Only {
    pub date: Option<Days>,
    pub deadline: Option<Days>,
    pub added: Option<Age>,
    pub priorities: Vec<u8>,
    pub labels: Vec<String>,
    pub who: Option<Whose>,
    /// What was set in another app and has no menu here. It counts, and
    /// can be taken away.
    pub other: Vec<String>,
}

fn days(field: Field, d: Days) -> String {
    let name = if field == Field::Deadline { "deadline" } else { "date" };
    match d {
        Days::Overdue => format!("{name} before: today"),
        Days::Today => format!("{name}: today"),
        Days::Week => format!("({name} after: yesterday & {name} before: 7 days)"),
        Days::With => format!("!no {name}"),
        Days::Without => format!("no {name}"),
    }
}

/// A query's pieces between the "&"s that stand outside parentheses.
fn pieces(query: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let (mut deep, mut plain) = (0i32, false);
    for c in query.chars() {
        if c == '&' && deep == 0 && !plain {
            out.push(String::new());
            continue;
        }
        if !plain {
            deep += (c == '(') as i32 - (c == ')') as i32;
        }
        plain = c == '\\' && !plain;
        out.last_mut().unwrap().push(c);
    }
    out.into_iter().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect()
}

impl Only {
    pub fn of(place: &Place, w: &World) -> Only {
        let v = place.view(w);
        // (The view set for everybody in a project may have JSON here,
        // whose form Todoist doesn't document.)
        Only::read(v.filtered_by.as_deref().filter(|q| !q.trim_start().starts_with(['{', '['])).unwrap_or(""), v.deadline.as_deref().unwrap_or(""))
    }

    pub fn is_empty(&self) -> bool {
        *self == Only::default()
    }

    /// How many of the menus say something.
    pub fn count(&self) -> usize {
        self.date.is_some() as usize + self.deadline.is_some() as usize + self.added.is_some() as usize + !self.priorities.is_empty() as usize + !self.labels.is_empty() as usize + self.who.is_some() as usize + self.other.len()
    }

    pub fn read(query: &str, deadline: &str) -> Only {
        let mut out = Only::default();
        for p in pieces(query).into_iter().chain(pieces(deadline)) {
            if !out.take(&p) {
                out.other.push(p);
            }
        }
        out
    }

    /// One piece, when a menu has it.
    fn take(&mut self, piece: &str) -> bool {
        let same = |a: &str, b: &str| a.split_whitespace().collect::<String>().eq_ignore_ascii_case(&b.split_whitespace().collect::<String>());
        for d in Days::ALL {
            if self.date.is_none()
                && (same(piece, &days(Field::Date, d)) || (d == Days::Overdue && same(piece, "overdue")) || (d == Days::Today && same(piece, "today")) || (d == Days::Week && same(piece, "7 days")))
            {
                self.date = Some(d);
                return true;
            }
            if self.deadline.is_none() && same(piece, &days(Field::Deadline, d)) {
                self.deadline = Some(d);
                return true;
            }
        }
        // (No date is read in what is left, so any day will do to read it
        // against.)
        let c = Context::new(jiff::Zoned::default(), &Default::default());
        let Ok([part]) = <[_; 1]>::try_from(filter::read(piece, &c)) else { return false };
        let Ok(node) = part.what else { return false };
        // (However it is written: “added” is “created” to Todoist.)
        let reads = |q: &str| filter::read(q, &c).into_iter().next().and_then(|p| p.what.ok());
        if self.added.is_none()
            && let Some(age) = Age::ALL.into_iter().find(|a| reads(a.query()).as_ref() == Some(&node))
        {
            self.added = Some(age);
            return true;
        }
        let each: Vec<Node> = match &node {
            Node::Or(all) => all.clone(),
            n => vec![n.clone()],
        };
        let me = Node::Is(Test::AssignedTo(Who::Me));
        let nobody = Node::Not(Node::Is(Test::Assigned).into());
        let priorities: Vec<u8> = each.iter().filter_map(|n| if let Node::Is(Test::Priority(p)) = n { Some(*p) } else { None }).collect();
        let labels: Vec<String> = each.iter().filter_map(|n| if let Node::Is(Test::Label(g)) = n { g.exact() } else { None }).collect();
        if self.priorities.is_empty() && priorities.len() == each.len() {
            self.priorities = priorities;
            self.priorities.sort();
            self.priorities.dedup();
        } else if self.labels.is_empty() && labels.len() == each.len() {
            self.labels = labels;
        } else if self.who.is_some() {
            return false;
        } else if each.len() == 2 && each.contains(&me) && each.contains(&nobody) {
            self.who = Some(Whose::MeOrNobody);
        } else if each.len() == 1 {
            self.who = Some(match &each[0] {
                n if *n == me => Whose::Me,
                n if *n == nobody => Whose::Nobody,
                Node::Is(Test::AssignedTo(Who::Others)) => Whose::Others,
                Node::Is(Test::AssignedTo(Who::Named(g))) => match g.exact() {
                    Some(n) => Whose::Person(n),
                    None => return false,
                },
                _ => return false,
            });
        } else {
            return false;
        }
        true
    }

    /// As Todoist keeps it: a query, and one about deadlines alone.
    pub fn queries(&self) -> (Option<String>, Option<String>) {
        let any = |all: Vec<String>| match all.len() {
            0 => None,
            1 => all.into_iter().next(),
            _ => Some(format!("({})", all.join(" | "))),
        };
        let mut all: Vec<String> = Vec::new();
        all.extend(self.date.map(|d| days(Field::Date, d)));
        all.extend(self.added.map(|a| a.query().to_owned()));
        all.extend(any(self.priorities.iter().map(|p| format!("p{p}")).collect()));
        all.extend(any(self.labels.iter().map(|l| format!("@{}", quote(l))).collect()));
        all.extend(self.who.as_ref().map(|w| match w {
            Whose::Me => "assigned to: me".into(),
            Whose::MeOrNobody => "(assigned to: me | !assigned)".into(),
            Whose::Others => "assigned to: others".into(),
            Whose::Nobody => "!assigned".into(),
            Whose::Person(n) => format!("assigned to: {}", quote(n)),
        }));
        all.extend(self.other.iter().cloned());
        ((!all.is_empty()).then(|| all.join(" & ")), self.deadline.map(|d| days(Field::Deadline, d)))
    }

    /// What each task has to be.
    pub fn nodes(&self, c: &Context) -> Vec<Node> {
        let (query, deadline) = self.queries();
        [query, deadline].into_iter().flatten().flat_map(|q| filter::read(&q, c)).filter_map(|p| p.what.ok()).collect()
    }
}

/// What a task gets that is added to a filter's list: what the query says
/// of every task in it, as far as one task can have it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Gives {
    pub day: Option<jiff::civil::Date>,
    /// 1 to 4, 1 the most urgent.
    pub priority: Option<u8>,
    pub labels: Vec<String>,
    pub project: Option<crate::Id>,
}

pub fn gives(w: &World, query: &str, c: &Context) -> Gives {
    let mut out = Gives::default();
    let Some(node) = filter::read(query, c).into_iter().next().and_then(|p| p.what.ok()) else { return out };
    out.day = day_of(&node, c);
    let all = match &node {
        Node::And(all) => all.as_slice(),
        n => std::slice::from_ref(n),
    };
    for n in all {
        match n {
            Node::Is(Test::Priority(p)) => out.priority = Some(*p),
            Node::Is(Test::Label(g)) => out.labels.extend(g.exact().map(|l| own_name(w, &l))),
            Node::Is(Test::Project(g) | Test::Projects(g)) => out.project = w.projects.values().find(|p| !p.archived && g.is(&p.name)).map(|p| p.id.clone()),
            _ => {}
        }
    }
    out
}

/// The name of a label in an account's own letters: a query has it in
/// small ones once it is read.
pub fn own_name(w: &World, read: &str) -> String {
    let same = |l: &str| l.to_lowercase() == read.to_lowercase();
    w.labels.values().map(|l| l.name.clone()).chain(w.shared_labels()).find(|l| same(l)).unwrap_or_else(|| read.to_owned())
}

impl Glob {
    /// The name itself, when it has no wildcard.
    pub fn exact(&self) -> Option<String> {
        self.chars().iter().copied().collect()
    }
}

/// The date a filter's list is about when it is about one day ("today"):
/// what a task that is added there gets.
pub fn day_of(node: &Node, c: &Context) -> Option<jiff::civil::Date> {
    match node {
        Node::Is(Test::When(Field::Due | Field::Date, Side::On, Moment::Day(d))) => Some(*d),
        Node::Is(Test::Within(n)) if *n > 0 => Some(c.now.date()),
        Node::Is(Test::When(Field::Due | Field::Date, Side::Before, Moment::Day(d))) if *d > c.now.date() => Some(plus(*d, -1).min(c.now.date())),
        Node::And(all) => all.iter().find_map(|n| day_of(n, c)),
        Node::Or(all) => all.iter().filter_map(|n| day_of(n, c)).min(),
        _ => None,
    }
}
