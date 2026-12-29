//! Tickbox's words in the person's language, the one Olo is set to. The
//! words it shares with Olo's own programs (Cancel, Quit, Copy) are in
//! Olo's catalogs and the kit finds them. Its own are in `words/CODE.txt`
//! in this crate, in the format of Olo's, because a program beside Olo
//! can't add to Olo's catalogs.
//!
//! A word a person reads is handed over as [`w`], [`say!`] or [`count`]
//! with the English as a literal. The test below finds them so in the
//! code, and checks each is in every language.

use std::{collections::HashMap, fmt::Display, sync::OnceLock};

use jiff::{Timestamp, Zoned, civil::Date};
use olo_kit::{SharedString, clock, words as kit};
use tickbox_core::{
    World,
    filter::Fault,
    model::{At, Due, Notice, Remind, User},
    store::Trouble,
    when::{Context, weekday},
};

const CATALOGS: [(&str, &str); 12] = [
    ("de", include_str!("../words/de.txt")),
    ("es", include_str!("../words/es.txt")),
    ("fr", include_str!("../words/fr.txt")),
    ("hi", include_str!("../words/hi.txt")),
    ("it", include_str!("../words/it.txt")),
    ("ja", include_str!("../words/ja.txt")),
    ("ko", include_str!("../words/ko.txt")),
    ("nl", include_str!("../words/nl.txt")),
    ("pt-BR", include_str!("../words/pt-BR.txt")),
    ("ru", include_str!("../words/ru.txt")),
    ("zh-Hans", include_str!("../words/zh-Hans.txt")),
    ("zh-Hant", include_str!("../words/zh-Hant.txt")),
];

/// `english` in the language Olo is set to: from Tickbox's catalog, else
/// from Olo's, else as it is.
pub fn w(english: &'static str) -> SharedString {
    let language = kit::current();
    if language.code != "en"
        && let Some([first, ..]) = own(language.code).and_then(|words| words.get(english)).map(Vec::as_slice)
    {
        // (Not a literal: the kit shows it as it is, and doesn't look it
        // up again in Olo's catalog.)
        return SharedString::new(*first);
    }
    kit::of(english)
}

/// What words and times are written in: the language, and whether a clock has
/// 24 hours.
pub fn spoken() -> (&'static str, bool) {
    (kit::current().code, clock::twenty_four_hour())
}

/// What dates are read against: in the account's language, the desktop's
/// and English.
pub fn reads(now: Zoned, user: &User) -> Context {
    Context::new(now, user).at_desk(kit::current().code)
}

/// A sentence with its parts put in: `say!("Can't reach {}.", name)`.
#[macro_export]
macro_rules! say {
    ($pattern:literal $(, $part:expr)* $(,)?) => {
        $crate::words::fill($crate::words::w($pattern), &[$(&$part as &dyn std::fmt::Display),*])
    };
}

pub fn fill(pattern: SharedString, parts: &[&dyn Display]) -> String {
    kit::fill(&pattern, parts)
}

/// A sentence that counts something: `one` and `other` are the English,
/// with `{n}` where the figure goes. A catalog has it under `other`, with
/// a line for each of its language's forms.
pub fn count(n: usize, one: &'static str, other: &'static str) -> String {
    let language = kit::current();
    let figure = |s: &str| s.replace("{n}", &n.to_string());
    let Some(forms) = own(language.code).and_then(|words| words.get(other)) else { return figure(if n == 1 { one } else { other }) };
    let name = match language.counting.form(n as u64) {
        kit::Form::One => "one: ",
        kit::Form::Few => "few: ",
        kit::Form::Many => "many: ",
        kit::Form::Other => "other: ",
    };
    let form = forms.iter().find_map(|f| f.strip_prefix(name)).or_else(|| forms.last().map(|f| f.split_once(": ").map_or(*f, |f| f.1)));
    figure(form.unwrap_or(other))
}

type Catalog = HashMap<&'static str, Vec<&'static str>>;

/// The words in the language with this tag, read the first time a
/// language other than English is wanted.
fn own(code: &str) -> Option<&'static Catalog> {
    static READ: OnceLock<HashMap<&'static str, Catalog>> = OnceLock::new();
    READ.get_or_init(|| CATALOGS.iter().map(|(code, text)| (*code, read(text))).collect()).get(code)
}

