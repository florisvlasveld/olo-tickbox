//! What people type: Todoist's own examples of dates and repeats, the
//! same in Dutch, German and Spanish, and Quick Add's signs.

use std::sync::Arc;

use jiff::{Zoned, civil::date, tz::TimeZone};
use serde_json::json;
use tickbox_core::{
    model::{At, Due, Label, Member, Person, Project, Remind, Section, World},
    quick::{self, Kind, Meant, Typed},
    when::{self, Context, What},
};

/// Monday 20 October 2025, 11:30: the day the help centre reckons from.
fn monday() -> Zoned {
    date(2025, 10, 20).at(11, 30, 0, 0).to_zoned(TimeZone::get("Europe/Amsterdam").unwrap()).unwrap()
}

fn context(lang: &str) -> Context {
    Context { now: monday(), lang: lang.into(), next_week: 1, weekend: 6, week_start: 1, month_first: false, desk: "en" }
}

/// What a date field makes of it: "2025-10-21", "2025-10-21T16:00:00",
/// "repeat", "never" or "?".
fn said(text: &str, lang: &str) -> String {
    on(monday(), text, lang)
}

fn on(now: Zoned, text: &str, lang: &str) -> String {
    match when::read(text, &Context { now, ..context(lang) }).map(|f| f.what) {
        Some(What::Once(at)) => at.date(),
        // (The words go to Todoist: as they are, or as it takes them.)
        Some(What::Repeat(words, ..)) if words == text => "repeat".into(),
        Some(What::Repeat(words, ..)) => words,
        Some(What::Never) => "never".into(),
        None => "?".into(),
    }
}

fn table(lang: &str, rows: &[(&str, &str)]) {
    let wrong: Vec<String> = rows.iter().filter_map(|(t, want)| Some((t, want, said(t, lang))).filter(|(_, w, g)| *g != **w).map(|(t, w, g)| format!("{t:?}: {g}, not {w}"))).collect();
    assert!(wrong.is_empty(), "{lang}:\n{}", wrong.join("\n"));
}

/// The help centre's list of dates, with what it says each means.
#[test]
fn dates_in_english() {
    table(
        "en",
        &[
            ("today", "2025-10-20"),
            ("tod", "2025-10-20"),
            ("tomorrow", "2025-10-21"),
            ("tom", "2025-10-21"),
            ("next week", "2025-10-27"),
            ("next month", "2025-11-20"),
            ("next tuesday", "2025-10-28"),
            ("jan 27", "2026-01-27"),
            ("27 jan", "2026-01-27"),
            ("27/1", "2026-01-27"),
            ("01/27/2023", "2023-01-27"),
            ("27/01/2023", "2023-01-27"),
            ("2023/01/27", "2023-01-27"),
            ("2023-01-27", "2023-01-27"),
            ("27th", "2025-10-27"),
            ("19th", "2025-11-19"),
            ("mid January", "2026-01-15"),
            ("end of month", "2025-10-31"),
            ("today at 10", "2025-10-20T10:00:00"),
            ("tomorrow at 16:00", "2025-10-21T16:00:00"),
            ("Fri 7pm", "2025-10-24T19:00:00"),
            ("Fri at 7pm", "2025-10-24T19:00:00"),
            ("Fri at 19:00", "2025-10-24T19:00:00"),
            ("7pm fri", "2025-10-24T19:00:00"),
            ("6pm", "2025-10-20T18:00:00"),
            ("9am", "2025-10-21T09:00:00"),
            ("in 5 days", "2025-10-25"),
            ("+5 days", "2025-10-25"),
            ("in 3 weeks", "2025-11-10"),
            ("in 2 hours", "2025-10-20T13:30:00"),
            ("in the morning", "2025-10-21T09:00:00"),
            ("in the afternoon", "2025-10-20T12:00:00"),
            ("in the evening", "2025-10-20T19:00:00"),
            ("someday", "2025-12-20"),
            ("no date", "never"),
            ("no due date", "never"),
            ("Friday", "2025-10-24"),
            ("next Friday", "2025-10-31"),
            ("next weekend", "2025-11-01"),
            ("this weekend", "2025-10-25"),
            ("next year", "2026-10-20"),
            ("3rd friday jan", "2026-01-16"),
            ("tom morning", "2025-10-21T09:00:00"),
            ("tommorning", "2025-10-21T09:00:00"),
            ("tom afternoon", "2025-10-21T12:00:00"),
            ("tomevening", "2025-10-21T19:00:00"),
            ("tom night", "2025-10-21T22:00:00"),
            ("50 days before new year's eve", "2025-11-11"),
            ("28 days after 21 July", "2026-08-18"),
            ("noon", "2025-10-20T12:00:00"),
            ("Aug 3, 2026", "2026-08-03"),
            ("day after tomorrow", "2025-10-22"),
            // Not dates.
            ("1300", "?"),
            ("frday", "?"),
            ("32 jan", "?"),
            ("30 feb", "?"),
            ("tomorrow maybe", "?"),
            ("25:00", "?"),
            ("5", "?"),
            ("", "?"),
        ],
    );
}

