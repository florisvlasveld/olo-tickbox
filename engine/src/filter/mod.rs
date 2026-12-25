//! Todoist's filter queries, read into a tree and matched against the copy
//! on this computer, so that a filter works without a network.
//!
//! The words are Doist's own (`words.txt`, which `tools/filter-words`
//! writes), in the account's language and in English. The rules are those
//! of their TypeScript SDK: `!` binds first, then `&`, then `|`; a comma
//! begins another list; a backslash makes the next character ordinary; and
//! what is no keyword is a date. What each query finds follows Todoist's
//! help centre, and `docs/HACKING.md` lists where that leaves something
//! open.

use std::{collections::HashMap, sync::OnceLock};

use jiff::{Timestamp, Zoned, civil::Date, civil::DateTime, tz::TimeZone};

use crate::{
    model::{At, Id, Task, World},
    when::{self, Context, What, fold, plus},
};

const WORDS: &str = include_str!("words.txt");

/// Todoist's most for a query.
pub const LONGEST: usize = 1024;

/// Parentheses in parentheses: deeper than this isn't read.
const DEEPEST: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Left,
    Right,
    Not,
    And,
    Or,
    Is(&'static str),
    /// Words no keyword claims.
    Date,
}

/// What stands where the query stops making sense.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Fault {
    Empty,
    /// It ends where something should follow.
    Ends,
    /// A parenthesis without its other half.
    Open,
    /// This can't stand here.
    Here(String),
    /// These words are no keyword and no date this app reads.
    Unread(String),
    TooLong,
}

/// One list of a filter: what stands between two commas.
#[derive(Debug, Clone)]
pub struct Part {
    pub text: String,
    /// It is about dates, so it is sorted by date and else by priority.
    pub dates: bool,
    pub what: Result<Node, Fault>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Or(Vec<Node>),
    And(Vec<Node>),
    Not(Box<Node>),
    Is(Test),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The date, or the deadline for a task without one.
    Due,
    Date,
    Deadline,
    Added,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Before,
    On,
    After,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Day(Date),
    Time(DateTime),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Who {
    Me,
    Others,
    Named(Glob),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Test {
    /// 1 to 4, as a person says it.
    Priority(u8),
    Project(Glob),
    /// With the projects under it, or those of a folder.
    Projects(Glob),
    Section(Glob),
    Label(Glob),
    NoLabels,
    When(Field, Side, Moment),
    /// The next so many days from today on, or the last.
    Within(i32),
    Overdue,
    NoDue,
    NoDate,
    NoDeadline,
    NoTime,
    Repeats,
    Shared,
    Assigned,
    AssignedTo(Who),
    AssignedBy(Who),
    AddedBy(Who),
    Subtask,
    All,
    Search(Vec<Glob>),
    Workspace(Glob),
    Uncompletable,
}

/// A name with `*` for any characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glob(Vec<Option<char>>);

impl Glob {
    /// From the query's own characters, with its backslashes.
    fn new(text: &[char]) -> Glob {
        let mut out = Vec::new();
        let mut plain = false;
        for &c in text {
            match c {
                '\\' if !plain => plain = true,
                '*' if !plain => out.push(None),
                c => {
                    out.extend(c.to_lowercase().map(Some));
                    plain = false;
                }
            }
        }
        while out.last().is_some_and(|c| c.is_some_and(char::is_whitespace)) {
            out.pop();
        }
        Glob(out)
    }

    /// The whole of a name.
    pub fn is(&self, name: &str) -> bool {
        let name: Vec<char> = name.trim().chars().flat_map(char::to_lowercase).collect();
        let (mut i, mut j) = (0, 0);
        let mut star: Option<(usize, usize)> = None;
        while j < name.len() {
            match self.0.get(i) {
                Some(Some(c)) if *c == name[j] => (i, j) = (i + 1, j + 1),
                Some(None) => {
                    star = Some((i, j));
                    i += 1;
                }
                _ => match star {
                    Some((s, at)) => {
                        star = Some((s, at + 1));
                        (i, j) = (s + 1, at + 1);
                    }
                    None => return false,
                },
            }
        }
        self.0[i..].iter().all(Option::is_none)
    }

    /// Somewhere in a text.
    fn within(&self, text: &str) -> bool {
        let mut any = vec![None];
        any.extend(self.0.iter().copied());
        any.push(None);
        Glob(any).is(text)
    }

    /// Its characters; None is a wildcard.
    pub fn chars(&self) -> &[Option<char>] {
        &self.0
    }

    fn plain(&self) -> String {
        self.0.iter().map(|c| c.unwrap_or('*')).collect()
    }
}

/// A name as a query has it: the characters that mean something else
/// get a backslash.
pub fn quote(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if operator(c) || matches!(c, ',' | '\\' | '*') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A language's patterns, in the order they are tried.
type Words = Vec<(&'static str, &'static str)>;

fn words(lang: &str) -> &'static Words {
    static ALL: OnceLock<HashMap<&'static str, Words>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let mut all: HashMap<&'static str, Words> = HashMap::new();
        let mut now = "";
        for l in WORDS.lines().filter(|l| !l.is_empty() && !l.starts_with("# ") && *l != "#") {
            if let Some(code) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                now = code;
            } else if let Some((kind, pattern)) = l.split_once(' ') {
                all.entry(now).or_default().push((kind, pattern));
            }
        }
        all
    });
    let code = lang.to_lowercase().replace('-', "_");
    let code = match code.as_str() {
        "zh_hans" => "zh_cn",
        "zh_hant" => "zh_tw",
        c => c,
    };
    all.get(code).or_else(|| all.get(code.split('_').next().unwrap_or(""))).unwrap_or(&all["en"])
}

