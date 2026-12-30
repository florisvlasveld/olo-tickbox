//! One line of text read as a task, as Todoist's Quick Add does:
//! `Call the plumber tomorrow 9:00 #Kitchen /Water @phone p1 {fri} !30mb`.
//! What isn't understood stays in the name, and what stands after a `//` is
//! the description.

use std::ops::Range;

use jiff::{Zoned, civil::Date};
use serde::{Deserialize, Serialize};

use crate::{
    model::{At, Due, Id, Project, Remind, World, by_key},
    when::{self, Context, What},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Date,
    Deadline,
    Duration,
    Priority,
    Project,
    Section,
    Label,
    Reminder,
    Person,
    /// The "//" and all that follows it.
    Description,
}

/// Words that were understood, and where they stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub span: Range<usize>,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Quick {
    /// What is left of the line.
    pub title: String,
    pub due: Option<Due>,
    /// "no date" was typed: not even the place's own date.
    pub undated: bool,
    pub deadline: Option<Date>,
    pub minutes: Option<i64>,
    /// As Todoist's API has it: 4 the most urgent.
    pub priority: Option<u8>,
    pub project: Option<Id>,
    pub section: Option<Id>,
    /// Names; one that isn't a label yet becomes one.
    pub labels: Vec<String>,
    /// Whose it is, by the "+" and a name.
    pub who: Option<Id>,
    pub reminders: Vec<Remind>,
    /// As it was typed: nothing in it is read.
    pub description: String,
    pub marks: Vec<Mark>,
}

/// What the person has said of a line's words, other than by typing them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Meant {
    /// Words that are ordinary text.
    pub plain: Vec<String>,
    /// The projects, sections and people that were taken from a list of
    /// names, the last one at the end. Two can have one name.
    pub picked: Vec<String>,
}

impl Meant {
    /// Where one comes among others of its name: the last that was picked is
    /// the first.
    fn turn(&self, id: &str) -> usize {
        self.picked.iter().rev().position(|p| p == id).unwrap_or(usize::MAX)
    }
}

/// The projects a line can name. Of those with one name the first is the one
/// that was picked, then the one the task is made in, then the one that comes
/// first in the sidebar.
fn projects<'a>(w: &'a World, into: Option<&str>, meant: &Meant) -> Vec<&'a Project> {
    let mut all: Vec<&Project> = w.projects.values().map(|p| &**p).filter(|p| !p.archived).collect();
    let turn = |p: &Project| (meant.turn(&p.id), into != Some(&*p.id), p.workspace.is_some(), p.parent.is_some() || p.folder.is_some());
    all.sort_by(|a, b| turn(a).cmp(&turn(b)).then_with(|| by_key((&a.key, a.order), (&b.key, b.order))).then_with(|| a.id.cmp(&b.id)));
    all
}

/// A name at the start of `rest`, in any case, up to the end of a word.
/// Of several that fit, the longest, and the first of those.
fn named<'a, T>(rest: &str, all: impl Iterator<Item = (&'a str, T)>) -> Option<(T, usize)> {
    let mut best: Option<(T, usize)> = None;
    for (name, it) in all.filter(|(n, _)| !n.is_empty()) {
        let (mut r, mut n, mut len) = (rest.chars(), name.chars(), 0);
        let fits = loop {
            match n.next() {
                None => break r.next().is_none_or(|c| c.is_whitespace() || c == ','),
                Some(a) => match r.next() {
                    Some(b) if a == b || a.to_lowercase().eq(b.to_lowercase()) => len += b.len_utf8(),
                    _ => break false,
                },
            }
        };
        if fits && best.as_ref().is_none_or(|(_, l)| len > *l) {
            best = Some((it, len));
        }
    }
    best
}