/// The help centre's repeats are recognised whole, and what it says isn't
/// supported isn't taken for one.
#[test]
fn repeats_in_english() {
    let rows: Vec<(&str, &str)> = [
        "every day",
        "daily",
        "every weekday",
        "every workday",
        "every week",
        "weekly",
        "every month",
        "monthly",
        "every year",
        "yearly",
        "everyday starting on aug 3",
        "everyday from aug 3",
        "everyday ending aug 3",
        "everyday until aug 3",
        "every Wednesday, Friday, Saturday ending Saturday",
        "everyday for 3 weeks",
        "everyday from 10 May until 20 May",
        "every hour",
        "every 12 hours starting at 9pm",
        "every mon, fri at 20:00",
        "every last workday at 3pm",
        "every fri at noon",
        "every monday, friday",
        "ev monday, friday",
        "every mon, fri",
        "every 2, 15, 27",
        "ev 2, 15, 27",
        "every 14 jan, 14 apr, 15 jun, 15 sep",
        "every 15th workday, first workday, last workday",
        "every 1st wed jan, 3rd thu jul",
        "every 3 workday",
        "every quarter",
        "quarterly",
        "every! 3 hours",
        "every! 2 months",
        "after 10 days",
        "every other day",
        "every other week",
        "every other month",
        "every other year",
        "every other fri",
        "every new year's eve",
        "every 3rd Tuesday starting Aug 29 ending in 6 months",
        "every other Tues 7am starting 1 Nov",
        "every 14 days 7am starting 1 Nov",
        "every 24 hours starting 6 am",
        "every 2 weeks starting 3 January",
        "every 4th Saturday",
        "every last Friday",
        "every 28th",
        "every 15th day",
        "ev day until January 31",
        "every day starting Aug 25 for 5 days",
        "every 3rd Tues for 6 months starting in April",
        "every mon, tues, wed, and fri",
        "every morning",
        "every last day",
        "at 9:00 every day",
    ]
    .into_iter()
    .map(|t| (t, "repeat"))
    .collect();
    table("en", &rows);
    table("en", &[("every mon at 8pm, tue at 9pm", "?"), ("every day except monday", "?"), ("every Monday every 1 hour", "?"), ("every blue moon", "?")]);
}

#[test]
fn dates_in_dutch() {
    table(
        "nl",
        &[
            ("vandaag", "2025-10-20"),
            ("morgen", "2025-10-21"),
            ("overmorgen", "2025-10-22"),
            ("volgende week", "2025-10-27"),
            ("volgende maand", "2025-11-20"),
            ("volgende dinsdag", "2025-10-28"),
            ("27 januari", "2026-01-27"),
            ("27 jan 2027", "2027-01-27"),
            ("27/1", "2026-01-27"),
            ("eind van de maand", "2025-10-31"),
            ("half januari", "2026-01-15"),
            ("vandaag om 14", "2025-10-20T14:00:00"),
            ("morgen om 9 uur", "2025-10-21T09:00:00"),
            ("morgen 9u30", "2025-10-21T09:30:00"),
            ("vrijdag 19:00", "2025-10-24T19:00:00"),
            ("vr 19 uur", "2025-10-24T19:00:00"),
            ("over 5 dagen", "2025-10-25"),
            ("over 3 weken", "2025-11-10"),
            ("over een week", "2025-10-27"),
            ("over 2 uur", "2025-10-20T13:30:00"),
            ("vanavond", "2025-10-20T19:00:00"),
            ("morgenavond", "2025-10-21T22:00:00"),
            ("morgen middag", "2025-10-21T12:00:00"),
            ("dit weekend", "2025-10-25"),
            ("volgend weekend", "2025-11-01"),
            ("volgend jaar", "2026-01-01"),
            ("geen datum", "never"),
            ("elke dag", "repeat"),
            ("iedere werkdag om 9:00", "repeat"),
            ("elke 2 weken", "repeat"),
            ("elke 2 weken maandag", "repeat"),
            ("elke 3 weken op maandag om 9:00", "repeat"),
            ("om de week", "repeat"),
            ("om de 3 dagen", "elke 3 dagen"),
            ("elke maandag en vrijdag", "repeat"),
            ("elke eerste maandag", "repeat"),
            ("elke laatste vrijdag van januari", "repeat"),
            ("elke 28e", "repeat"),
            ("elk jaar", "repeat"),
            ("maandelijks", "repeat"),
            ("elke dag vanaf 3 augustus tot 1 september", "repeat"),
            ("elke! 3 weken", "repeat"),
            // English still works, as the help centre says it does.
            ("tomorrow at 16:00", "2025-10-21T16:00:00"),
            ("every other day", "repeat"),
            ("maandg", "?"),
        ],
    );
}

#[test]
fn dates_in_german() {
    table(
        "de",
        &[
            ("heute", "2025-10-20"),
            ("morgen", "2025-10-21"),
            ("übermorgen", "2025-10-22"),
            ("nächste Woche", "2025-10-27"),
            ("nächsten Monat", "2025-11-01"),
            ("nächsten Dienstag", "2025-10-28"),
            ("27. Januar", "2026-01-27"),
            ("27.1.", "2026-01-27"),
            ("27.01.2027", "2027-01-27"),
            ("am 27. Januar", "2026-01-27"),
            ("Ende des Monats", "2025-10-31"),
            ("Mitte Januar", "2026-01-15"),
            ("morgen um 9", "2025-10-21T09:00:00"),
            ("morgen um 9 Uhr", "2025-10-21T09:00:00"),
            ("Freitag 19:00", "2025-10-24T19:00:00"),
            ("in 5 Tagen", "2025-10-25"),
            ("in einer Woche", "2025-10-27"),
            ("in 2 Stunden", "2025-10-20T13:30:00"),
            ("heute Abend", "2025-10-20T19:00:00"),
            ("morgen früh", "2025-10-21T09:00:00"),
            ("dieses Wochenende", "2025-10-25"),
            ("nächstes Jahr", "2026-01-01"),
            ("kein Datum", "never"),
            ("jeden Tag", "repeat"),
            ("täglich um 9 Uhr", "repeat"),
            ("alle 2 Wochen", "repeat"),
            ("alle 2 Wochen Montag", "repeat"),
            ("jeden zweiten Tag", "repeat"),
            ("jeden Montag und Freitag", "repeat"),
            ("jeden ersten Montag", "repeat"),
            ("jeden letzten Freitag im Januar", "repeat"),
            ("jeden 28.", "repeat"),
            ("jährlich", "repeat"),
            ("jeden Tag ab 3. August bis 1. September", "repeat"),
        ],
    );
}