fn operator(c: char) -> bool {
    matches!(c, '(' | ')' | '!' | '&' | '|')
}

fn alike(a: char, b: char) -> bool {
    a == b || fold(a.encode_utf8(&mut [0; 4])) == fold(b.encode_utf8(&mut [0; 4]))
}

fn blank(q: &[char], mut at: usize) -> usize {
    while q.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

/// Whether a pattern stands here: where it ends, and what it holds.
fn fits(pattern: &str, q: &[char], at: usize) -> Option<(usize, std::ops::Range<usize>)> {
    let mut at = blank(q, at);
    let mut held = at..at;
    let mut rest = pattern.chars();
    while let Some(p) = rest.next() {
        match p {
            '~' => at = blank(q, at),
            'P' => {
                q.get(at).filter(|c| ('1'..='4').contains(*c))?;
                held = at..at + 1;
                at += 1;
            }
            'N' => {
                let from = at;
                at += (q.get(at) == Some(&'-')) as usize;
                q.get(at).filter(|c| ('1'..='9').contains(*c))?;
                while q.get(at).is_some_and(char::is_ascii_digit) {
                    at += 1;
                }
                held = from..at;
            }
            '*' => {
                let from = at;
                while let Some(c) = q.get(at) {
                    match c {
                        '\\' if at + 1 < q.len() => at += 2,
                        '\\' | ',' => break,
                        c if operator(*c) => break,
                        _ => at += 1,
                    }
                }
                if at == from {
                    return None;
                }
                // (Some have words after the name: "{…}", and Japanese
                // says "2016-10-26 の前の日付". The name is as long as
                // those allow.)
                let after = rest.as_str();
                if !after.is_empty() {
                    return (from + 1..=at).rev().find_map(|k| fits(after, q, k).map(|f| (f.0, from..k)));
                }
                held = from..at;
            }
            p => {
                q.get(at).filter(|c| alike(**c, p))?;
                at += 1;
            }
        }
    }
    Some((blank(q, at), held))
}

struct Lexed {
    token: Token,
    /// What it holds: a name, a date, a figure.
    held: std::ops::Range<usize>,
    from: usize,
}

fn lex(q: &[char], words: &Words) -> Vec<Lexed> {
    let mut out = Vec::new();
    let mut at = blank(q, 0);
    while at < q.len() {
        let one = match q[at] {
            '(' => Some(Token::Left),
            ')' => Some(Token::Right),
            '!' => Some(Token::Not),
            '&' => Some(Token::And),
            '|' => Some(Token::Or),
            _ => None,
        };
        if let Some(token) = one {
            out.push(Lexed { token, held: at..at, from: at });
            at = blank(q, at + 1);
            continue;
        }
        if let Some((kind, (end, held))) = words.iter().find_map(|(kind, p)| fits(p, q, at).filter(|f| f.0 > at).map(|f| (kind, f))) {
            out.push(Lexed { token: Token::Is(kind), held, from: at });
            at = end;
            continue;
        }
        let end = (at + 1..q.len()).find(|k| operator(q[*k])).unwrap_or(q.len());
        out.push(Lexed { token: Token::Date, held: at..end, from: at });
        at = end;
    }
    out
}

struct Reader<'a> {
    q: &'a [char],
    lexed: Vec<Lexed>,
    at: usize,
    deep: usize,
    c: &'a Context,
    words: &'static Words,
}