/// A catalog: blocks apart by an empty line, the English and then the
/// translation (or a line for each form of a count). `#` begins a
/// comment.
fn read(text: &'static str) -> Catalog {
    let mut words = HashMap::new();
    let mut block: Vec<&'static str> = Vec::new();
    for line in text.lines().chain([""]) {
        if line.trim().is_empty() {
            if block.len() > 1 {
                words.insert(block[0], block[1..].to_vec());
            }
            block.clear();
        } else if !line.starts_with('#') {
            block.push(line);
        }
    }
    words
}

fn long(d: Date, short: bool, year: bool) -> String {
    let date = clock::written_date(d.year().into(), d.month() as u8, d.day() as u8, short, year);
    clock::with_weekday(weekday(d) as u8 - 1, &date, short)
}

/// A weekday in full, 0 for Monday, as it is written within a line. Olo's
/// catalogs have “dinsdag” beside “Zaterdag”, and a language writes all
/// seven alike.
pub fn weekday_in_line(day: u8) -> String {
    let name = clock::weekday_name(day, false);
    if clock::weekday_name(1, false).starts_with(char::is_lowercase) { first(name, |c| c.to_lowercase().collect()) } else { name.to_owned() }
}

/// A date with its weekday in full, within a line.
fn in_line(d: Date, year: bool) -> String {
    let day = weekday(d) as u8 - 1;
    long(d, false, year).replacen(clock::weekday_name(day, false), &weekday_in_line(day), 1)
}

/// `text` with its first letter changed.
fn first(text: &str, change: impl Fn(char) -> String) -> String {
    let mut all = text.chars();
    all.next().map_or_else(String::new, |c| change(c) + all.as_str())
}

/// `text` as the start of a line.
pub fn begun(text: String) -> String {
    first(&text, |c| c.to_uppercase().collect())
}

/// Whole days from `today` to `d`.
pub fn away(d: Date, today: Date) -> i32 {
    d.since((jiff::Unit::Day, today)).map_or(i32::MAX, |s| s.get_days())
}

/// A day in a row: Yesterday, Today, Tomorrow, the weekday with the date
/// for a week, then the date.
pub fn day(d: Date, today: Date) -> String {
    match away(d, today) {
        -1 => w("Yesterday").to_string(),
        0 => w("Today").to_string(),
        1 => w("Tomorrow").to_string(),
        2..=7 => long(d, true, false),
        _ => clock::written_date(d.year().into(), d.month() as u8, d.day() as u8, true, d.year() != today.year()),
    }
}

/// A day as a heading: “Today · Thursday 24 December”.
pub fn day_heading(d: Date, today: Date) -> String {
    let date = in_line(d, d.year() != today.year());
    match away(d, today) {
        -1..=1 => format!("{} · {date}", day(d, today)),
        _ => begun(date),
    }
}

/// A day said in full, as the date panel says what it read.
pub fn day_in_full(d: Date, today: Date) -> String {
    begun(in_line(d, d.year() != today.year()))
}

/// “21 to 27 December”, “28 December to 3 January”. The language says
/// whether the month comes first: “December 21 to 27”, “12月21日から27日”.
pub fn span(a: Date, b: Date, today: Date) -> String {
    let long = |d: Date, year: bool| clock::written_date(d.year().into(), d.month() as u8, d.day() as u8, false, year);
    let year = b.year() != today.year();
    if a == b {
        return long(a, year);
    }
    let day_first = clock::written_date(2000, 1, 30, false, false).starts_with("30");
    let (first, last) = match (a.year(), a.month()) == (b.year(), b.month()) {
        true if day_first => (a.day().to_string(), long(b, year)),
        true if !year => {
            let last = long(b, false);
            let at = last.rfind(&b.day().to_string()).unwrap_or(0);
            (long(a, false), last[at..].to_owned())
        }
        _ => (long(a, a.year() != b.year() || year && !day_first), long(b, year)),
    };
    say!("{} to {}", first, last)
}

/// The months of some days: “December 2026”, “December 2026 to January
/// 2027”, “January to February 2027”.
pub fn months(a: Date, b: Date) -> String {
    let (first, last) = (month(a), month(b));
    if first == last {
        return first;
    }
    // (Where the year comes first, it stays with the first month.)
    let short = clock::month_name(a.month() as u8, false);
    let alone = a.year() == b.year() && first.to_lowercase().starts_with(&short.to_lowercase());
    say!("{} to {}", if alone { short.to_owned() } else { first }, last)
}

pub fn month(d: Date) -> String {
    clock::month_year(d.year().into(), d.month() as u8, false)
}

/// “Thu”, for the foot of a column.
pub fn weekday_short(d: Date) -> String {
    clock::weekday_name(weekday(d) as u8 - 1, true).to_string()
}