#[test]
fn dates_in_spanish() {
    table(
        "es",
        &[
            ("hoy", "2025-10-20"),
            ("mañana", "2025-10-21"),
            ("pasado mañana", "2025-10-22"),
            ("la próxima semana", "2025-10-27"),
            ("la semana que viene", "2025-10-27"),
            ("próximo mes", "2025-11-01"),
            ("próximo martes", "2025-10-28"),
            ("el martes que viene", "2025-10-21"),
            ("27 de enero", "2026-01-27"),
            ("27 de enero de 2027", "2027-01-27"),
            ("el 27 de enero", "2026-01-27"),
            ("27/1", "2026-01-27"),
            ("fin de mes", "2025-10-31"),
            ("mañana a las 9", "2025-10-21T09:00:00"),
            ("viernes a las 19:00", "2025-10-24T19:00:00"),
            ("mañana por la mañana", "2025-10-21T09:00:00"),
            ("en 5 días", "2025-10-25"),
            ("dentro de una semana", "2025-10-27"),
            ("en 2 horas", "2025-10-20T13:30:00"),
            ("esta noche", "2025-10-20T19:00:00"),
            ("este fin de semana", "2025-10-25"),
            ("próximo año", "2026-01-01"),
            ("sin fecha", "never"),
            ("cada día", "repeat"),
            ("todos los días a las 9", "repeat"),
            ("cada 2 semanas", "repeat"),
            ("cada 2 semanas lunes", "repeat"),
            ("cada dos días", "repeat"),
            ("todos los lunes y viernes", "repeat"),
            ("cada primer lunes", "repeat"),
            ("cada último viernes de enero", "repeat"),
            ("cada 28", "repeat"),
            ("anualmente", "repeat"),
            ("cada día desde el 3 de agosto hasta el 1 de septiembre", "repeat"),
        ],
    );
}