/// A node, and whether it is about dates.
type Read = Result<(Node, bool), Fault>;

impl Reader<'_> {
    fn peek(&self) -> Option<Token> {
        self.lexed.get(self.at).map(|l| l.token)
    }

    fn or(&mut self) -> Read {
        let (first, mut dates) = self.and()?;
        let mut all = vec![first];
        while self.peek() == Some(Token::Or) {
            self.at += 1;
            let (n, d) = self.and()?;
            all.push(n);
            dates &= d;
        }
        Ok((if all.len() == 1 { all.remove(0) } else { Node::Or(all) }, dates))
    }

    fn and(&mut self) -> Read {
        let (first, mut dates) = self.not()?;
        let mut all = vec![first];
        while self.peek() == Some(Token::And) {
            self.at += 1;
            let (n, d) = self.not()?;
            all.push(n);
            dates |= d;
        }
        Ok((if all.len() == 1 { all.remove(0) } else { Node::And(all) }, dates))
    }

    fn not(&mut self) -> Read {
        let mut times = 0;
        while self.peek() == Some(Token::Not) {
            self.at += 1;
            times += 1;
        }
        let (n, dates) = self.one()?;
        Ok((if times % 2 == 1 { Node::Not(n.into()) } else { n }, dates && times == 0))
    }

    fn one(&mut self) -> Read {
        let Some(l) = self.lexed.get(self.at) else { return Err(Fault::Ends) };
        let (token, held, from) = (l.token, l.held.clone(), l.from);
        self.at += 1;
        match token {
            Token::Left => {
                if self.deep >= DEEPEST {
                    return Err(Fault::Open);
                }
                self.deep += 1;
                let found = self.or()?;
                self.deep -= 1;
                match self.peek() {
                    Some(Token::Right) => self.at += 1,
                    Some(_) => return Err(self.here(self.at)),
                    None => return Err(Fault::Open),
                }
                Ok(found)
            }
            Token::Date => {
                let at = self.moment(&held)?;
                Ok((Node::Is(Test::When(Field::Due, Side::On, at)), true))
            }
            Token::Is(kind) => {
                let dates = matches!(kind, "DUE" | "DUE_BEFORE" | "DUE_AFTER" | "DEADLINE" | "DEADLINE_BEFORE" | "DEADLINE_AFTER" | "DATE" | "DATE_BEFORE" | "DATE_AFTER" | "OVERDUE" | "WITHIN_DAYS");
                Ok((Node::Is(self.test(kind, &held)?), dates))
            }
            _ => Err(Fault::Here(self.q[from..].iter().collect::<String>().trim().to_owned())),
        }
    }

    fn here(&self, at: usize) -> Fault {
        Fault::Here(self.lexed.get(at).map(|l| self.q[l.from..].iter().collect::<String>().trim().to_owned()).unwrap_or_default())
    }

    fn test(&self, kind: &str, held: &std::ops::Range<usize>) -> Result<Test, Fault> {
        let name = || Glob::new(&self.q[held.clone()]);
        let figure = || self.q[held.clone()].iter().collect::<String>();
        let when = |f: Field, s: Side| Ok(Test::When(f, s, self.moment(held)?));
        Ok(match kind {
            "PRIORITY" => Test::Priority(figure().parse().unwrap_or(4)),
            "NO_PRIORITY" => Test::Priority(4),
            "PROJECT" => Test::Projects(name()),
            "PROJECT_SINGLE" => Test::Project(name()),
            "SECTION" => Test::Section(name()),
            "LABEL" => Test::Label(name()),
            "NO_LABELS" => Test::NoLabels,
            "DUE" => return when(Field::Due, Side::On),
            "DUE_BEFORE" => return when(Field::Due, Side::Before),
            "DUE_AFTER" => return when(Field::Due, Side::After),
            "DEADLINE" => return when(Field::Deadline, Side::On),
            "DEADLINE_BEFORE" => return when(Field::Deadline, Side::Before),
            "DEADLINE_AFTER" => return when(Field::Deadline, Side::After),
            "DATE" => return when(Field::Date, Side::On),
            "DATE_BEFORE" => return when(Field::Date, Side::Before),
            "DATE_AFTER" => return when(Field::Date, Side::After),
            "CREATED" => return when(Field::Added, Side::On),
            "CREATED_BEFORE" => return when(Field::Added, Side::Before),
            "CREATED_AFTER" => return when(Field::Added, Side::After),
            "DUE_RECURRING" => Test::Repeats,
            "OVERDUE" => Test::Overdue,
            "WITHIN_DAYS" => Test::Within(figure().parse().map_err(|_| Fault::Unread(figure()))?),
            "NO_DUE_DATE" => Test::NoDue,
            "NO_DATE" => Test::NoDate,
            "NO_DEADLINE" => Test::NoDeadline,
            "NO_TIME" => Test::NoTime,
            "ADDED_BY" => Test::AddedBy(self.who(held)),
            "ASSIGNED_BY" => Test::AssignedBy(self.who(held)),
            "ASSIGNED_TO" => Test::AssignedTo(self.who(held)),
            "TO_ME" => Test::AssignedTo(Who::Me),
            "TO_OTHERS" => Test::AssignedTo(Who::Others),
            "SHARED" => Test::Shared,
            "ASSIGNED" => Test::Assigned,
            "SUBTASK" => Test::Subtask,
            "SEARCH" => Test::Search(self.q[held.clone()].split(|c| c.is_whitespace()).filter(|w| !w.is_empty()).map(Glob::new).collect()),
            "WORKSPACE_SINGLE" => Test::Workspace(name()),
            "UNCOMPLETABLE" => Test::Uncompletable,
            _ => Test::All,
        })
    }

    /// "me", "others" (in the account's language too) or a name.
    fn who(&self, held: &std::ops::Range<usize>) -> Who {
        let name = Glob::new(&self.q[held.clone()]);
        let said = fold(&name.plain());
        let is = |kind: &str| self.words.iter().filter(|w| w.0 == kind).any(|w| fold(w.1) == said || fold(w.1).rsplit(' ').next() == Some(&said));
        if said == "me" || is("TO_ME") {
            Who::Me
        } else if said == "others" || is("TO_OTHERS") {
            Who::Others
        } else {
            Who::Named(name)
        }
    }

    fn moment(&self, held: &std::ops::Range<usize>) -> Result<Moment, Fault> {
        let text: String = self.q[held.clone()].iter().filter(|c| **c != '\\').collect();
        moment(text.trim(), self.c).ok_or_else(|| Fault::Unread(text.trim().to_owned()))
    }
}