/// The names a project's people go by: whole, and the first name alone
/// where it says enough.
pub fn people(w: &World, project: &str) -> Vec<(String, Id)> {
    let all = w.assignable(project);
    let first = |n: &str| when::fold(n.split_whitespace().next().unwrap_or(""));
    let mut out: Vec<(String, Id)> = all.iter().map(|p| (p.name.clone(), p.id.clone())).collect();
    for p in all.iter().filter(|p| p.name.contains(' ') && all.iter().filter(|o| first(&o.name) == first(&p.name)).count() == 1) {
        out.push((p.name.split_whitespace().next().unwrap_or("").to_owned(), p.id.clone()));
    }
    out
}

fn word(rest: &str) -> &str {
    &rest[..rest.find(char::is_whitespace).unwrap_or(rest.len())]
}

/// The sign that a description follows.
pub const ABOUT: &str = "//";

/// Where the description begins: at the first "//" that stands by itself
/// after something else. (An address has one too, and so has code.)
fn about(line: &str) -> Option<usize> {
    let alone = |i: usize| line[..i].ends_with(char::is_whitespace) && line[i + ABOUT.len()..].chars().next().is_none_or(char::is_whitespace);
    line.match_indices(ABOUT).map(|(i, _)| i).find(|i| alone(*i) && !line[..*i].trim().is_empty())
}

/// A line, read against the names there are. `into` is the project it goes
/// to when the line names none: its sections are the ones `/` finds.
pub fn read(line: &str, w: &World, c: &Context, into: Option<&str>, meant: &Meant) -> Quick {
    within(line, line, w, c, into, meant)
}

/// The words that were typed in a title while it was changed, read as a new
/// line's are.
pub fn reread(t: &Typed, w: &World, c: &Context, into: Option<&str>, meant: &Meant) -> Quick {
    within(&t.line, &t.seen(), w, c, into, meant)
}

/// What stands for a letter that isn't read.
const HAD: &str = "\u{1}";

/// The signs a word can begin with.
const SIGNS: [char; 7] = ['#', '＃', '@', '/', '+', '!', '{'];

type Ranges = Vec<Range<usize>>;

/// A title that is being typed in, and which letters of it were typed since.
/// The words it had are ordinary text, also when they are a date: only what is
/// typed is read.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Typed {
    line: String,
    /// The letters it had.
    had: Ranges,
    /// What it was before each change: typing that is taken back brings back
    /// what was there, and types nothing.
    #[serde(skip)]
    before: Vec<(String, Ranges)>,
}

impl Typed {
    pub fn new(title: &str) -> Typed {
        Typed { line: title.to_owned(), had: std::iter::once(0..title.len()).collect(), before: Vec::new() }
    }

    pub fn line(&self) -> &str {
        &self.line
    }

    /// The field has another text now, with the cursor at `caret`. `undone`
    /// when that is because typing was taken back.
    pub fn now(&mut self, line: &str, caret: usize, undone: bool) {
        if line == self.line {
            return;
        }
        let known = || self.before.iter().rfind(|(l, _)| l == line).map(|(_, had)| had.clone());
        let had = undone.then(known).flatten().unwrap_or_else(|| self.kept(line, caret));
        self.before.push((std::mem::replace(&mut self.line, line.to_owned()), std::mem::replace(&mut self.had, had)));
    }