/// What Todoist itself made of these on Friday 25 December 2026, early in
/// the morning (`tools/first-writes`, in a real account).
#[test]
fn a_friday_as_todoist_reads_it() {
    let friday = || date(2026, 12, 25).at(5, 59, 0, 0).to_zoned(TimeZone::get("Europe/Amsterdam").unwrap()).unwrap();
    let rows = [
        ("en", "friday", "2026-12-25"),
        ("en", "fri", "2026-12-25"),
        ("en", "on friday", "2026-12-25"),
        ("en", "this friday", "2026-12-25"),
        ("en", "Fri 7pm", "2026-12-25T19:00:00"),
        ("en", "7pm fri", "2026-12-25T19:00:00"),
        ("en", "friday at 3am", "2027-01-01T03:00:00"),
        ("en", "5am", "2026-12-26T05:00:00"),
        ("en", "next friday", "2027-01-01"),
        ("en", "next saturday", "2027-01-02"),
        ("en", "next sunday", "2027-01-03"),
        ("en", "next monday", "2027-01-04"),
        ("en", "next tuesday", "2027-01-05"),
        ("en", "next thursday", "2027-01-07"),
        ("en", "next week", "2026-12-28"),
        ("en", "next month", "2027-01-25"),
        ("en", "next year", "2027-12-25"),
        ("en", "this weekend", "2026-12-26"),
        ("en", "next weekend", "2027-01-02"),
        ("en", "later this week", "2026-12-27"),
        ("en", "tonight", "2026-12-25T22:00:00"),
        ("en", "tomorrow evening", "2026-12-26T19:00:00"),
        ("en", "50 days before new year's eve", "2026-11-11"),
        ("nl", "vrijdag", "2026-12-25"),
        ("nl", "vrijdag 19 uur", "2026-12-25T19:00:00"),
        ("nl", "volgende dinsdag", "2027-01-05"),
        ("nl", "volgende maand", "2027-01-25"),
        ("nl", "volgend jaar", "2027-01-01"),
        ("nl", "morgen avond", "2026-12-26T19:00:00"),
        ("nl", "morgenavond", "2026-12-26T22:00:00"),
        ("nl", "elke laatste dag van de maand", "repeat"),
        ("de", "Freitag um 19 Uhr", "2026-12-25T19:00:00"),
        ("de", "diesen Freitag", "2026-12-25"),
        ("de", "nächster Montag", "2027-01-04"),
        ("de", "nächsten Monat", "2027-01-01"),
        ("de", "nächstes Jahr", "2027-01-01"),
        ("de", "jeden Morgen", "repeat"),
        ("es", "viernes a las 19:00", "2026-12-25T19:00:00"),
        ("es", "el próximo lunes", "2027-01-04"),
        ("es", "próximo mes", "2027-01-01"),
        ("es", "cada noche", "repeat"),
        // Todoist refuses these. Tickbox reads them all the same, and
        // sends a date or words that it takes.
        ("nl", "komende dinsdag", "2026-12-29"),
        ("nl", "komende vrijdag", "2027-01-01"),
        ("nl", "vanavond", "2026-12-25T19:00:00"),
        ("nl", "elke avond", "elke dag om 19:00"),
        ("nl", "elke ochtend vanaf 1 maart", "elke dag om 09:00 vanaf 1 maart"),
        ("nl", "om de twee weken", "elke twee weken"),
        ("nl", "maandagochtend", "2026-12-28T09:00:00"),
        ("nl", "elke maandagochtend", "repeat"),
        ("nl", "elke maandag 's avonds", "repeat"),
        ("nl", "elke maandag in de ochtend vanaf maart", "elke maandag om 09:00 vanaf maart"),
        ("de", "Freitagabend", "2026-12-25T19:00:00"),
        ("de", "jeden Freitagabend", "jeden Freitag um 19:00"),
        ("de", "jeden Montag am Morgen", "jeden Montag um 09:00"),
        ("de", "jeden Vormittag", "jeden Tag um 09:00"),
        ("de", "jeden Tag abends", "repeat"),
        ("es", "cada lunes por la mañana", "cada lunes a las 09:00"),
        ("es", "todas las noches", "cada día a las 19:00"),
        ("de", "kommenden Dienstag", "2026-12-29"),
        ("es", "el lunes que viene", "2026-12-28"),
    ];
    let wrong: Vec<String> = rows.iter().map(|(l, t, want)| (t, want, on(friday(), t, l))).filter(|(_, w, g)| g != **w).map(|(t, w, g)| format!("{t:?}: {g}, not {w}")).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The month comes first for an account that writes dates so.
#[test]
fn figures_follow_the_account() {
    let c = Context { month_first: true, ..context("en") };
    let day = |t: &str| when::read(t, &c).and_then(|f| f.due()).unwrap().at.unwrap().date();
    assert_eq!((day("1/2"), day("27/1"), day("1/2/2027")), ("2026-01-02".into(), "2026-01-27".into(), "2027-01-02".into()));
}

/// A repeat that is put on a date begins there when it can, and else on the
/// next day it falls on.
#[test]
fn a_repeat_begins_on_the_date_that_is_set() {
    let first = |words: &str, day: jiff::civil::Date| match when::read(words, &context("en")).unwrap().what {
        What::Repeat(_, _, r) => r.first(day).map(|d| d.to_string()),
        _ => panic!("{words}"),
    };
    let (tuesday, saturday) = (date(2026, 1, 6), date(2026, 1, 10));
    for (words, day, begins) in [
        ("every day", tuesday, "2026-01-06"),
        ("every 3 days", tuesday, "2026-01-06"),
        ("every! 3 days", tuesday, "2026-01-06"),
        ("every 2 weeks", tuesday, "2026-01-06"),
        ("every month", tuesday, "2026-01-06"),
        ("every 2 years", tuesday, "2026-01-06"),
        ("every 4 hours", tuesday, "2026-01-06"),
        ("every weekday", saturday, "2026-01-12"),
        ("every 3 workdays", tuesday, "2026-01-06"),
        ("every 3 workdays", saturday, "2026-01-12"),
        ("every tuesday", tuesday, "2026-01-06"),
        ("every other friday", tuesday, "2026-01-09"),
        ("every 15th", tuesday, "2026-01-15"),
        ("every jan 1", tuesday, "2027-01-01"),
    ] {
        assert_eq!(first(words, day).as_deref(), Some(begins), "{words} from {day}");
    }
}

/// Postpone: the next day of the repeat after today, also when it is
/// overdue. When the words can't be read here an overdue one goes to
/// tomorrow, and another stays.
#[test]
fn postponing_a_repeat() {
    let to = |words: &str, lang: &str, day: jiff::civil::Date| {
        let due = Due { at: Some(At::Local(day.at(9, 0, 0, 0))), string: words.into(), lang: lang.into(), recurring: true };
        when::postponed(&due, &monday()).map(|a| a.date())
    };
    let today = date(2025, 10, 20);
    for (words, lang, next) in [
        ("every day", "en", "2025-10-21T09:00:00"),
        ("every weekday", "en", "2025-10-21T09:00:00"),
        ("every mon, fri", "en", "2025-10-24T09:00:00"),
        ("every 2 weeks", "en", "2025-11-03T09:00:00"),
        ("every last friday", "en", "2025-10-31T09:00:00"),
        ("every 31st", "en", "2025-10-31T09:00:00"),
        ("elke maand", "nl", "2025-11-20T09:00:00"),
        ("jeden Montag", "de", "2025-10-27T09:00:00"),
        ("cada año", "es", "2026-10-20T09:00:00"),
    ] {
        assert_eq!(to(words, lang, today).as_deref(), Some(next), "{words}");
    }
    assert_eq!(to("every hour", "en", today), None);
    assert_eq!(to("каждый день", "ru", today), None);
    // (Today is a Monday.)
    for (words, was, next) in [
        ("every day", date(2025, 10, 1), "2025-10-21T09:00:00"),
        ("every monday", date(2025, 10, 6), "2025-10-27T09:00:00"),
        ("every friday", date(2025, 10, 17), "2025-10-24T09:00:00"),
        ("every other monday", date(2025, 10, 6), "2025-11-03T09:00:00"),
        ("every 3 days", date(2025, 10, 18), "2025-10-21T09:00:00"),
        ("every 3 days", date(2025, 10, 17), "2025-10-23T09:00:00"),
        // It counts from today, not from the day it had.
        ("every! 3 days", date(2025, 10, 18), "2025-10-23T09:00:00"),
        ("every month", date(2025, 10, 3), "2025-11-03T09:00:00"),
        // February is on the way.
        ("every month", date(2025, 1, 31), "2025-10-31T09:00:00"),
        ("every hour", date(2025, 10, 19), "2025-10-21T09:00:00"),
        ("every day until 19 oct 2025", date(2025, 10, 18), "2025-10-21T09:00:00"),
    ] {
        assert_eq!(to(words, "en", was).as_deref(), Some(next), "{words}, {was}");
    }
    assert_eq!(to("каждый день", "ru", date(2025, 10, 18)).as_deref(), Some("2025-10-21T09:00:00"));
}

fn world() -> World {
    let mut w = World::default();
    w.user.inbox = Some("in".into());
    for (id, name) in [("in", "Inbox"), ("k", "Kitchen"), ("kn", "Kitchen north"), ("t", "Trip to Texel")] {
        let p = Project::read(&json!({"id": id, "name": name, "inbox_project": id == "in"})).unwrap();
        w.projects.insert(p.id.clone(), Arc::new(p));
    }
    for (id, name) in [("s", "Water and power"), ("c", "Cabinets")] {
        w.sections.insert(id.into(), Arc::new(Section::read(&json!({"id": id, "project_id": "k", "name": name})).unwrap()));
    }
    w.labels.insert("l".into(), Arc::new(Label::read(&json!({"id": "l", "name": "home office"})).unwrap()));
    w
}

fn read(line: &str, lang: &str) -> quick::Quick {
    quick::read(line, &world(), &context(lang), None, &Meant::default())
}

/// A line with every sign in it: each goes to its field, and what is left
/// is the name.
#[test]
fn a_line_becomes_a_task() {
    let q = read("Call the plumber tomorrow 9:00 #Kitchen /Water and power @phone @home office p1 {fri} !30mb for 45m", "en");
    assert_eq!(q.title, "Call the plumber");
    assert_eq!(q.due.unwrap().at.unwrap().date(), "2025-10-21T09:00:00");
    assert_eq!((q.project.as_deref(), q.section.as_deref(), q.priority, q.minutes), (Some("k"), Some("s"), Some(4), Some(45)));
    assert_eq!(q.labels, ["phone", "home office"]);
    assert_eq!(q.deadline, Some(date(2025, 10, 24)));
    assert_eq!(q.reminders, [Remind::Before(30)]);
    let kinds: Vec<Kind> = q.marks.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [Kind::Date, Kind::Project, Kind::Section, Kind::Label, Kind::Label, Kind::Priority, Kind::Deadline, Kind::Reminder, Kind::Duration]);
}