/// A date in a query. "first day" is the first of the month to come, and
/// "7 days" by itself is seven days from today.
fn moment(text: &str, c: &Context) -> Option<Moment> {
    if ["first day", "eerste dag", "erster tag", "primer dia"].contains(&fold(text).as_str()) {
        return c.now.date().last_of_month().tomorrow().ok().map(Moment::Day);
    }
    let found = when::read(text, c).or_else(|| text.starts_with(|c: char| c.is_ascii_digit()).then(|| when::read(&format!("+{text}"), c)).flatten())?;
    match found.what {
        What::Once(At::Day(d)) => Some(Moment::Day(d)),
        What::Once(At::Local(t)) => Some(Moment::Time(t)),
        What::Once(At::Fixed(t, _)) => Some(Moment::Time(t.to_zoned(c.now.time_zone().clone()).datetime())),
        _ => None,
    }
}

/// The lists of a query, each read by itself.
pub fn read(query: &str, c: &Context) -> Vec<Part> {
    let words = words(&c.lang);
    let mut parts: Vec<String> = vec![String::new()];
    let mut plain = false;
    for ch in query.chars() {
        if ch == ',' && !plain {
            parts.push(String::new());
            continue;
        }
        plain = ch == '\\' && !plain;
        parts.last_mut().unwrap().push(ch);
    }
    let long = query.chars().count() > LONGEST;
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (what, dates) = if long { (Err(Fault::TooLong), false) } else { part(p, c, words) };
            Part { text: p.to_owned(), dates, what }
        })
        .collect()
}