    /// Where the letters it had are in `line`. One piece of the text was
    /// replaced, and the cursor is after what came for it.
    fn kept(&self, line: &str, caret: usize) -> Ranges {
        let was = &*self.line;
        let alike = |a: &str, b: &str| a.chars().zip(b.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
        let (from, after) = match line.get(caret..).and_then(|after| Some((was.strip_suffix(after)?, after))) {
            Some((before, after)) => (alike(before, &line[..caret]), after.len()),
            None => {
                let from = alike(was, line);
                let after = was[from..].chars().rev().zip(line[from..].chars().rev()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
                (from, after)
            }
        };
        let (old, new) = (was.len() - after, line.len() - after);
        let ahead = self.had.iter().map(|r| r.start..r.end.min(from));
        let behind = self.had.iter().map(|r| r.start.max(old)..r.end).filter(|r| !r.is_empty()).map(|r| r.start - old + new..r.end - old + new);
        ahead.chain(behind).filter(|r| !r.is_empty()).collect()
    }

    /// The line with only the words to read in it. The others are as long as
    /// they were and say nothing. A word is read when all of it was typed, or a
    /// letter or a figure, or the sign before it: a comma after a day isn't
    /// enough.
    pub fn seen(&self) -> String {
        let mut out = String::with_capacity(self.line.len());
        for piece in self.line.split_inclusive(|c: char| c.is_whitespace() || c == ',') {
            let word = piece.trim_end_matches(|c: char| c.is_whitespace() || c == ',');
            let at = out.len();
            let typed = |i: usize| !self.had.iter().any(|r| r.contains(&(at + i)));
            if word.char_indices().all(|(i, _)| typed(i)) || word.char_indices().any(|(i, c)| (c.is_alphanumeric() || i == 0 && SIGNS.contains(&c)) && typed(i)) {
                out.push_str(word);
            } else {
                out.push_str(&HAD.repeat(word.len()));
            }
            out.push_str(&piece[word.len()..]);
        }
        out
    }
}

/// `whole` is the line, and `line` as much of it as is read.
fn within(whole: &str, line: &str, w: &World, c: &Context, into: Option<&str>, meant: &Meant) -> Quick {
    let mut q = Quick::default();
    let plain = &meant.plain;
    let about = about(line).filter(|_| !plain.iter().any(|p| p == ABOUT)).map(|i| whole.split_at(i));
    let (line, whole) = about.map_or((line, whole), |(before, _)| (&line[..before.len()], before));
    let is_plain = |span: &Range<usize>| plain.iter().any(|p| *p == line[span.clone()]);
    let mut at = 0;
    let starts: Vec<usize> = line.char_indices().filter(|(i, ch)| !ch.is_whitespace() && line[..*i].chars().next_back().is_none_or(char::is_whitespace)).map(|(i, _)| i).collect();
    let (mut section_at, mut person_at): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    for i in starts {
        if i < at {
            continue;
        }
        let rest = &line[i..];
        let first = rest.chars().next().unwrap_or(' ');
        let after = &rest[first.len_utf8()..];
        let mut mark = |q: &mut Quick, len: usize, kind: Kind| -> bool {
            let span = i..i + len;
            if is_plain(&span) {
                return false;
            }
            at = span.end;
            q.marks.push(Mark { span, kind });
            true
        };
        match first {
            '#' | '＃' => {
                if let Some((p, n)) = named(after, projects(w, into, meant).into_iter().map(|p| (p.name.as_str(), p.id.clone())))
                    && mark(&mut q, first.len_utf8() + n, Kind::Project)
                {
                    q.project = Some(p);
                }
            }
            '/' => section_at.push(i),
            '+' => person_at.push(i),
            '@' => {
                let known = named(after, w.labels.values().map(|l| (l.name.as_str(), l.name.clone())));
                // ("@9:00" is a time, "@" by itself nothing.)
                let new = Some(word(after)).filter(|n| !n.is_empty() && !n.starts_with(|c: char| c.is_ascii_digit())).map(|n| (n.trim_end_matches(',').to_owned(), n.trim_end_matches(',').len()));
                if let Some((name, n)) = known.or(new)
                    && mark(&mut q, 1 + n, Kind::Label)
                    && !q.labels.contains(&name)
                {
                    q.labels.push(name);
                }
            }
            'p' | 'P' if matches!(word(rest), "p1" | "p2" | "p3" | "p4" | "P1" | "P2" | "P3" | "P4") => {
                if mark(&mut q, 2, Kind::Priority) {
                    q.priority = Some(5 - (rest.as_bytes()[1] - b'0'));
                }
            }
            '{' => {
                if let Some(end) = after.find('}')
                    && let Some(What::Once(day)) = when::read(&after[..end], c).map(|f| f.what)
                    && mark(&mut q, end + 2, Kind::Deadline)
                {
                    q.deadline = Some(day.day(c.now.time_zone()));
                }
            }
            '!' if !after.is_empty() => {
                if let Some((r, n)) = reminder(after, c)
                    && mark(&mut q, 1 + n, Kind::Reminder)
                {
                    q.reminders.push(r);
                }
            }
            _ => {}
        }
    }
    let project = q.project.clone().or_else(|| into.map(Id::from)).or_else(|| w.inbox().cloned());
    if let Some(p) = project {
        // (The people are those of the project it goes to.)
        if w.projects.get(&p).is_some_and(|p| p.assigns()) {
            let mut all = people(w, &p);
            all.sort_by_key(|(_, id)| meant.turn(id));
            for i in person_at {
                if let Some((who, n)) = named(&line[i + 1..], all.iter().map(|(n, id)| (n.as_str(), id.clone())))
                    && !is_plain(&(i..i + 1 + n))
                {
                    q.who = Some(who);
                    q.marks.push(Mark { span: i..i + 1 + n, kind: Kind::Person });
                    break;
                }
            }
        }
        let mut sections = w.sections_of(&p);
        sections.sort_by_key(|s| meant.turn(&s.id));
        for i in section_at {
            if let Some((s, n)) = named(&line[i + 1..], sections.iter().map(|s| (s.name.as_str(), s.id.clone())))
                && !is_plain(&(i..i + 1 + n))
            {
                q.section = Some(s);
                q.marks.push(Mark { span: i..i + 1 + n, kind: Kind::Section });
                break;
            }
        }
    }
    // Then a length, and a date in what is left.
    let mut taken: Vec<Range<usize>> = q.marks.iter().map(|m| m.span.clone()).collect();
    for p in plain {
        taken.extend(line.match_indices(p.as_str()).map(|(i, p)| i..i + p.len()));
    }
    // (The "1h" of "for 1h" would be one o'clock by itself.)
    let length = when::find_duration(line, c, &taken);
    taken.extend(length.iter().map(|(span, _)| span.clone()));
    if let Some(f) = when::find(line, c, &taken) {
        q.due = f.due();
        q.undated = f.what == What::Never;
        q.minutes = f.minutes;
        q.marks.push(Mark { span: f.span, kind: Kind::Date });
    }
    if q.minutes.is_none()
        && let Some((span, m)) = length
    {
        q.minutes = Some(m);
        q.marks.push(Mark { span, kind: Kind::Duration });
    }
    q.marks.sort_by_key(|m| m.span.start);
    let mut left = String::with_capacity(whole.len());
    let mut from = 0;
    for m in &q.marks {
        left.push_str(&whole[from..m.span.start]);
        from = m.span.end;
    }
    left.push_str(&whole[from..]);
    q.title = left.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((before, said)) = about {
        q.description = said[ABOUT.len()..].trim().to_owned();
        q.marks.push(Mark { span: before.len()..before.len() + said.len(), kind: Kind::Description });
    }
    q
}

/// What stands after a "!": "30mb", "30 min before", "2h30m", "later",
/// "tmr 3pm", "every sat 9am". And how much of the text it takes.
pub fn reminder(text: &str, c: &Context) -> Option<(Remind, usize)> {
    let first = word(text);
    let from_now = |m: i64| -> Option<Remind> {
        let t: Zoned = c.now.checked_add(jiff::Span::new().try_minutes(m).ok()?).ok()?;
        Some(Remind::At(Due::on(At::Local(t.date().at(t.hour(), t.minute(), 0, 0)))))
    };
    if when::fold(first) == "later" {
        let t = c.now.checked_add(jiff::Span::new().hours(4)).ok()?;
        return Some((Remind::At(Due::on(At::Local(t.date().at(t.hour(), 0, 0, 0)))), first.len()));
    }
    // "30mb", "1hb".
    if let Some(m) = first.strip_suffix('b').and_then(when::minutes) {
        return Some((Remind::Before(m as i64), first.len()));
    }
    // "30m before", "30 min before", and with nothing after it: from now.
    let ends: Vec<usize> = text.char_indices().filter(|(_, ch)| ch.is_whitespace()).map(|(i, _)| i).chain([text.len()]).collect();
    let before = ["before", "voor", "ervoor", "van tevoren", "vorher", "antes"];
    for (n, end) in ends.iter().enumerate().take(4) {
        let said = when::fold(&text[..*end]);
        for b in before {
            if let Some(amount) = said.strip_suffix(b).map(str::trim)
                && let Some(m) = amount_of(amount)
            {
                return Some((Remind::Before(m), *end));
            }
        }
        if n == 0
            && let Some(m) = when::minutes(&said)
            && !ends.iter().take(3).any(|e| before.iter().any(|b| when::fold(&text[..*e]).ends_with(b)))
        {
            return Some((from_now(m as i64)?, *end));
        }
    }
    // A date or a repeat: the most words that make one.
    ends.iter().take(8).rev().find_map(|end| {
        let f = when::read(&text[..*end], c)?;
        let due = match f.what {
            What::Never => return None,
            // (A day without a time rings at nine.)
            What::Once(At::Day(d)) => Due::on(At::Local(d.at(9, 0, 0, 0))),
            _ => f.due()?,
        };
        Some((Remind::At(due), *end))
    })
}

/// "30 min", "1 hour", "2 dagen" as minutes.
fn amount_of(said: &str) -> Option<i64> {
    if let Some(m) = when::minutes(said) {
        return Some(m as i64);
    }
    let (n, unit) = said.split_once(' ')?;
    let n: i64 = n.parse().ok()?;
    let each = match unit.trim() {
        "min" | "mins" | "minute" | "minutes" | "minuut" | "minuten" | "minuto" | "minutos" => 1,
        "h" | "hr" | "hrs" | "hour" | "hours" | "uur" | "stunde" | "stunden" | "hora" | "horas" => 60,
        "day" | "days" | "dag" | "dagen" | "tag" | "tage" | "dia" | "dias" => 24 * 60,
        "week" | "weeks" | "weken" | "woche" | "wochen" | "semana" | "semanas" => 7 * 24 * 60,
        _ => return None,
    };
    n.checked_mul(each)
}

/// What the person is in the middle of typing: a project, section, label
/// or somebody's name, to offer names for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub kind: Kind,
    /// What was typed of it so far.
    pub so_far: String,
    /// The sign and what follows it, up to the cursor.
    pub span: Range<usize>,
}

pub fn asking(line: &str, cursor: usize) -> Option<Asking> {
    let before = line.get(..cursor)?;
    let i = before.rfind(['#', '＃', '/', '@', '+'])?;
    if !before[..i].chars().next_back().is_none_or(char::is_whitespace) {
        return None;
    }
    let sign = before[i..].chars().next()?;
    let so_far = &before[i + sign.len_utf8()..];
    // (Names have spaces; after three words it is a sentence.)
    if so_far.starts_with(' ') || so_far.split(' ').count() > 3 {
        return None;
    }
    let kind = match sign {
        '#' | '＃' => Kind::Project,
        '/' => Kind::Section,
        '+' => Kind::Person,
        _ => Kind::Label,
    };
    Some(Asking { kind, so_far: so_far.to_owned(), span: i..cursor })
}

/// Pasted text as names of tasks: a line each, without the marks of a
/// list.
pub fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| {
            let l = l.trim();
            let l = ["- [ ] ", "- [x] ", "* ", "- ", "• "].iter().find_map(|m| l.strip_prefix(m)).unwrap_or(l);
            l.trim().to_owned()
        })
        .filter(|l| !l.is_empty())
        .collect()
}