/// A length is one with a date and without, also where its hours could be a
/// time of the day.
#[test]
fn a_length_is_no_time() {
    for (line, lang, title, day, minutes) in [
        ("Write paper for 1h", "en", "Write paper", None, 60),
        ("Write paper for 2 hours", "en", "Write paper", None, 120),
        ("Write paper for 1h15m tomorrow", "en", "Write paper", Some("2025-10-21"), 75),
        ("Write paper tomorrow 9:00 for 1h", "en", "Write paper", Some("2025-10-21T09:00:00"), 60),
        ("Schrijven voor 1 uur", "nl", "Schrijven", None, 60),
        ("Schrijven voor 30 minuten", "nl", "Schrijven", None, 30),
        // (The help centre's.)
        ("Schrijven vandaag 21:00 voor 2u", "nl", "Schrijven", Some("2025-10-20T21:00:00"), 120),
        ("Schrijven voor 1u15min", "nl", "Schrijven", None, 75),
        ("Schreiben für 1h", "de", "Schreiben", None, 60),
        ("Escribir durante 1h", "es", "Escribir", None, 60),
    ] {
        let q = read(line, lang);
        let on = q.due.and_then(|d| d.at).map(|a| a.date());
        assert_eq!((q.title.as_str(), on.as_deref(), q.minutes), (title, day, Some(minutes)), "{line}");
    }
    // And a time is no length.
    for (line, lang, day) in [("Dinner for 7pm", "en", "2025-10-20T19:00:00"), ("Eten voor 19:00", "nl", "2025-10-20T19:00:00")] {
        let q = read(line, lang);
        assert_eq!((q.due.and_then(|d| d.at).map(|a| a.date()).as_deref(), q.minutes), (Some(day), None), "{line}");
    }
}

/// Two projects can have one name, and so can two sections and two people. It
/// is the one that was picked, then the one the task is made in, then the
/// first.
#[test]
fn of_two_with_one_name_it_is_the_one_that_was_meant() {
    let mut w = world();
    let add = |w: &mut World, id: &str, more: serde_json::Value| {
        let mut p = json!({"id": id, "name": "Kitchen", "is_shared": true});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        w.projects.insert(id.into(), Arc::new(Project::read(&p).unwrap()));
    };
    // (The older one is further down.)
    add(&mut w, "k", json!({"child_order": 7}));
    add(&mut w, "z", json!({"child_order": 3}));
    add(&mut w, "a", json!({"child_order": 1, "parent_id": "t"}));
    w.sections.insert("c2".into(), Arc::new(Section::read(&json!({"id": "c2", "project_id": "k", "name": "Cabinets", "section_order": 9})).unwrap()));
    let goes = |line: &str, into: Option<&str>, picked: &[&str]| {
        let meant = Meant { picked: picked.iter().map(|p| p.to_string()).collect(), ..Meant::default() };
        let q = quick::read(line, &w, &context("en"), into, &meant);
        (q.project.map(|p| p.to_string()).unwrap_or_default(), q.section.map(|s| s.to_string()).unwrap_or_default())
    };
    let is = |p: &str, s: &str| (p.to_owned(), s.to_owned());
    assert_eq!(goes("Paint #Kitchen", None, &[]), is("z", ""));
    for id in ["k", "z", "a"] {
        assert_eq!(goes("Paint #Kitchen", Some(id), &[]), is(id, ""));
        assert_eq!(goes("Paint #kitchen", Some("z"), &[id]), is(id, ""));
        assert_eq!(goes("Paint #Kitchen", None, &["k", "a", id]), is(id, ""));
    }
    assert_eq!(goes("Paint #Kitchen north", Some("k"), &["a"]), is("kn", ""));
    assert_eq!(goes("Paint #Kitchen /Cabinets", Some("k"), &[]), is("k", "c"));
    assert_eq!(goes("Paint #Kitchen /Cabinets", Some("k"), &["c2"]), is("k", "c2"));
    // Two of one name in a project.
    for id in ["1", "2"] {
        w.members.insert(id.into(), Arc::new(Member { project: "k".into(), person: id.into(), ..Member::default() }));
        w.people.insert(id.into(), Arc::new(Person { id: id.into(), name: "Ann Bell".into(), ..Person::default() }));
    }
    for id in ["1", "2"] {
        let q = quick::read("Paint +Ann Bell", &w, &context("en"), Some("k"), &Meant { picked: vec![id.into()], ..Meant::default() });
        assert_eq!((q.title.as_str(), q.who.as_deref()), ("Paint", Some(id)));
    }
}