pub fn day_long(d: Date) -> String {
    begun(in_line(d, false))
}

/// “21 Dec”, without a year.
pub fn day_month(d: Date) -> String {
    clock::written_date(d.year().into(), d.month() as u8, d.day() as u8, true, false)
}

/// “21/12” or “12/21”, where “21 Dec” is too wide.
pub fn day_month_brief(d: Date) -> String {
    match clock::date_order() {
        clock::DateOrder::DayMonthYear => format!("{}/{}", d.day(), d.month()),
        _ => format!("{}/{}", d.month(), d.day()),
    }
}

pub fn time(t: jiff::civil::Time) -> String {
    clock::time(t.hour() as u32, t.minute() as u32, None, clock::twenty_four_hour())
}

/// A date and its time, on this computer's clock.
pub fn at(at: &At, now: &Zoned) -> String {
    let tz = now.time_zone();
    let d = day(at.day(tz), now.date());
    match at.time(tz) {
        Some(t) => format!("{d} {}", time(t)),
        None => d,
    }
}

/// What a due date says in a row. A repeat whose first day Todoist
/// hasn't said yet shows its words.
pub fn due(d: &Due, now: &Zoned) -> String {
    match &d.at {
        Some(a) => at(a, now),
        None => d.string.clone(),
    }
}

/// A moment that has passed: “14:05” today, else with its day.
pub fn moment(t: Timestamp, now: &Zoned) -> String {
    let z = t.to_zoned(now.time_zone().clone());
    let clock = time(z.time());
    match away(z.date(), now.date()) {
        0 => clock,
        _ => format!("{} {clock}", day(z.date(), now.date())),
    }
}

pub fn moment_of(seconds: i64, now: &Zoned) -> String {
    moment(Timestamp::from_second(seconds).unwrap_or_default(), now)
}

/// Whose doing a notification is about; none for a goal that was
/// reached.
pub fn notice_from(world: &World, n: &Notice) -> Option<String> {
    if n.kind.ends_with("goal_reached") {
        return None;
    }
    let known = n.from.as_ref().and_then(|p| world.person(p)).map(|p| p.name).filter(|n| !n.is_empty());
    Some(known.or_else(|| Some(n.name.clone()).filter(|n| !n.is_empty())).unwrap_or_else(|| w("Someone").into()))
}

/// A notification: what happened, and the words that go with it.
pub fn notice(world: &World, n: &Notice) -> (String, String) {
    let who = notice_from(world, n).unwrap_or_default();
    let what = if n.subject.is_empty() { n.project.as_ref().and_then(|p| world.projects.get(p)).map(|p| p.name.clone()).unwrap_or_default() } else { n.subject.clone() };
    let title = match n.kind.as_str() {
        "share_invitation_sent" => say!("{} invites you to {}", who, what),
        "share_invitation_accepted" => say!("{} joined {}", who, what),
        "share_invitation_rejected" => say!("{} declined your invitation to {}", who, what),
        "user_left_project" => say!("{} left {}", who, what),
        "user_removed_from_project" => say!("{} removed {} from {}", who, n.text, what),
        "item_assigned" => say!("{} gave you a task", who),
        "item_completed" => say!("{} completed {}", who, what),
        "item_uncompleted" => say!("{} reopened {}", who, what),
        "note_added" => say!("{} commented on {}", who, what),
        "workspace_invitation_created" => say!("{} invites you to the team {}", who, what),
        "workspace_invitation_accepted" => say!("{} joined the team {}", who, what),
        "workspace_invitation_rejected" => say!("{} declined your invitation to the team {}", who, what),
        "project_archived" => say!("{} archived {}", who, what),
        "removed_from_workspace" => say!("{} removed you from the team {}", who, what),
        "daily_goal_reached" => w("You reached today's goal").into(),
        "weekly_goal_reached" => w("You reached this week's goal").into(),
        _ => String::new(),
    };
    let text = match n.kind.as_str() {
        "note_added" => n.text.clone(),
        "item_assigned" => what,
        "daily_goal_reached" | "weekly_goal_reached" => what.parse().ok().map(|n| count(n, "1 task completed", "{n} tasks completed")).unwrap_or_default(),
        _ => match n.state.as_str() {
            "accepted" => w("Accepted").into(),
            "rejected" => w("Declined").into(),
            _ => String::new(),
        },
    };
    (title, text)
}

/// “45 min”, “2 h”, “1 h 30 min”.
pub fn minutes(m: i64) -> String {
    match (m / 60, m % 60) {
        (0, m) => say!("{} min", m),
        (h, 0) => say!("{} h", h),
        (h, m) => say!("{} h {} min", h, m),
    }
}