fn part(text: &str, c: &Context, words: &'static Words) -> (Result<Node, Fault>, bool) {
    let q: Vec<char> = text.chars().collect();
    let lexed = lex(&q, words);
    let mut r = Reader { q: &q, lexed, at: 0, deep: 0, c, words };
    match r.or() {
        Ok(_) if r.at < r.lexed.len() => (Err(if r.peek() == Some(Token::Right) { Fault::Open } else { r.here(r.at) }), false),
        Ok((n, dates)) => (Ok(n), dates),
        Err(f) => (Err(f), false),
    }
}

/// The first thing that is wrong with a query.
pub fn fault(query: &str, c: &Context) -> Option<Fault> {
    let parts = read(query, c);
    if parts.is_empty() {
        return Some(Fault::Empty);
    }
    parts.into_iter().find_map(|p| p.what.err())
}

/// What a query is matched against.
pub struct Against<'a> {
    w: &'a World,
    today: Date,
    tz: TimeZone,
}

impl<'a> Against<'a> {
    pub fn new(w: &'a World, now: &Zoned) -> Against<'a> {
        Against { w, today: now.date(), tz: now.time_zone().clone() }
    }

    pub fn holds(&self, n: &Node, t: &Task) -> bool {
        match n {
            Node::Or(all) => all.iter().any(|n| self.holds(n, t)),
            Node::And(all) => all.iter().all(|n| self.holds(n, t)),
            Node::Not(n) => !self.holds(n, t),
            Node::Is(test) => self.is(test, t),
        }
    }

    fn who(&self, who: &Who, id: Option<&Id>) -> bool {
        let Some(id) = id else { return false };
        let me = *id == self.w.user.id;
        match who {
            Who::Me => me,
            Who::Others => !me,
            Who::Named(name) => {
                let (n, e) = match self.w.people.get(id) {
                    Some(p) => (p.name.as_str(), p.email.as_str()),
                    None if me => (self.w.user.name.as_str(), self.w.user.email.as_str()),
                    None => return false,
                };
                name.is(n) || name.is(e)
            }
        }
    }

    /// The day and, if it has one, the time that a field says.
    fn field(&self, f: Field, t: &Task) -> Option<(Date, Option<DateTime>)> {
        let of = |a: &At| (a.day(&self.tz), a.time(&self.tz).map(|x| a.day(&self.tz).to_datetime(x)));
        let date = || t.due.as_ref().and_then(|d| d.at.as_ref()).map(of);
        let deadline = || t.deadline.map(|d| (d, None));
        match f {
            Field::Date => date(),
            Field::Deadline => deadline(),
            Field::Due => date().or_else(|| if t.due.is_none() { deadline() } else { None }),
            Field::Added => t.added.map(|a: Timestamp| a.to_zoned(self.tz.clone()).datetime()).map(|d| (d.date(), Some(d))),
        }
    }

    fn is(&self, test: &Test, t: &Task) -> bool {
        let w = self.w;
        let project = || w.projects.get(&t.project);
        match test {
            Test::Priority(p) => t.p() == *p,
            Test::Project(name) => project().is_some_and(|p| name.is(&p.name)),
            Test::Projects(name) => {
                let mut at = project();
                let folder = at.and_then(|p| p.folder.as_ref()).and_then(|f| w.folders.get(f));
                if folder.is_some_and(|f| name.is(&f.name)) {
                    return true;
                }
                for _ in 0..12 {
                    match at {
                        Some(p) if name.is(&p.name) => return true,
                        Some(p) => at = p.parent.as_ref().and_then(|q| w.projects.get(q)),
                        None => return false,
                    }
                }
                false
            }
            Test::Section(name) => t.section.as_ref().and_then(|s| w.sections.get(s)).is_some_and(|s| name.is(&s.name)),
            Test::Label(name) => t.labels.iter().any(|l| name.is(l)),
            Test::NoLabels => t.labels.is_empty(),
            Test::When(f, side, at) => {
                let Some((day, time)) = self.field(*f, t) else { return false };
                match (at, side) {
                    (Moment::Day(d), Side::Before) => day < *d,
                    (Moment::Day(d), Side::On) => day == *d,
                    (Moment::Day(d), Side::After) => day > *d,
                    // A task without a time is neither before nor after a
                    // time on its own day.
                    (Moment::Time(m), Side::Before) => time.map_or(day < m.date(), |x| x < *m),
                    (Moment::Time(m), Side::On) => time.is_some_and(|x| x.date() == m.date() && x.hour() == m.hour() && x.minute() == m.minute()),
                    (Moment::Time(m), Side::After) => time.map_or(day > m.date(), |x| x > *m),
                }
            }
            Test::Within(n) => {
                let Some((day, _)) = self.field(Field::Due, t) else { return false };
                let end = plus(self.today, *n);
                if *n > 0 { self.today <= day && day < end } else { end <= day && day < self.today }
            }
            Test::Overdue => self.field(Field::Due, t).is_some_and(|(day, _)| day < self.today),
            Test::NoDue => t.due.is_none() && t.deadline.is_none(),
            Test::NoDate => t.due.is_none(),
            Test::NoDeadline => t.deadline.is_none(),
            Test::NoTime => self.field(Field::Due, t).is_some_and(|(_, time)| time.is_none()),
            Test::Repeats => t.recurring(),
            Test::Shared => project().is_some_and(|p| p.shared),
            Test::Assigned => t.responsible.is_some(),
            Test::AssignedTo(who) => self.who(who, t.responsible.as_ref()),
            // "assigned by: me" is what this person gave to others.
            Test::AssignedBy(Who::Me) => t.responsible.as_ref().is_some_and(|r| *r != w.user.id) && self.who(&Who::Me, t.assigned_by.as_ref()),
            Test::AssignedBy(who) => t.responsible.is_some() && self.who(who, t.assigned_by.as_ref()),
            Test::AddedBy(who) => self.who(who, t.added_by.as_ref()),
            Test::Subtask => t.parent.is_some(),
            Test::All => true,
            Test::Search(all) => all.iter().all(|g| g.within(&t.title) || g.within(&t.description)),
            Test::Workspace(name) => match project().and_then(|p| p.workspace.as_ref()) {
                Some(id) => w.workspaces.get(id).is_some_and(|s| name.is(&s.name)),
                None => name.is("My projects"),
            },
            Test::Uncompletable => t.uncompletable(),
        }
    }
}