/// Words that only look like a sign or a date stay in the name.
#[test]
fn ordinary_text_stays_a_name() {
    for line in [
        "Mail sam@example.org",
        "Issue #4711 and #Nowhere",
        "Read and/or write",
        "The sun is out",
        "I may come",
        "Buy 5 eggs",
        "Wow!",
        "p5 or p12",
        "Read chapter 27 of it",
        "Score 3-2",
        "A{b",
        "Sat down with Ada",
    ] {
        let q = read(line, "en");
        assert_eq!((q.title.as_str(), q.marks.len()), (line, 0), "{:?}", q.marks);
    }
    for line in ["Ik doe het zo", "Wat ma zei", "Do re mi"] {
        assert_eq!(read(line, "nl").title, line);
    }
    for line in ["Foto van el mar", "Vie de Paris"] {
        assert_eq!(read(line, "es").title, line);
    }
    // The longer of two names, and any case.
    assert_eq!(read("x #kitchen NORTH", "en").project.as_deref(), Some("kn"));
    assert_eq!(read("x #Kitchens", "en").project, None);
    // A section needs its project.
    assert_eq!(read("x /Cabinets", "en").section, None);
    assert_eq!(quick::read("x /Cabinets", &world(), &context("en"), Some("k"), &Meant::default()).section.as_deref(), Some("c"));
}

/// What follows a "//" by itself is the description, as it was typed: a
/// date or a sign in it is only a word there.
#[test]
fn a_description_follows_its_sign() {
    let line = "Paint the door tomorrow #Kitchen // Ask @Sam for the p1 brush  on friday ";
    let q = read(line, "en");
    assert_eq!((q.title.as_str(), q.description.as_str()), ("Paint the door", "Ask @Sam for the p1 brush  on friday"));
    assert_eq!((q.due.unwrap().at.unwrap().date(), q.project.as_deref()), ("2025-10-21".into(), Some("k")));
    assert_eq!((q.labels.len(), q.priority), (0, None));
    let last = q.marks.last().unwrap();
    assert_eq!((last.kind, &line[last.span.clone()]), (Kind::Description, "// Ask @Sam for the p1 brush  on friday "));
    // While it is being typed.
    for (line, title, about) in [("Paint //", "Paint", ""), ("Paint // ", "Paint", ""), ("Paint // a // b", "Paint", "a // b")] {
        let q = read(line, "en");
        assert_eq!((q.title.as_str(), q.description.as_str()), (title, about), "{line}");
    }
    // An address, code, and a line that is nothing else.
    for line in ["Read https://example.org/a//b", "Paint //door", "Paint// door", "// Paint"] {
        let q = read(line, "en");
        assert_eq!((q.title.as_str(), q.description.as_str(), q.marks.len()), (line, "", 0));
    }
    let q = quick::read("Paint // the door p1", &world(), &context("en"), None, &Meant { plain: vec!["//".into()], ..Meant::default() });
    assert_eq!((q.title.as_str(), q.description.as_str(), q.priority), ("Paint // the door", "", Some(4)));
}

/// A word the person clicked to make ordinary stays in the name, and the
/// rest is still read.
#[test]
fn a_word_can_be_made_ordinary() {
    let q = quick::read("Today is the day p1", &world(), &context("en"), None, &Meant { plain: vec!["Today".into()], ..Meant::default() });
    assert_eq!((q.title.as_str(), q.due.is_none(), q.priority), ("Today is the day", true, Some(4)));
}

/// A title with a cursor, as its field has it.
struct Title {
    typed: Typed,
    at: usize,
}

impl Title {
    fn new(title: &str) -> Title {
        Title { typed: Typed::new(title), at: title.len() }
    }

    /// The cursor goes right before the last of these words.
    fn before(mut self, words: &str) -> Title {
        self.at = self.typed.line().rfind(words).unwrap();
        self
    }

    /// Letter by letter. A "<" takes back the one before the cursor.
    fn types(mut self, text: &str) -> Title {
        for c in text.chars() {
            let mut line = self.typed.line().to_owned();
            if c == '<' {
                self.at = line[..self.at].char_indices().next_back().unwrap().0;
                line.remove(self.at);
            } else {
                line.insert(self.at, c);
                self.at += c.len_utf8();
            }
            self.typed.now(&line, self.at, false);
        }
        self
    }

    fn pastes(mut self, text: &str) -> Title {
        let mut line = self.typed.line().to_owned();
        line.insert_str(self.at, text);
        self.at += text.len();
        self.typed.now(&line, self.at, false);
        self
    }