pub fn duration(d: tickbox_core::model::Duration) -> String {
    if d.days { count(d.amount.max(0) as usize, "1 day", "{n} days") } else { minutes(d.amount) }
}

/// How long before the task a reminder rings.
pub fn before(m: i64) -> String {
    match m {
        0 => w("When it's due").to_string(),
        m if m % (7 * 24 * 60) == 0 => count((m / (7 * 24 * 60)) as usize, "1 week before", "{n} weeks before"),
        m if m % (24 * 60) == 0 => count((m / (24 * 60)) as usize, "1 day before", "{n} days before"),
        m if m % 60 == 0 => count((m / 60) as usize, "1 hour before", "{n} hours before"),
        m => count(m.max(0) as usize, "1 minute before", "{n} minutes before"),
    }
}

pub fn remind(r: &Remind, now: &Zoned) -> String {
    match r {
        Remind::Before(m) => before(*m),
        Remind::At(d) => {
            let said = due(d, now);
            if d.recurring && d.at.is_some() { say!("{}, repeats", said) } else { said }
        }
        Remind::Place(p) if p.leaving => say!("Leaving {}", p.name),
        Remind::Place(p) => say!("Arriving at {}", p.name),
    }
}

pub fn priority(p: u8) -> SharedString {
    match p {
        1 => w("Priority 1"),
        2 => w("Priority 2"),
        3 => w("Priority 3"),
        _ => w("Priority 4"),
    }
}

/// Where a filter's query stops making sense.
pub fn fault(f: &Fault) -> String {
    match f {
        Fault::Empty => w("The query is empty.").into(),
        Fault::Ends => w("Something is missing at its end.").into(),
        Fault::Open => w("A parenthesis is missing.").into(),
        Fault::Here(s) => say!("“{}” can't stand there.", s),
        Fault::Unread(s) => say!("“{}” means nothing in a filter.", s),
        Fault::TooLong => w("Todoist takes at most 1024 characters.").into(),
    }
}

/// Why the copy can't be read or written.
pub fn disk(t: &Trouble) -> String {
    match t {
        Trouble::Newer => w("a newer version of Tickbox made it").into(),
        Trouble::DiskFull => w("the disk is full").into(),
        Trouble::Other(e) => e.clone(),
    }
}

/// “12 MB”, “640 KB”: enough to know whether a file is large.
pub fn size(bytes: i64) -> String {
    match bytes {
        b if b >= 10 << 20 => format!("{} MB", b >> 20),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => count(b.max(0) as usize, "1 byte", "{n} bytes"),
    }
}

/// The names of Todoist's 20 colours, in its order, with their values.
pub const COLOURS: [(&str, &str, [u8; 3]); 20] = [
    ("berry_red", "Berry Red", [0xB8, 0x25, 0x5F]),
    ("red", "Red", [0xDC, 0x4C, 0x3E]),
    ("orange", "Orange", [0xC7, 0x71, 0x00]),
    ("yellow", "Yellow", [0xB2, 0x91, 0x04]),
    ("olive_green", "Olive Green", [0x94, 0x9C, 0x31]),
    ("lime_green", "Lime Green", [0x65, 0xA3, 0x3A]),
    ("green", "Green", [0x36, 0x93, 0x07]),
    ("mint_green", "Mint Green", [0x42, 0xA3, 0x93]),
    ("teal", "Teal", [0x14, 0x8F, 0xAD]),
    ("sky_blue", "Sky Blue", [0x31, 0x9D, 0xC0]),
    ("light_blue", "Light Blue", [0x69, 0x88, 0xA4]),
    ("blue", "Blue", [0x41, 0x80, 0xFF]),
    ("grape", "Grape", [0x69, 0x2E, 0xC2]),
    ("violet", "Violet", [0xCA, 0x3F, 0xEE]),
    ("lavender", "Lavender", [0xA4, 0x69, 0x8C]),
    ("magenta", "Magenta", [0xE0, 0x50, 0x95]),
    ("salmon", "Salmon", [0xC9, 0x76, 0x6F]),
    ("charcoal", "Charcoal", [0x80, 0x80, 0x80]),
    ("grey", "Grey", [0x99, 0x99, 0x99]),
    ("taupe", "Taupe", [0x8F, 0x7A, 0x69]),
];