    fn undoes_to(mut self, line: &str) -> Title {
        self.typed.now(line, line.len(), true);
        self.at = line.len();
        self
    }

    fn read(&self) -> quick::Quick {
        quick::reread(&self.typed, &world(), &context("nl"), Some("k"), &Meant::default())
    }

    /// The words that are read.
    fn marks(&self) -> Vec<String> {
        self.read().marks.iter().map(|m| self.typed.line()[m.span.clone()].to_owned()).collect()
    }
}

/// While a title is changed, what is typed in it is read as in a new line.
/// The words it had stay in it, also those that are a date.
#[test]
fn only_what_is_typed_in_a_title_is_read() {
    let old = "Recept woensdag afdrukken in kleur tomorrow";
    let none: [&str; 0] = [];
    let t = || Title::new(old);
    assert_eq!(t().marks(), none);
    let q = t().types(" p1").read();
    assert_eq!((q.title.as_str(), q.priority, q.due), (old, Some(4), None));
    // At two places, with one that it had between them.
    let two = t().types(" @bureau").before("Recept").types("morgen ");
    assert_eq!(two.marks(), ["morgen", "@bureau"]);
    let q = two.read();
    assert_eq!((q.title.as_str(), q.due.unwrap().at.unwrap().date().as_str(), q.labels), (old, "2025-10-21", vec!["bureau".to_owned()]));
    assert_eq!(t().before("afdrukken").pastes("vrijdag 9:00 ").marks(), ["vrijdag 9:00"]);
    // The same word again, before the one that was there.
    let again = Title::new("tomorrow").before("tomorrow").types("tomorrow ");
    assert_eq!((again.marks(), again.read().marks[0].span.clone()), (vec!["tomorrow".to_owned()], 0..8));

    // A word is typed when a part of it is. What stands beside it isn't one.
    assert_eq!(t().types("<<<<rrow").marks(), ["tomorrow"]);
    assert_eq!(Title::new("Bel morge").types("n").marks(), ["morgen"]);
    for beside in [",", ".", "?", " ", "x<", " x<<"] {
        assert_eq!(t().types(beside).marks(), none, "{beside:?}");
        assert_eq!(t().before(" afdrukken").types(beside).marks(), none, "{beside:?}");
    }
    // A sign before a word that was there is about that word.
    assert_eq!(Title::new("Paint Kitchen").before("Kitchen").types("#").read().project.as_deref(), Some("k"));
    assert_eq!(Title::new("Paint cabinets").before("cabinets").types("/").read().section.as_deref(), Some("c"));

    // Less of a title types nothing, and neither does Undo.
    assert_eq!(Title::new("Bel morgens").types("<").marks(), none);
    assert_eq!(t().types("<<<<<<<<").undoes_to(old).marks(), none);
    assert_eq!(t().types("<<<<<<<<").undoes_to(old).types(" p2").marks(), ["p2"]);
    assert_eq!(t().types(" p1 p2<<<").undoes_to(&format!("{old} p1 p2")).marks(), ["p1", "p2"]);

    // Where it had nothing, all of it is read, as in a new line.
    for line in ["Paint every mon & thu 9:00 #Kitchen", "Paint - tomorrow // the door, twice", "Bel ann ! 30m", "p1, tomorrow"] {
        assert_eq!(Title::new("").types(line).read(), quick::read(line, &world(), &context("nl"), Some("k"), &Meant::default()), "{line}");
    }

    // A "//" that it had is a part of it.
    let q = Title::new("Paint // the door").types(" morgen").read();
    assert_eq!((q.title.as_str(), q.description.as_str(), q.due.is_some()), ("Paint // the door", "", true));
    let q = Title::new("Paint woensdag the door").before("the").types("// ").read();
    assert_eq!((q.title.as_str(), q.description.as_str(), q.due), ("Paint woensdag", "the door", None));
}

#[test]
fn a_repeat_with_its_language_and_a_range_of_hours() {
    let q = read("Planten water geven elke dag om 19:00", "nl");
    let due = q.due.unwrap();
    assert_eq!((q.title.as_str(), due.string.as_str(), due.lang.as_str(), due.recurring, due.at), ("Planten water geven", "elke dag om 19:00", "nl", true, None));
    let q = read("Interview tomorrow 9:30-10:15", "en");
    assert_eq!((q.title.as_str(), q.minutes, q.due.unwrap().at.unwrap().date()), ("Interview", Some(45), "2025-10-21T09:30:00".into()));
    let q = read("Clean up from 21:00 to 22:00", "en");
    assert_eq!((q.title.as_str(), q.minutes), ("Clean up", Some(60)));
    assert!(read("Think no date", "en").undated);
}

/// The help centre's reminders.
#[test]
fn reminders_after_the_mark() {
    let at = |t: &str| match quick::reminder(t, &context("en")) {
        Some((Remind::Before(m), n)) => format!("{m} before, {n}"),
        Some((Remind::At(d), n)) => format!("{}, {n}", d.at.map_or(d.string, |a| a.date())),
        _ => "?".into(),
    };
    for (t, want) in [
        ("30m", "2025-10-20T12:00:00, 3"),
        ("2h30m", "2025-10-20T14:00:00, 5"),
        ("0mb", "0 before, 3"),
        ("0min before", "0 before, 11"),
        ("30 min before", "30 before, 13"),
        ("1hb", "60 before, 3"),
        ("1h before lunch", "60 before, 9"),
        ("later", "2025-10-20T15:00:00, 5"),
        ("11am", "2025-10-21T11:00:00, 4"),
        ("6pm", "2025-10-20T18:00:00, 3"),
        ("tmr 3pm", "2025-10-21T15:00:00, 7"),
        ("Mon 9am", "2025-10-27T09:00:00, 7"),
        ("tomorrow", "2025-10-21T09:00:00, 8"),
        ("every sat 9am", "every sat 9am, 13"),
        ("important", "?"),
    ] {
        assert_eq!(at(t), want, "!{t}");
    }
}

#[test]
fn names_are_offered_while_one_is_typed() {
    let ask = |t: &str| quick::asking(t, t.len()).map(|a| (a.kind, a.so_far));
    assert_eq!(ask("Tiles #Ki"), Some((Kind::Project, "Ki".into())));
    assert_eq!(ask("Tiles #"), Some((Kind::Project, "".into())));
    assert_eq!(ask("Tiles #Kitchen /Wat"), Some((Kind::Section, "Wat".into())));
    assert_eq!(ask("Tiles @home of"), Some((Kind::Label, "home of".into())));
    assert_eq!(ask("sam@exa"), None);
    assert_eq!(ask("Tiles # then a whole sentence"), None);
    assert_eq!(quick::lines("- [ ] One\n\n* Two\n  Three  \n"), ["One", "Two", "Three"]);
}

/// A repeat put together from menus is said in the account's language,
/// and reads back as the same repeat.
#[test]
fn repeats_from_menus_in_every_language() {
    use tickbox_core::when::{Repeat, Rule, Unit};
    let plain = |rule: Rule| Repeat { rule, from_completion: false, time: None, start: None, end: None };
    let nine = jiff::civil::time(9, 0, 0, 0);
    let mut own = vec![
        plain(Rule::Every(1, Unit::Day)),
        plain(Rule::Every(1, Unit::Week)),
        plain(Rule::Every(1, Unit::Month)),
        plain(Rule::Every(1, Unit::Year)),
        plain(Rule::Every(1, Unit::Workday)),
        plain(Rule::Every(3, Unit::Day)),
        plain(Rule::Every(2, Unit::Week)),
        plain(Rule::Every(6, Unit::Month)),
        plain(Rule::Every(2, Unit::Year)),
        plain(Rule::Weekdays(vec![5], 1)),
        plain(Rule::Weekdays(vec![1, 4], 1)),
        plain(Rule::Weekdays(vec![1], 3)),
        plain(Rule::Days(vec![1])),
        plain(Rule::Days(vec![22])),
        plain(Rule::Dates(vec![(12, 24)])),
        Repeat { time: Some(nine), ..plain(Rule::Every(1, Unit::Day)) },
        Repeat { from_completion: true, ..plain(Rule::Every(2, Unit::Week)) },
        Repeat { end: Some(date(2026, 3, 1)), ..plain(Rule::Every(1, Unit::Week)) },
    ];
    let mut wrong = Vec::new();
    for lang in ["en", "nl", "de", "es"] {
        for r in &own {
            match r.words(lang, &context(lang)) {
                Some((_, l)) if l == lang => {}
                other => wrong.push(format!("{lang}: {r:?}: {other:?}")),
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // What a language can't say here is said in English, never wrongly.
    own.push(plain(Rule::Weekdays(vec![1], 2)));
    own.push(Repeat { from_completion: true, time: Some(nine), end: Some(date(2027, 1, 31)), ..plain(Rule::Every(10, Unit::Day)) });
    for r in &own {
        assert!(r.words("fr", &context("fr")).is_some(), "{r:?}");
    }
}

/// Undo and Redo survive an upgrade of the running program.
#[test]
fn undo_steps_come_back_after_an_upgrade() {
    use tickbox_core::edit::{Did, History, title};
    let t = tickbox_core::model::Task { id: "t1".into(), title: "Old".into(), ..Default::default() };
    let mut h = History::default();
    h.push(title(&t, "New"));
    let mut back = History::restore(&serde_json::from_str(&h.save().to_string()).unwrap());
    assert_eq!(back.undo_name(), Some(Did::Change));
    let undone = back.undo().unwrap();
    assert_eq!(undone.send[0].args["content"], json!("Old"));
    assert_eq!(back.redo_name(), Some(Did::Change));
    assert_eq!(back.redo(&|id| id.into()).unwrap()[0].args["content"], json!("New"));
}

/// The examples in the app are in the desktop's language. An account in
/// English reads them too, and a repeat goes with the language it is in.
#[test]
fn a_dutch_desktop_with_an_english_account() {
    let c = context("en").at_desk("nl");
    let day = |t: &str| match when::read(t, &c).map(|f| f.what) {
        Some(What::Once(at)) => at.date(),
        Some(What::Repeat(words, lang, _)) => format!("{words} ({lang})"),
        _ => "?".into(),
    };
    assert_eq!(day("vr 9:00"), "2025-10-24T09:00:00");
    assert_eq!(day("morgen 9:00"), "2025-10-21T09:00:00");
    assert_eq!(day("fri 9:00"), "2025-10-24T09:00:00");
    assert_eq!(day("elke 2 weken"), "elke 2 weken (nl)");
    assert_eq!(day("every 2 weeks"), "every 2 weeks (en)");
    for (lang, text) in [("de", "fr 9:00"), ("es", "vie 9:00")] {
        assert!(when::read(text, &context("en").at_desk(lang)).is_some(), "{text}");
    }
    for (lang, text) in [("de", "alle 2 wochen"), ("es", "cada 2 semanas"), ("de", "morgen 9:00"), ("es", "mañana 9:00"), ("es", "15 ene")] {
        assert!(when::read(text, &context("en").at_desk(lang)).is_some(), "{text}");
    }
}