pub fn colour_name(i: usize) -> SharedString {
    w(COLOURS[i.min(COLOURS.len() - 1)].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The string that begins at `at`, and where it ends.
    fn literal(text: &str, at: usize) -> Option<(String, usize)> {
        let rest = text.get(at..)?.strip_prefix('"')?;
        let mut out = String::new();
        let mut chars = rest.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => return Some((out, at + i + 2)),
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
        None
    }

    /// The strings handed to `call`, after `before` other arguments.
    fn handed(text: &str, call: &str, before: usize) -> Vec<(String, usize)> {
        let mut found = Vec::new();
        for (i, _) in text.match_indices(call) {
            if text[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let mut at = i + call.len();
            for _ in 0..before {
                at += text[at..].find(',').map_or(0, |n| n + 1);
            }
            at += text[at..].len() - text[at..].trim_start().len();
            found.extend(literal(text, at));
        }
        found
    }

    /// Every word a person reads, plain and counted, as the code has it.
    fn said() -> (Vec<String>, Vec<String>) {
        let (mut plain, mut counted) = (Vec::new(), Vec::new());
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let text = std::fs::read_to_string(f.unwrap().path()).unwrap();
            // (Only the tests at a file's end. A function for the tests alone
            // can stand anywhere, with a window's words below it.)
            let text = text.split("#[cfg(test)]\nmod ").next().unwrap();
            let code: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).flat_map(|l| [l, "\n"]).collect();
            for (call, before) in [("w(", 0), ("say!(", 0), ("add(", 1)] {
                plain.extend(handed(&code, call, before).into_iter().map(|(s, _)| s));
            }
            // (The figure may be a sum with commas in it. What is wanted is
            // the second string after it.)
            for (i, _) in code.match_indices("count(").filter(|(i, _)| code[..*i].ends_with([' ', '(', '\n']) && !code[..*i].ends_with("fn ")) {
                let next = |from: usize| code[from..].find('"').and_then(|n| literal(&code, from + n));
                counted.extend(next(i).and_then(|(_, end)| next(end)).map(|(s, _)| s));
            }
        }
        plain.extend(COLOURS.iter().map(|c| c.1.to_owned()));
        plain.extend(crate::panel::LETTERS.iter().map(|l| l.1.to_owned()));
        plain.extend(crate::signs::names().chain(crate::status::names()).map(str::to_owned));
        plain.sort();
        plain.dedup();
        counted.sort();
        counted.dedup();
        (plain, counted)
    }

    /// A word that is English in another language's window.
    #[test]
    fn every_word_is_in_every_language() {
        let (plain, counted) = said();
        assert!(plain.len() > 300 && counted.len() >= 19, "{} and {}: the search found too few", plain.len(), counted.len());
        let mut missing = Vec::new();
        for (code, text) in CATALOGS {
            let own = read(text);
            let olo = std::fs::read_to_string(format!("{}/../../data/words/{code}.txt", env!("CARGO_MANIFEST_DIR"))).expect("Olo's catalog");
            let olo = read(olo.leak());
            // (The name is the same in every language, and Olo looks up the
            // title of a window in its own catalog.)
            assert!(!olo.contains_key("Tickbox"), "{code}: Olo has a word for the name");
            missing.extend(plain.iter().filter(|p| !own.contains_key(p.as_str()) && !olo.contains_key(p.as_str())).map(|p| format!("{code}: {p}")));
            // (`count` looks in our own only.)
            missing.extend(counted.iter().filter(|p| !own.contains_key(p.as_str())).map(|p| format!("{code}, counted: {p}")));
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    /// A sentence that loses the name in it, or has one form of a count
    /// too few. Tickbox is called Tickbox in every language.
    #[test]
    fn a_translation_keeps_its_parts() {
        for (code, text) in CATALOGS {
            for (english, forms) in read(text) {
                let counted = english.contains("{n}");
                for f in &forms {
                    let named = ["one: ", "few: ", "many: ", "other: "].iter().any(|n| f.starts_with(n));
                    assert_eq!(counted, named, "{code}: {english}");
                    assert_eq!(english.matches("{}").count(), f.matches("{}").count(), "{code}: {f}");
                    assert!(!english.contains("Tickbox") || f.contains("Tickbox"), "{code}: {f}");
                    assert!(!f.contains(['"', '\u{2014}', '\u{2013}']), "{code}: {f}");
                }
                let want = match code {
                    "ja" | "ko" | "zh-Hans" | "zh-Hant" => 1,
                    "ru" => 3,
                    _ => 2,
                };
                assert_eq!(forms.len(), if counted { want } else { 1 }, "{code}: {english}");
            }
        }
    }
}
