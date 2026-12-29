//! Dates and repeats as people type them, in English, Dutch, German and
//! Spanish. One date is worked out here, so that "tomorrow" keeps its
//! meaning when it is sent days later. A repeat is only recognised: its
//! words go to Todoist, which works out the days.
//!
//! The forms are those of Todoist's help centre
//! (<https://www.todoist.com/help/articles/q7VobO>, and the one about
//! repeats) with a counterpart in the other languages.

use std::ops::Range;

use jiff::{
    ToSpan as _, Zoned,
    civil::{Date, Time},
    tz::TimeZone,
};

use crate::model::{At, Due};

/// What a date is read against.
#[derive(Debug, Clone)]
pub struct Context {
    pub now: Zoned,
    /// The account's language ("nl"). It is tried first, then the
    /// desktop's, then English.
    pub lang: String,
    pub desk: &'static str,
    /// Weekdays from 1 (Monday): what "next week" and "weekend" mean, and
    /// when a week begins.
    pub next_week: i8,
    pub weekend: i8,
    pub week_start: i8,
    /// 1/27 rather than 27/1.
    pub month_first: bool,
}

impl Context {
    pub fn new(now: Zoned, user: &crate::model::User) -> Context {
        Context { now, lang: user.lang.clone(), desk: "en", next_week: user.next_week, weekend: user.weekend, week_start: user.week_start, month_first: user.month_first }
    }

    /// Reads dates in the desktop's language too.
    pub fn at_desk(self, desk: &'static str) -> Context {
        Context { desk, ..self }
    }

    fn today(&self) -> Date {
        self.now.date()
    }
}

/// Whether dates in this language are read here.
pub fn reads(lang: &str) -> bool {
    LANGUAGES.iter().any(|l| l.code == lang)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Minute,
    Hour,
    Day,
    /// Monday to Friday.
    Workday,
    Week,
    Month,
    Quarter,
    Year,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    Every(i32, Unit),
    /// These weekdays, each week or every other.
    Weekdays(Vec<i8>, i32),
    /// Days of the month; -1 is the last.
    Days(Vec<i8>),
    /// Days of the year: month and day.
    Dates(Vec<(i8, i8)>),
    /// The first Friday, the last workday: which (-1 the last), what
    /// (1 to 7 a weekday, 0 a workday), in one month or in each.
    Nth(Vec<(i8, i8, Option<i8>)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repeat {
    pub rule: Rule,
    /// "every!": counted from the day it was completed.
    pub from_completion: bool,
    pub time: Option<Time>,
    pub start: Option<Date>,
    pub end: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Once(At),
    /// The words as typed, the language they are in, and what they mean.
    Repeat(String, &'static str, Repeat),
    /// "no date".
    Never,
}

/// A date in a line of text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Where its words stand.
    pub span: Range<usize>,
    pub what: What,
    /// How long, when a range of hours was typed ("9:30-10:00").
    pub minutes: Option<i64>,
}

impl Found {
    pub fn due(&self) -> Option<Due> {
        match &self.what {
            What::Once(at) => Some(Due::on(at.clone())),
            What::Repeat(words, lang, _) => Some(Due::repeat(words, lang)),
            What::Never => None,
        }
    }
}

struct Language {
    code: &'static str,
    /// Each list has words, or several words with a space between.
    today: &'static [&'static str],
    tomorrow: &'static [&'static str],
    after_tomorrow: &'static [&'static str],
    yesterday: &'static [&'static str],
    never: &'static [&'static str],
    someday: &'static [&'static str],
    later_this_week: &'static [&'static str],
    end_of_month: &'static [&'static str],
    /// After "every last day".
    of_month: &'static [&'static str],
    /// Whether "next month" and "next year" are the first day of it, as
    /// Todoist has them in some languages, or this day a month or a year
    /// on.
    firsts: (bool, bool),
    mid: &'static [&'static str],
    /// "next" before what it is about, and after it.
    next: &'static [&'static str],
    next_after: &'static [&'static str],
    /// "komende dinsdag": the first to come, where "next" is the one a
    /// week after that.
    coming: &'static [&'static str],
    coming_after: &'static [&'static str],
    this: &'static [&'static str],
    weekend: &'static [&'static str],
    /// "in" five days; "before" and "after" a date.
    within: &'static [&'static str],
    before: &'static [&'static str],
    after: &'static [&'static str],
    /// Small words that may stand before a date.
    on: &'static [&'static str],
    /// Those of them that say nothing of a date by themselves.
    articles: &'static [&'static str],
    /// Between a day, a month and a year.
    of: &'static [&'static str],
    at: &'static [&'static str],
    clock: &'static [&'static str],
    noon: &'static [&'static str],
    midnight: &'static [&'static str],
    /// Parts of the day and their hours, from the longest phrase.
    parts: &'static [(&'static str, i8)],
    /// Those that are read after "every" alone ("cada noche").
    every_parts: &'static [(&'static str, i8)],
    /// The same, with today in the word ("tonight").
    parts_today: &'static [(&'static str, i8)],
    every: &'static [&'static str],
    other: &'static [&'static str],
    /// "om de week": every other.
    every_other: &'static [&'static str],
    /// One word for a whole repeat.
    adverbs: &'static [(&'static str, Unit)],
    and: &'static [&'static str],
    last: &'static [&'static str],
    ordinals: &'static [(&'static str, i8)],
    numbers: &'static [(&'static str, i32)],
    start: &'static [&'static str],
    until: &'static [&'static str],
    during: &'static [&'static str],
    from: &'static [&'static str],
    to: &'static [&'static str],
    units: &'static [(&'static str, Unit)],
    /// From Monday, the first of each the full name. Short ones that are
    /// also ordinary words aren't read in a task's name on their own.
    weekdays: [&'static [&'static str]; 7],
    months: [&'static [&'static str]; 12],
    /// Weekday names that mean something else too.
    unsure: &'static [&'static str],
    /// Days with a name.
    feasts: &'static [(&'static str, i8, i8)],
}

static LANGUAGES: &[Language] = &[
    Language {
        code: "en",
        today: &["today", "tod"],
        tomorrow: &["tomorrow", "tom", "tmr", "tmrw"],
        after_tomorrow: &["day after tomorrow", "the day after tomorrow"],
        yesterday: &["yesterday"],
        never: &["no date", "no due date"],
        someday: &["someday"],
        later_this_week: &["later this week"],
        end_of_month: &["end of month", "end of the month", "eom"],
        of_month: &["of the month", "of each month", "of every month"],
        firsts: (false, false),
        mid: &["mid"],
        next: &["next"],
        next_after: &[],
        coming: &["coming"],
        coming_after: &[],
        this: &["this"],
        weekend: &["weekend"],
        within: &["in", "+"],
        before: &["before"],
        after: &["after"],
        on: &["on", "the"],
        articles: &["the"],
        of: &["of", "in"],
        at: &["at", "@"],
        clock: &["o'clock", "h"],
        noon: &["noon"],
        midnight: &["midnight"],
        parts: &[("in the morning", 9), ("in the afternoon", 12), ("in the evening", 19), ("at night", 22), ("morning", 9), ("afternoon", 12), ("evening", 19), ("night", 22)],
        every_parts: &[],
        parts_today: &[("tonight", 22), ("this morning", 9), ("this afternoon", 12), ("this evening", 19)],
        every: &["every", "ev", "each"],
        other: &["other"],
        every_other: &[],
        adverbs: &[("daily", Unit::Day), ("weekly", Unit::Week), ("monthly", Unit::Month), ("quarterly", Unit::Quarter), ("yearly", Unit::Year), ("annually", Unit::Year), ("everyday", Unit::Day)],
        and: &["and", "&"],
        last: &["last"],
        ordinals: &[("first", 1), ("second", 2), ("third", 3), ("fourth", 4), ("fifth", 5)],
        numbers: &[
            ("a", 1),
            ("an", 1),
            ("one", 1),
            ("two", 2),
            ("three", 3),
            ("four", 4),
            ("five", 5),
            ("six", 6),
            ("seven", 7),
            ("eight", 8),
            ("nine", 9),
            ("ten", 10),
            ("eleven", 11),
            ("twelve", 12),
        ],
        start: &["starting on", "starting in", "starting at", "starting from", "starting", "beginning", "from"],
        until: &["until", "till", "ending on", "ending in", "ending"],
        during: &["for"],
        from: &["from"],
        to: &["to", "until", "till"],
        units: &[
            ("minute", Unit::Minute),
            ("minutes", Unit::Minute),
            ("min", Unit::Minute),
            ("mins", Unit::Minute),
            ("hour", Unit::Hour),
            ("hours", Unit::Hour),
            ("hr", Unit::Hour),
            ("hrs", Unit::Hour),
            ("day", Unit::Day),
            ("days", Unit::Day),
            ("weekday", Unit::Workday),
            ("weekdays", Unit::Workday),
            ("workday", Unit::Workday),
            ("workdays", Unit::Workday),
            ("week", Unit::Week),
            ("weeks", Unit::Week),
            ("month", Unit::Month),
            ("months", Unit::Month),
            ("quarter", Unit::Quarter),
            ("quarters", Unit::Quarter),
            ("year", Unit::Year),
            ("years", Unit::Year),
        ],
        weekdays: [
            &["monday", "mon", "mondays"],
            &["tuesday", "tue", "tues", "tuesdays"],
            &["wednesday", "wed", "weds", "wednesdays"],
            &["thursday", "thu", "thur", "thurs", "thursdays"],
            &["friday", "fri", "fridays"],
            &["saturday", "sat", "saturdays"],
            &["sunday", "sun", "sundays"],
        ],
        months: [
            &["january", "jan"],
            &["february", "feb"],
            &["march", "mar"],
            &["april", "apr"],
            &["may"],
            &["june", "jun"],
            &["july", "jul"],
            &["august", "aug"],
            &["september", "sep", "sept"],
            &["october", "oct"],
            &["november", "nov"],
            &["december", "dec"],
        ],
        unsure: &["sun", "sat", "wed"],
        feasts: &[
            ("new year's day", 1, 1),
            ("new year day", 1, 1),
            ("new years day", 1, 1),
            ("valentine's day", 2, 14),
            ("valentines day", 2, 14),
            ("valentine", 2, 14),
            ("halloween", 10, 31),
            ("new year's eve", 12, 31),
            ("new years eve", 12, 31),
            ("new year eve", 12, 31),
        ],
    },
    Language {
        code: "nl",
        today: &["vandaag"],
        tomorrow: &["morgen"],
        after_tomorrow: &["overmorgen"],
        yesterday: &["gisteren"],
        never: &["geen datum"],
        someday: &["ooit"],
        later_this_week: &["later deze week"],
        end_of_month: &["eind van de maand", "einde van de maand", "eind maand"],
        of_month: &["van de maand", "van elke maand"],
        firsts: (false, true),
        mid: &["half", "midden"],
        next: &["volgende", "volgend"],
        next_after: &[],
        coming: &["komende", "komend", "aankomende", "aankomend"],
        coming_after: &[],
        this: &["dit", "deze"],
        weekend: &["weekend"],
        within: &["over", "+"],
        before: &["voor"],
        after: &["na"],
        on: &["op", "de"],
        articles: &["de"],
        of: &["van", "in"],
        at: &["om", "@"],
        clock: &["uur", "u"],
        noon: &["twaalf uur 's middags"],
        midnight: &["middernacht"],
        parts: &[
            ("in de ochtend", 9),
            ("in de middag", 12),
            ("in de avond", 19),
            ("'s ochtends", 9),
            ("'s morgens", 9),
            ("'s middags", 12),
            ("'s avonds", 19),
            ("'s nachts", 22),
            ("ochtend", 9),
            ("middag", 12),
            ("avond", 19),
            ("nacht", 22),
        ],
        every_parts: &[],
        parts_today: &[("vanochtend", 9), ("vanmorgen", 9), ("vanmiddag", 12), ("vanavond", 19), ("vannacht", 22)],
        every: &["elke", "iedere", "ieder", "elk"],
        other: &["andere"],
        every_other: &["om de"],
        adverbs: &[("dagelijks", Unit::Day), ("wekelijks", Unit::Week), ("maandelijks", Unit::Month), ("jaarlijks", Unit::Year)],
        and: &["en", "&"],
        last: &["laatste"],
        ordinals: &[("eerste", 1), ("tweede", 2), ("derde", 3), ("vierde", 4), ("vijfde", 5)],
        numbers: &[("een", 1), ("twee", 2), ("drie", 3), ("vier", 4), ("vijf", 5), ("zes", 6), ("zeven", 7), ("acht", 8), ("negen", 9), ("tien", 10), ("elf", 11), ("twaalf", 12)],
        start: &["beginnend op", "vanaf", "startend op"],
        until: &["tot en met", "t/m", "tot"],
        during: &["gedurende", "voor"],
        from: &["van"],
        to: &["tot"],
        units: &[
            ("minuut", Unit::Minute),
            ("minuten", Unit::Minute),
            ("min", Unit::Minute),
            ("uur", Unit::Hour),
            ("uren", Unit::Hour),
            ("dag", Unit::Day),
            ("dagen", Unit::Day),
            ("werkdag", Unit::Workday),
            ("werkdagen", Unit::Workday),
            ("weekdag", Unit::Workday),
            ("week", Unit::Week),
            ("weken", Unit::Week),
            ("maand", Unit::Month),
            ("maanden", Unit::Month),
            ("kwartaal", Unit::Quarter),
            ("jaar", Unit::Year),
            ("jaren", Unit::Year),
        ],
        weekdays: [&["maandag", "ma"], &["dinsdag", "di"], &["woensdag", "wo", "woe"], &["donderdag", "do"], &["vrijdag", "vr", "vrij"], &["zaterdag", "za", "zat"], &["zondag", "zo", "zon"]],
        months: [
            &["januari", "jan"],
            &["februari", "feb"],
            &["maart", "mrt"],
            &["april", "apr"],
            &["mei"],
            &["juni", "jun"],
            &["juli", "jul"],
            &["augustus", "aug"],
            &["september", "sep", "sept"],
            &["oktober", "okt"],
            &["november", "nov"],
            &["december", "dec"],
        ],
        unsure: &["ma", "di", "wo", "do", "vr", "za", "zo", "zon", "zat", "vrij"],
        feasts: &[("nieuwjaarsdag", 1, 1), ("nieuwjaar", 1, 1), ("valentijnsdag", 2, 14), ("oudejaarsavond", 12, 31), ("oudjaar", 12, 31)],
    },
    Language {
        code: "de",
        today: &["heute"],
        tomorrow: &["morgen"],
        after_tomorrow: &["ubermorgen"],
        yesterday: &["gestern"],
        never: &["kein datum", "kein falligkeitsdatum"],
        someday: &["irgendwann"],
        later_this_week: &["spater diese woche", "spater in dieser woche"],
        end_of_month: &["ende des monats", "monatsende"],
        of_month: &["des monats", "im monat"],
        firsts: (true, true),
        mid: &["mitte"],
        next: &["nachste", "nachsten", "nachster", "nachstes"],
        next_after: &[],
        coming: &["kommende", "kommenden", "kommender", "kommendes"],
        coming_after: &[],
        this: &["dieses", "diesen", "diese"],
        weekend: &["wochenende"],
        within: &["in", "+"],
        before: &["vor"],
        after: &["nach"],
        on: &["am", "den", "der"],
        articles: &["den", "der"],
        of: &["im", "des"],
        at: &["um", "@"],
        clock: &["uhr", "h"],
        noon: &["mittags"],
        midnight: &["mitternacht"],
        parts: &[
            ("am morgen", 9),
            ("am vormittag", 9),
            ("am nachmittag", 12),
            ("am abend", 19),
            ("in der nacht", 22),
            ("fruh", 9),
            ("vormittag", 9),
            ("mittag", 12),
            ("nachmittag", 12),
            ("abend", 19),
            ("nacht", 22),
            ("morgens", 9),
            ("abends", 19),
        ],
        every_parts: &[("morgen", 9)],
        parts_today: &[],
        every: &["jeden", "jede", "jedes", "alle"],
        other: &["zweiten", "zweite", "zweites"],
        every_other: &[],
        adverbs: &[("taglich", Unit::Day), ("wochentlich", Unit::Week), ("monatlich", Unit::Month), ("vierteljahrlich", Unit::Quarter), ("jahrlich", Unit::Year)],
        and: &["und", "&"],
        last: &["letzten", "letzte", "letzter"],
        ordinals: &[("ersten", 1), ("erste", 1), ("dritten", 3), ("dritte", 3), ("vierten", 4), ("vierte", 4), ("funften", 5)],
        numbers: &[
            ("ein", 1),
            ("eine", 1),
            ("einem", 1),
            ("einer", 1),
            ("zwei", 2),
            ("drei", 3),
            ("vier", 4),
            ("funf", 5),
            ("sechs", 6),
            ("sieben", 7),
            ("acht", 8),
            ("neun", 9),
            ("zehn", 10),
            ("elf", 11),
            ("zwolf", 12),
        ],
        start: &["beginnend am", "ab dem", "ab"],
        until: &["bis zum", "bis"],
        during: &["fur"],
        from: &["von"],
        to: &["bis"],
        units: &[
            ("minute", Unit::Minute),
            ("minuten", Unit::Minute),
            ("min", Unit::Minute),
            ("stunde", Unit::Hour),
            ("stunden", Unit::Hour),
            ("tag", Unit::Day),
            ("tage", Unit::Day),
            ("tagen", Unit::Day),
            ("werktag", Unit::Workday),
            ("werktage", Unit::Workday),
            ("arbeitstag", Unit::Workday),
            ("arbeitstage", Unit::Workday),
            ("wochentag", Unit::Workday),
            ("woche", Unit::Week),
            ("wochen", Unit::Week),
            ("monat", Unit::Month),
            ("monate", Unit::Month),
            ("monaten", Unit::Month),
            ("quartal", Unit::Quarter),
            ("jahr", Unit::Year),
            ("jahre", Unit::Year),
            ("jahren", Unit::Year),
        ],
        weekdays: [
            &["montag", "mo", "montags"],
            &["dienstag", "di", "dienstags"],
            &["mittwoch", "mi", "mittwochs"],
            &["donnerstag", "do", "donnerstags"],
            &["freitag", "fr", "freitags"],
            &["samstag", "sa", "sonnabend", "samstags"],
            &["sonntag", "so", "sonntags"],
        ],
        months: [
            &["januar", "jan", "janner"],
            &["februar", "feb"],
            &["marz", "mrz", "mar"],
            &["april", "apr"],
            &["mai"],
            &["juni", "jun"],
            &["juli", "jul"],
            &["august", "aug"],
            &["september", "sep", "sept"],
            &["oktober", "okt"],
            &["november", "nov"],
            &["dezember", "dez"],
        ],
        unsure: &["mo", "di", "mi", "do", "fr", "sa", "so"],
        feasts: &[("neujahr", 1, 1), ("valentinstag", 2, 14), ("halloween", 10, 31), ("silvester", 12, 31)],
    },
    Language {
        code: "es",
        today: &["hoy"],
        tomorrow: &["manana"],
        after_tomorrow: &["pasado manana"],
        yesterday: &["ayer"],
        never: &["sin fecha"],
        someday: &["algun dia"],
        later_this_week: &["mas tarde esta semana"],
        end_of_month: &["fin de mes", "final de mes", "a fin de mes"],
        of_month: &["del mes", "de cada mes"],
        firsts: (true, true),
        mid: &["mediados de"],
        next: &["proximo", "proxima", "el proximo", "la proxima"],
        next_after: &["proximo", "proxima"],
        coming: &[],
        coming_after: &["que viene"],
        this: &["este", "esta"],
        weekend: &["fin de semana"],
        within: &["en", "dentro de", "+"],
        before: &["antes de", "antes del"],
        after: &["despues de", "despues del"],
        on: &["el", "la"],
        articles: &["el", "la"],
        of: &["de", "del"],
        at: &["a las", "a la", "@"],
        clock: &["h", "horas"],
        noon: &["al mediodia", "mediodia"],
        midnight: &["a medianoche", "medianoche"],
        parts: &[("por la manana", 9), ("de la manana", 9), ("por la tarde", 12), ("de la tarde", 12), ("por la noche", 19), ("de la noche", 19)],
        every_parts: &[("manana", 9), ("tarde", 12), ("noche", 19), ("mananas", 9), ("tardes", 12), ("noches", 19)],
        parts_today: &[("esta manana", 9), ("esta tarde", 12), ("esta noche", 19)],
        every: &["cada", "todos los", "todas las"],
        other: &["otro", "otra"],
        every_other: &[],
        adverbs: &[("diariamente", Unit::Day), ("semanalmente", Unit::Week), ("mensualmente", Unit::Month), ("trimestralmente", Unit::Quarter), ("anualmente", Unit::Year)],
        and: &["y", "&"],
        last: &["ultimo", "ultima"],
        ordinals: &[("primer", 1), ("primero", 1), ("segundo", 2), ("tercer", 3), ("cuarto", 4), ("quinto", 5)],
        numbers: &[("un", 1), ("una", 1), ("dos", 2), ("tres", 3), ("cuatro", 4), ("cinco", 5), ("seis", 6), ("siete", 7), ("ocho", 8), ("nueve", 9), ("diez", 10), ("once", 11), ("doce", 12)],
        start: &["empezando el", "comenzando el", "a partir del", "a partir de", "desde el", "desde"],
        until: &["hasta el", "hasta"],
        during: &["durante", "por"],
        from: &["de"],
        to: &["a"],
        units: &[
            ("minuto", Unit::Minute),
            ("minutos", Unit::Minute),
            ("min", Unit::Minute),
            ("hora", Unit::Hour),
            ("horas", Unit::Hour),
            ("dia", Unit::Day),
            ("dias", Unit::Day),
            ("dia laborable", Unit::Workday),
            ("dias laborables", Unit::Workday),
            ("semana", Unit::Week),
            ("semanas", Unit::Week),
            ("mes", Unit::Month),
            ("meses", Unit::Month),
            ("trimestre", Unit::Quarter),
            ("ano", Unit::Year),
            ("anos", Unit::Year),
        ],
        weekdays: [&["lunes", "lun"], &["martes", "mar"], &["miercoles", "mie"], &["jueves", "jue"], &["viernes", "vie"], &["sabado", "sab", "sabados"], &["domingo", "dom", "domingos"]],
        months: [
            &["enero", "ene"],
            &["febrero", "feb"],
            &["marzo", "mar"],
            &["abril", "abr"],
            &["mayo", "may"],
            &["junio", "jun"],
            &["julio", "jul"],
            &["agosto", "ago"],
            &["septiembre", "sep", "sept", "setiembre"],
            &["octubre", "oct"],
            &["noviembre", "nov"],
            &["diciembre", "dic"],
        ],
        unsure: &["mar", "dom", "vie"],
        feasts: &[("ano nuevo", 1, 1), ("san valentin", 2, 14), ("halloween", 10, 31), ("nochevieja", 12, 31)],
    },
];

/// Letters without their marks, in small letters: "Mañana" is "manana".
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ë' | 'ê' => out.push('e'),
            'í' | 'ì' | 'ï' | 'î' => out.push('i'),
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => out.push('o'),
            'ú' | 'ù' | 'ü' | 'û' => out.push('u'),
            'ñ' => out.push('n'),
            'ç' => out.push('c'),
            'ß' => out.push_str("ss"),
            '’' | '‘' => out.push('\''),
            c => out.push(c),
        }
    }
    out
}

/// A word and where it stands. Commas are words of their own.
#[derive(Debug, Clone)]
struct Word {
    text: String,
    span: Range<usize>,
}

fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start = None;
    let mut push = |from: usize, to: usize| {
        let t = fold(&text[from..to]);
        // "Maandagochtend" and "Freitagabend" are two words in one.
        let day = LANGUAGES.iter().filter(|l| matches!(l.code, "nl" | "de")).find_map(|l| {
            let day = l.weekdays.iter().find_map(|names| names.first().filter(|n| t.starts_with(**n)))?;
            l.parts.iter().any(|(p, _)| *p == &t[day.len()..]).then_some(day.len())
        });
        match day {
            Some(n) => out.extend([Word { text: t[..n].into(), span: from..from + n }, Word { text: t[n..].into(), span: from + n..to }]),
            None => out.push(Word { text: t, span: from..to }),
        }
    };
    for (i, c) in text.char_indices() {
        if c.is_whitespace() || c == ',' {
            if let Some(s) = start.take() {
                push(s, i);
            }
            if c == ',' {
                push(i, i + 1);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        push(s, text.len());
    }
    out
}

fn date(y: i16, m: i8, d: i8) -> Option<Date> {
    Date::new(y, m, d).ok()
}

/// 1 for Monday to 7.
pub fn weekday(d: Date) -> i8 {
    d.weekday().to_monday_one_offset()
}

pub fn plus(d: Date, days: i32) -> Date {
    d.checked_add(days.days()).unwrap_or(d)
}

/// The next day that is this weekday, after `d`.
fn next_weekday(d: Date, day: i8) -> Date {
    let ahead = (day - weekday(d)).rem_euclid(7);
    plus(d, if ahead == 0 { 7 } else { ahead as i32 })
}

/// The first day from `d` that is this weekday, `d` itself among them.
fn this_weekday(d: Date, day: i8) -> Date {
    plus(d, (day - weekday(d)).rem_euclid(7) as i32)
}

fn last_of(y: i16, m: i8) -> i8 {
    date(y, m, 1).map_or(28, |d| d.days_in_month())
}

/// A day and a month without a year: this year's, or next year's when
/// that has gone.
fn coming(today: Date, m: i8, d: i8) -> Option<Date> {
    (0..=8).filter_map(|n| date(today.year() + n, m, d)).find(|x| *x >= today)
}

/// The nth weekday or workday of a month.
fn nth(y: i16, m: i8, n: i8, what: i8) -> Option<Date> {
    let is = |d: Date| if what == 0 { weekday(d) <= 5 } else { weekday(d) == what };
    let last = last_of(y, m);
    if n < 0 { (1..=last).rev().filter_map(|d| date(y, m, d)).find(|d| is(*d)) } else { (1..=last).filter_map(|d| date(y, m, d)).filter(|d| is(*d)).nth(n as usize - 1) }
}

struct Reader<'a> {
    w: &'a [Word],
    l: &'static Language,
    c: &'a Context,
    /// In a task's name: short words that mean something else too are
    /// left alone unless something beside them makes it a date.
    strict: bool,
}

/// A day, and a time if the words had one with it.
type Day = (Date, Option<Time>, usize);

impl Reader<'_> {
    fn text(&self, i: usize) -> &str {
        self.w.get(i).map_or("", |w| w.text.as_str())
    }

    /// The longest of these phrases that stands here: where it ends.
    fn phrase(&self, i: usize, list: &[&str]) -> Option<usize> {
        list.iter().filter_map(|p| self.one(i, p)).max()
    }

    fn one(&self, i: usize, phrase: &str) -> Option<usize> {
        let mut at = i;
        for part in phrase.split(' ') {
            if self.text(at) != part {
                return None;
            }
            at += 1;
        }
        Some(at)
    }

    fn table<T: Copy>(&self, i: usize, list: &[(&str, T)]) -> Option<(T, usize)> {
        list.iter().filter_map(|(p, v)| self.one(i, p).map(|n| (*v, n))).max_by_key(|(_, n)| *n)
    }

    fn weekday(&self, i: usize) -> Option<(i8, usize)> {
        let t = self.text(i).trim_end_matches('.');
        self.l.weekdays.iter().position(|names| names.contains(&t)).map(|n| (n as i8 + 1, i + 1))
    }

    fn month(&self, i: usize) -> Option<(i8, usize)> {
        let t = self.text(i).trim_end_matches('.');
        self.l.months.iter().position(|names| names.contains(&t)).map(|n| (n as i8 + 1, i + 1))
    }

    /// "5", "five".
    fn number(&self, i: usize) -> Option<(i32, usize)> {
        let t = self.text(i);
        if let Ok(n) = t.parse::<i32>() {
            return (n >= 0 && !t.starts_with('+') && t.len() <= 4).then_some((n, i + 1));
        }
        self.table(i, self.l.numbers)
    }

    /// "27th", "3rd", "1e", "27.", "1º", "first".
    fn ordinal(&self, i: usize) -> Option<(i8, usize)> {
        let t = self.text(i);
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        let ends = match self.l.code {
            "en" => ["st", "nd", "rd", "th"].as_slice(),
            "nl" => &["e", "ste", "de"],
            "de" => &["."],
            _ => &["º", "o", "°", "a", "ª"],
        };
        if (1..=2).contains(&digits) && ends.contains(&&t[digits..]) {
            return t[..digits].parse().ok().filter(|n| (1..=31).contains(n)).map(|n| (n, i + 1));
        }
        self.table(i, self.l.ordinals)
    }

    /// A day of the month: "27", "27th".
    fn day_number(&self, i: usize) -> Option<(i8, usize)> {
        self.ordinal(i).or_else(|| {
            let t = self.text(i);
            (t.len() <= 2).then(|| t.parse().ok()).flatten().filter(|n| (1..=31).contains(n)).map(|n: i8| (n, i + 1))
        })
    }

    fn unit(&self, i: usize) -> Option<(Unit, usize)> {
        self.table(i, self.l.units)
    }

    /// "5 days", "5d", "a week", "2h30m" (as minutes).
    fn amount(&self, i: usize) -> Option<(i32, Unit, usize)> {
        if let Some((n, at)) = self.number(i)
            && let Some((u, end)) = self.unit(at)
        {
            return Some((n, u, end));
        }
        minutes(self.text(i)).map(|m| (m, Unit::Minute, i + 1))
    }

    /// An amount in minutes: "25 minutes", "1h15m", and "1u15min" in Dutch.
    fn length(&self, i: usize) -> Option<(i64, usize)> {
        match self.amount(i) {
            Some((n, Unit::Minute, end)) => Some((n as i64, end)),
            Some((n, Unit::Hour, end)) => Some((n as i64 * 60, end)),
            Some(_) => None,
            None if self.l.code == "nl" => minutes(&self.text(i).replacen('u', "h", 1)).map(|m| (m as i64, i + 1)),
            None => None,
        }
    }

    /// "9:30", "7pm", "16:00", "9h", "9 uur", "noon". A bare number only
    /// after "at".
    fn time(&self, i: usize) -> Option<(Time, usize)> {
        if let Some(n) = self.phrase(i, self.l.noon) {
            return Some((Time::constant(12, 0, 0, 0), n));
        }
        if let Some(n) = self.phrase(i, self.l.midnight) {
            return Some((Time::constant(0, 0, 0, 0), n));
        }
        let (at, said) = match self.phrase(i, self.l.at) {
            Some(n) => (n, true),
            None => (i, false),
        };
        if said {
            if let Some(n) = self.phrase(at, self.l.noon) {
                return Some((Time::constant(12, 0, 0, 0), n));
            }
            if let Some(n) = self.phrase(at, self.l.midnight) {
                return Some((Time::constant(0, 0, 0, 0), n));
            }
        }
        let t = self.text(at).trim_start_matches('@');
        let said = said || self.text(at).starts_with('@');
        let (t, half) = match (t.strip_suffix("am").or_else(|| t.strip_suffix("a.m.")), t.strip_suffix("pm").or_else(|| t.strip_suffix("p.m."))) {
            (Some(t), _) => (t, Some(false)),
            (_, Some(t)) => (t, Some(true)),
            _ => (t, None),
        };
        let mut end = at + 1;
        let half = half.or_else(|| {
            match self.text(at + 1) {
                "am" | "a.m." => Some(false),
                "pm" | "p.m." => Some(true),
                _ => None,
            }
            .inspect(|_| end += 1)
        });
        // ("9u30" and "9h30" as well.)
        let split = t.find([':', 'u', 'h']).or_else(|| t.find('.').filter(|_| half.is_some() || said));
        let (h, m, plain) = match split {
            Some(k) => (&t[..k], &t[k + 1..], false),
            None => (t, "", true),
        };
        let digits = |s: &str| !s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(h) || !(m.is_empty() || (digits(m) && m.len() == 2)) {
            return None;
        }
        let mut clock = !plain;
        if plain
            && half.is_none()
            && let Some(n) = self.phrase(end, self.l.clock)
        {
            // ("over 5 uur" is an amount and is read before a time.)
            end = n;
            clock = true;
        }
        if plain && half.is_none() && !said && !clock {
            return None;
        }
        // ("9:" isn't a time; "9u" and "9h" are.)
        if !plain && m.is_empty() && t.ends_with(':') {
            return None;
        }
        let hour: i8 = h.parse().ok()?;
        let hour = match half {
            Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
            Some(_) => return None,
            None => hour,
        };
        Time::new(hour, m.parse().unwrap_or(0), 0, 0).ok().map(|t| (t, end))
    }

    fn part_of_day(&self, i: usize) -> Option<(Time, usize)> {
        self.table(i, self.l.parts).and_then(|(h, n)| Some((Time::new(h, 0, 0, 0).ok()?, n)))
    }

    /// The same right after "every".
    fn every_part(&self, i: usize) -> Option<(Time, usize)> {
        self.part_of_day(i).or_else(|| self.table(i, self.l.every_parts).and_then(|(h, n)| Some((Time::new(h, 0, 0, 0).ok()?, n))))
    }

    /// A day by itself: everything but a time.
    fn day(&self, i: usize) -> Option<Day> {
        let today = self.c.today();
        let l = self.l;
        let mut best: Option<Day> = None;
        let mut take = |d: Option<Date>, n: usize| {
            if let Some(d) = d
                && best.as_ref().is_none_or(|b| n > b.2)
            {
                best = Some((d, None, n));
            }
        };
        if let Some(n) = self.phrase(i, l.today) {
            take(Some(today), n);
        }
        if let Some(n) = self.phrase(i, l.tomorrow) {
            take(Some(plus(today, 1)), n);
        }
        if let Some(n) = self.phrase(i, l.after_tomorrow) {
            take(Some(plus(today, 2)), n);
        }
        if let Some(n) = self.phrase(i, l.yesterday) {
            take(Some(plus(today, -1)), n);
        }
        if let Some(n) = self.phrase(i, l.someday) {
            take(today.checked_add(2.months()).ok(), n);
        }
        if let Some(n) = self.phrase(i, l.later_this_week) {
            take(Some(plus(today, 2)), n);
        }
        if let Some(n) = self.phrase(i, l.end_of_month) {
            take(date(today.year(), today.month(), last_of(today.year(), today.month())), n);
        }
        if let Some(n) = self.phrase(i, l.mid)
            && let Some((m, n)) = self.month(n)
        {
            take(coming(today, m, 15), n);
        }
        if let Some((_, m, d, n)) = l.feasts.iter().filter_map(|(p, m, d)| self.one(i, p).map(|n| (p, *m, *d, n))).max_by_key(|f| f.3) {
            take(coming(today, m, d), n);
        }
        // This weekend, the weekend: today when it has begun.
        let to_weekend = (self.c.weekend - weekday(today)).rem_euclid(7) as i32;
        if let Some(n) = self.phrase(i, l.this).and_then(|n| self.phrase(n, l.weekend)) {
            take(Some(plus(today, to_weekend)), n);
        }
        if let Some((d, n)) = self.phrase(i, l.this).and_then(|n| self.weekday(n)) {
            take(Some(this_weekday(today, d)), n);
        }
        // Next …, on either side of what it is about.
        let on = self.phrase(i, l.on).unwrap_or(i);
        let next = [
            (self.phrase(i, l.next).or_else(|| self.phrase(on, l.next)), None, false),
            (self.phrase(on, l.coming), None, true),
            (Some(on), Some(l.next_after), false),
            (Some(on), Some(l.coming_after), true),
        ];
        for (at, after, coming) in next {
            let Some(at) = at else { continue };
            let end = |n: usize| after.map_or(Some(n), |a| self.phrase(n, a));
            if let Some(n) = self.phrase(at, l.weekend).and_then(end) {
                take(Some(plus(today, if coming && to_weekend > 0 { to_weekend } else { to_weekend + 7 })), n);
            }
            if let Some((d, n)) = self.weekday(at)
                && let Some(n) = end(n)
            {
                // "Next tuesday" is a week after the first one to come,
                // however far off that is.
                take(Some(if coming { next_weekday(today, d) } else { plus(this_weekday(today, d), 7) }), n);
            }
            if let Some((u, n)) = self.unit(at)
                && let Some(n) = end(n)
            {
                let (month, year) = l.firsts;
                match u {
                    Unit::Week => take(Some(next_weekday(today, self.c.next_week)), n),
                    Unit::Month => take(today.checked_add(1.month()).ok().map(|d| if month { d.first_of_month() } else { d }), n),
                    Unit::Year => take(if year { date(today.year() + 1, 1, 1) } else { today.checked_add(1.year()).ok() }, n),
                    _ => {}
                }
            }
        }
        // 2026-12-25, 27/1, 27.1., 01/27/2023.
        if let Some(d) = self.figures(self.text(i)) {
            take(Some(d), i + 1);
        }
        // The words that may stand before a day or a month.
        let at = self.phrase(i, l.on).unwrap_or(i);
        if let Some((d, n)) = self.weekday(at) {
            let short = l.unsure.contains(&self.text(at));
            // ("sat" in a name is a word unless "on" or a time is with it,
            // and so is "sun" after "the".)
            let bare = at == i || l.articles.contains(&self.text(i));
            if !(self.strict && short && bare && self.time(n).is_none()) {
                take(Some(this_weekday(today, d)), n);
            }
        }
        if let Some((n_th, n)) = self.nth_what(at)
            && let Some((m, n)) = self.month(self.phrase(n, l.of).unwrap_or(n))
        {
            let this = nth(today.year(), m, n_th.0, n_th.1).filter(|d| *d >= today);
            take(this.or_else(|| nth(today.year() + 1, m, n_th.0, n_th.1)), n);
        }
        let with_year = |m: i8, d: i8, n: usize| -> (Option<Date>, usize) {
            let at = if self.text(n) == "," { n + 1 } else { self.phrase(n, l.of).unwrap_or(n) };
            match self.text(at).parse::<i16>().ok().filter(|y| (1970..=2200).contains(y) && self.text(at).len() == 4) {
                Some(y) => (date(y, m, d), at + 1),
                None => (coming(today, m, d), n),
            }
        };
        if let Some((d, n)) = self.day_number(at) {
            if let Some((m, n)) = self.month(self.phrase(n, l.of).unwrap_or(n)) {
                let (d, n) = with_year(m, d, n);
                take(d, n);
            } else if self.text(at).len() > 2 || (self.ordinal(at).is_some() && self.text(at).as_bytes()[0].is_ascii_digit()) {
                // "27th" by itself: this month's, or the next one's.
                if self.text(at).as_bytes()[0].is_ascii_digit() && !(self.strict && self.l.code == "de") {
                    let mut month = today.first_of_month();
                    for _ in 0..12 {
                        if let Some(x) = date(month.year(), month.month(), d).filter(|x| *x >= today) {
                            take(Some(x), n);
                            break;
                        }
                        month = month.checked_add(1.month()).ok()?;
                    }
                }
            }
        }
        if let Some((m, n)) = self.month(at)
            && let Some((d, n)) = self.day_number(self.phrase(n, l.on).unwrap_or(n))
        {
            let (d, n) = with_year(m, d, n);
            take(d, n);
        }
        best
    }

    /// Figures alone. Both orders are taken where only one can be right.
    fn figures(&self, t: &str) -> Option<Date> {
        let today = self.c.today();
        let sep = ['-', '/', '.'].into_iter().find(|s| t.contains(*s))?;
        let parts: Vec<&str> = t.trim_end_matches('.').split(sep).collect();
        if !parts.iter().all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let n: Vec<i16> = parts.iter().filter_map(|p| p.parse().ok()).collect();
        // (27.1 is a figure as well: with dots only German's 27.1. is.)
        if sep == '.' && !(self.l.code == "de" && (parts.len() == 3 || t.ends_with('.'))) {
            return None;
        }
        let day_month = |a: i16, b: i16| -> (i8, i8) {
            let (a, b) = (a.min(99) as i8, b.min(99) as i8);
            let month_first = if a > 12 { false } else { b > 12 || (self.c.month_first && sep != '.') };
            if month_first { (b, a) } else { (a, b) }
        };
        match n[..] {
            [y, m, d] if parts[0].len() == 4 => date(y, m as i8, d as i8),
            [a, b, y] if parts[2].len() == 4 || parts[2].len() == 2 => {
                let (d, m) = day_month(a, b);
                date(if y < 100 { 2000 + y } else { y }, m, d)
            }
            // (Two parts with a dash are a range or a score.)
            [a, b] if sep != '-' && parts[0].len() <= 2 && parts[1].len() <= 2 => {
                let (d, m) = day_month(a, b);
                coming(today, m, d)
            }
            _ => None,
        }
    }

    /// "first friday", "last workday", "3rd thu".
    fn nth_what(&self, i: usize) -> Option<((i8, i8), usize)> {
        let (n, at) = match self.phrase(i, self.l.last) {
            Some(at) => (-1, at),
            None => self.ordinal(i)?,
        };
        if let Some((d, end)) = self.weekday(at) {
            return (n <= 5).then_some(((n, d), end));
        }
        matches!(self.unit(at), Some((Unit::Workday, _))).then(|| ((n, 0), self.unit(at).unwrap().1))
    }

    /// One date with or without a time, either way round.
    fn once(&self, i: usize) -> Option<(At, usize, Option<i64>)> {
        let c = self.c;
        let today = c.today();
        let l = self.l;
        // In 5 days, +5 days, in 2 hours.
        if let Some(at) = self.phrase(i, l.within)
            && let Some((n, u, end)) = self.amount(at)
        {
            return self.ahead(n, u, end);
        }
        if let Some(rest) = self.text(i).strip_prefix('+')
            && let Ok(n) = rest.parse::<i32>()
            && let Some((u, end)) = self.unit(i + 1)
        {
            return self.ahead(n, u, end);
        }
        // 5 days ago, as filters write it: "-5 days".
        if !self.strict
            && let Some(rest) = self.text(i).strip_prefix('-')
            && let Ok(n) = rest.parse::<i32>()
            && let Some((u, end)) = self.unit(i + 1)
        {
            return self.ahead(-n, u, end);
        }
        // Six weeks before 21 July.
        if let Some((n, u, at)) = self.amount(i) {
            for (words, sign) in [(l.before, -1), (l.after, 1)] {
                if let Some(at) = self.phrase(at, words)
                    && let Some((d, _, end)) = self.day(at)
                {
                    return Some((At::Day(shift(d, n * sign, u)?), end, None));
                }
            }
        }
        if let Some((h, n)) = self.table(i, l.parts_today) {
            return Some((At::Local(today.at(h, 0, 0, 0)), n, None));
        }
        // ("friday" is today on a Friday, until its time has gone.)
        let timed = |i: usize, n: usize, d: Date, t: Time| {
            let by_name = self.weekday(self.phrase(i, l.on).unwrap_or(i)).is_some_and(|(_, end)| end == n);
            At::Local(if by_name && d == today && t <= c.now.time() { plus(d, 7) } else { d }.to_datetime(t))
        };
        if let Some((d, t, n)) = self.day(i).or_else(|| self.joined_word(i)) {
            if let Some(t) = t {
                return Some((At::Local(d.to_datetime(t)), n, None));
            }
            if let Some((t, end, minutes)) = self.time_or_range(n) {
                return Some((timed(i, n, d, t), end, minutes));
            }
            if let Some((t, end)) = self.part_of_day(n) {
                return Some((timed(i, n, d, t), end, None));
            }
            return Some((At::Day(d), n, None));
        }
        let (t, n, minutes) = self.time_or_range(i).or_else(|| {
            // (A part of the day alone only as a phrase: "in the evening".)
            let (t, n) = self.part_of_day(i)?;
            (n > i + 1).then_some((t, n, None))
        })?;
        if let Some((d, None, end)) = self.day(n) {
            return Some((timed(n, end, d, t), end, minutes));
        }
        // A time alone: today, or tomorrow when it has gone.
        let d = if t > c.now.time() { today } else { plus(today, 1) };
        Some((At::Local(d.to_datetime(t)), n, minutes))
    }

    /// "tommorning", "tomevening", "morgenavond": tomorrow and a part of
    /// the day in one word.
    fn joined_word(&self, i: usize) -> Option<Day> {
        let t = self.text(i);
        self.l.tomorrow.iter().filter_map(|w| t.strip_prefix(w)).find_map(|rest| {
            let (_, h) = self.l.parts.iter().find(|(p, _)| *p == rest)?;
            // (Todoist has "morgenavond" at 22:00 and "morgen avond" at
            // 19:00.)
            let h = if t == "morgenavond" { 22 } else { *h };
            Some((plus(self.c.today(), 1), Time::new(h, 0, 0, 0).ok(), i + 1))
        })
    }

    fn ahead(&self, n: i32, u: Unit, end: usize) -> Option<(At, usize, Option<i64>)> {
        if matches!(u, Unit::Minute | Unit::Hour) {
            let minutes = n.checked_mul(if u == Unit::Hour { 60 } else { 1 })?;
            let t = self.c.now.checked_add(minutes.minutes()).ok()?;
            return Some((At::Local(t.date().at(t.hour(), t.minute(), 0, 0)), end, None));
        }
        let d = shift(self.c.today(), n, u)?;
        if let Some((t, end)) = self.time(end) {
            return Some((At::Local(d.to_datetime(t)), end, None));
        }
        Some((At::Day(d), end, None))
    }

    /// "21:00", "from 21:00 to 22:00", "9:30-10:00".
    fn time_or_range(&self, i: usize) -> Option<(Time, usize, Option<i64>)> {
        let long = |a: Time, b: Time| {
            let of = |t: Time| t.hour() as i64 * 60 + t.minute() as i64;
            let n = of(b) - of(a);
            if n > 0 { n } else { n + 24 * 60 }
        };
        if let Some((a, b)) = self.text(i).split_once(['-', '–']) {
            let both = [Word { text: a.into(), span: 0..0 }, Word { text: b.into(), span: 0..0 }];
            let r = Reader { w: &both, ..*self };
            if a.contains(':')
                && let (Some((a, 1)), Some((b, 2))) = (r.time(0), r.time(1))
            {
                return Some((a, i + 1, Some(long(a, b))));
            }
        }
        if let Some((a, n)) = self.phrase(i, self.l.from).and_then(|n| self.time(n))
            && let Some((b, end)) = self.phrase(n, self.l.to).and_then(|n| self.time(n))
        {
            return Some((a, end, Some(long(a, b))));
        }
        self.time(i).map(|(t, n)| (t, n, None))
    }

    fn repeat(&self, i: usize) -> Option<(Repeat, usize)> {
        let l = self.l;
        // "every!" and "ev!".
        let bang = self.text(i).strip_suffix('!').filter(|t| l.every.contains(t)).is_some();
        let (at, other) = if bang {
            (i + 1, false)
        } else if let Some(n) = self.phrase(i, l.every) {
            (n, false)
        } else if let Some(n) = self.phrase(i, l.every_other) {
            // ("om de 3 dagen" is every 3 days.)
            (n, self.amount(n).is_none())
        } else if let Some((u, n)) = self.table(i, l.adverbs) {
            return Some(self.tail(Rule::Every(1, u), false, None, n));
        } else if let Some(n) = self.phrase(i, l.after).filter(|_| l.code == "en")
            && let Some((n, u, end)) = self.amount(n)
            && self.text(i + 1).parse::<i32>().is_ok()
        {
            // "after 10 days" is "every! 10 days".
            return Some(self.tail(Rule::Every(n, u), true, None, end));
        } else {
            return None;
        };
        let bang = bang || self.text(at) == "!";
        let at = if self.text(at) == "!" { at + 1 } else { at };
        let (at, other) = match self.phrase(at, l.other) {
            Some(n) => (n, true),
            None => (at, other),
        };
        let (rule, time, end) = self.rule(at, other)?;
        Some(self.tail(rule, bang, time, end))
    }

    fn rule(&self, at: usize, other: bool) -> Option<(Rule, Option<Time>, usize)> {
        let l = self.l;
        let times = if other { 2 } else { 1 };
        // "every 2 weeks" and "every 3 workday", before a list of days.
        if !other && let Some((n, u, end)) = self.amount(at).filter(|(n, u, _)| *n > 0 && (self.number(at).is_some() || *u != Unit::Minute)) {
            // "every 2 weeks monday": a day of that week, as "every other
            // monday" is.
            if u == Unit::Week
                && let Some((days, end)) = self.list(self.phrase(end, l.on).unwrap_or(end), |i| self.weekday(i))
            {
                return Some((Rule::Weekdays(days, n), None, end));
            }
            return Some((Rule::Every(n, u), None, end));
        }
        if let Some((u, end)) = self.unit(at) {
            return Some((Rule::Every(times, u), None, end));
        }
        if let Some((t, end)) = self.every_part(at) {
            return Some((Rule::Every(times, Unit::Day), Some(t), end));
        }
        if let Some(end) = self.phrase(at, l.weekend) {
            return Some((Rule::Weekdays(vec![6, 7], times), None, end));
        }
        // Lists. The kinds aren't mixed, as in Todoist.
        if let Some((days, end)) = self.list(at, |i| self.weekday(i)) {
            return Some((Rule::Weekdays(days, times), None, end));
        }
        let nth = |i: usize| {
            let ((n, what), end) = self.nth_what(i)?;
            let month = self.month(self.phrase(end, l.of).unwrap_or(end));
            Some(((n, what, month.map(|m| m.0)), month.map_or(end, |m| m.1)))
        };
        if let Some((list, end)) = self.list(at, nth) {
            return Some((Rule::Nth(list), None, end));
        }
        let of_year = |i: usize| {
            if let Some((d, n)) = self.day_number(i)
                && let Some((m, n)) = self.month(self.phrase(n, l.of).unwrap_or(n))
            {
                return Some(((m, d), n));
            }
            let (m, n) = self.month(i)?;
            let (d, n) = self.day_number(n)?;
            Some(((m, d), n))
        };
        if let Some((list, end)) = self.list(at, of_year) {
            return Some((Rule::Dates(list), None, end));
        }
        if let Some((_, m, d, end)) = l.feasts.iter().filter_map(|(p, m, d)| self.one(at, p).map(|n| (p, *m, *d, n))).max_by_key(|f| f.3) {
            return Some((Rule::Dates(vec![(m, d)]), None, end));
        }
        // "every last day", "every 15th day", "every 28th".
        if let Some(n) = self.phrase(at, l.last)
            && let Some((Unit::Day, end)) = self.unit(n)
        {
            return Some((Rule::Days(vec![-1]), None, self.phrase(end, l.of_month).unwrap_or(end)));
        }
        if let Some((list, end)) = self.list(at, |i| self.day_number(i)) {
            let end = match self.unit(end) {
                Some((Unit::Day, n)) => n,
                _ => end,
            };
            return Some((Rule::Days(list), None, end));
        }
        None
    }

    /// One or more of the same kind, with commas or "and" between.
    fn list<T>(&self, at: usize, one: impl Fn(usize) -> Option<(T, usize)>) -> Option<(Vec<T>, usize)> {
        let (first, mut end) = one(at)?;
        let mut all = vec![first];
        loop {
            let mut next = end;
            if self.text(next) == "," {
                next += 1;
            }
            next = self.phrase(next, self.l.and).unwrap_or(next);
            if next == end {
                return Some((all, end));
            }
            match one(next) {
                Some((v, n)) => {
                    all.push(v);
                    end = n;
                }
                None => return Some((all, end)),
            }
        }
    }

    /// What may follow a repeat, in any order: a time, a start, an end.
    fn tail(&self, rule: Rule, from_completion: bool, time: Option<Time>, mut end: usize) -> (Repeat, usize) {
        let l = self.l;
        let mut r = Repeat { rule, from_completion, time, start: None, end: None };
        loop {
            if let Some((t, n)) = self.time(end).or_else(|| self.part_of_day(end)).filter(|_| r.time.is_none()) {
                (r.time, end) = (Some(t), n);
            } else if let Some((d, t, n)) = self.phrase(end, l.start).and_then(|n| self.day_or_month(n)).filter(|_| r.start.is_none()) {
                (r.start, end) = (Some(d), n);
                r.time = r.time.or(t);
            } else if let Some((t, n)) = self.phrase(end, l.start).and_then(|n| self.time(n)).filter(|_| r.time.is_none()) {
                (r.time, end) = (Some(t), n);
            } else if let Some((d, n)) = self.phrase(end, l.until).and_then(|n| self.day_or_month(n).map(|d| (d.0, d.2)).or_else(|| self.span_after(n))).filter(|_| r.end.is_none()) {
                (r.end, end) = (Some(d), n);
            } else if let Some((n, u, next)) = self.phrase(end, l.during).and_then(|n| self.amount(n)).filter(|(_, u, _)| r.end.is_none() && !matches!(u, Unit::Minute | Unit::Hour)) {
                r.end = shift(r.start.unwrap_or(self.c.today()), n, u).map(|d| plus(d, -1));
                end = next;
            } else {
                return (r, end);
            }
        }
    }

    /// "ending in 6 months".
    fn span_after(&self, i: usize) -> Option<(Date, usize)> {
        let at = self.phrase(i, self.l.within).unwrap_or(i);
        let (n, u, end) = self.amount(at).filter(|(_, u, _)| !matches!(u, Unit::Minute | Unit::Hour))?;
        Some((shift(self.c.today(), n, u)?, end))
    }

    /// A day, or a month by itself for its first.
    fn day_or_month(&self, i: usize) -> Option<Day> {
        self.day(i).or_else(|| {
            let (m, n) = self.month(i)?;
            Some((coming(self.c.today(), m, 1)?, None, n))
        })
    }
}

fn shift(d: Date, n: i32, u: Unit) -> Option<Date> {
    match u {
        Unit::Minute | Unit::Hour => None,
        Unit::Day => d.checked_add(n.days()).ok(),
        Unit::Workday => {
            let mut d = d;
            for _ in 0..n.unsigned_abs().min(4000) {
                d = plus(d, n.signum());
                while weekday(d) > 5 {
                    d = plus(d, n.signum());
                }
            }
            Some(d)
        }
        Unit::Week => d.checked_add(n.weeks()).ok(),
        Unit::Month => d.checked_add(n.months()).ok(),
        Unit::Quarter => d.checked_add((n * 3).months()).ok(),
        Unit::Year => d.checked_add(n.years()).ok(),
    }
}

/// "30m", "2h30m", "1h15", "90min" as minutes.
pub fn minutes(t: &str) -> Option<i32> {
    let (mut total, mut digits, mut hours) = (0i32, String::new(), false);
    let mut rest = t;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() && digits.len() < 5 {
            digits.push(c);
            rest = &rest[1..];
        } else {
            let n: i32 = digits.parse().ok()?;
            digits.clear();
            if let Some(r) = rest.strip_prefix('h').filter(|_| !hours) {
                (total, hours, rest) = (n.checked_mul(60)?, true, r);
            } else if matches!(rest, "m" | "min" | "mins") {
                return total.checked_add(n);
            } else {
                return None;
            }
        }
    }
    if digits.is_empty() {
        hours.then_some(total)
    } else if hours && digits.len() == 2 {
        total.checked_add(digits.parse().ok()?)
    } else {
        None
    }
}

fn readers(c: &Context) -> impl Iterator<Item = &'static Language> {
    let named = |code: &str| LANGUAGES.iter().find(|l| l.code == code);
    let own = named(&c.lang);
    let desk = named(c.desk).filter(|l| Some(l.code) != own.map(|o| o.code));
    let english = named("en").filter(|_| c.lang != "en" && c.desk != "en");
    own.into_iter().chain(desk).chain(english)
}

/// The words of a repeat as Todoist takes them. It reads fewer than
/// Tickbox does and refuses the rest, so those get others that say the
/// same: "elke avond" goes as "elke dag om 19:00".
fn taken(text: &str, r: &Reader, i: usize, end: usize) -> String {
    let l = r.l;
    let from = |k: usize| if k < end { &text[r.w[k].span.start..r.w[end - 1].span.end] } else { "" };
    let (day, at) = match l.code {
        "nl" => ("elke dag", "om"),
        "de" => ("jeden Tag", "um"),
        "es" => ("cada día", "a las"),
        _ => return from(i).to_owned(),
    };
    let clock = |t: Time| format!("{at} {:02}:{:02}", t.hour(), t.minute());
    if let Some(n) = r.phrase(i, l.every_other).filter(|n| r.amount(*n).is_some()) {
        return format!("elke {}", from(n));
    }
    if let Some(n) = r.phrase(i, l.every)
        && let Some((t, after)) = r.every_part(n)
    {
        let refused = match l.code {
            "nl" => true,
            "de" => r.text(n) == "vormittag",
            _ => r.text(i) != "cada",
        };
        return if refused { format!("{day} {} {}", clock(t), from(after)).trim_end().to_owned() } else { from(i).to_owned() };
    }
    for k in i + 1..end {
        let Some((t, after)) = r.part_of_day(k).filter(|(_, n)| *n <= end) else { continue };
        let (before, joined) = (r.w[k - 1].span.end, r.w[k - 1].span.end == r.w[k].span.start);
        let fine = match l.code {
            "nl" => joined || r.text(k) == "'s",
            "de" => matches!(r.text(k), "abends" | "morgens"),
            _ => false,
        };
        if !fine {
            return format!("{} {} {}", &text[r.w[i].span.start..before], clock(t), from(after)).trim_end().to_owned();
        }
    }
    from(i).to_owned()
}

fn at(text: &str, w: &[Word], i: usize, l: &'static Language, c: &Context, strict: bool) -> Option<Found> {
    let r = Reader { w, l, c, strict };
    let found = |what: What, end: usize, minutes: Option<i64>| Found { span: w[i].span.start..w[end - 1].span.end, what, minutes };
    if let Some(n) = r.phrase(i, l.never) {
        return Some(found(What::Never, n, None));
    }
    if let Some((repeat, end)) = r.repeat(i) {
        return Some(found(What::Repeat(taken(text, &r, i, end), l.code, repeat), end, None));
    }
    // The time may come first: "at 9 every day".
    if let Some((t, n)) = r.time(i)
        && let Some((mut repeat, end)) = r.repeat(n)
        && repeat.time.is_none()
    {
        repeat.time = Some(t);
        let words = &text[w[i].span.start..w[end - 1].span.end];
        return Some(found(What::Repeat(words.to_owned(), l.code, repeat), end, None));
    }
    let (when, end, minutes) = r.once(i)?;
    Some(found(What::Once(when), end, minutes))
}

/// A field that holds a date and nothing else. None when it can't be
/// read, or when words are left over.
pub fn read(text: &str, c: &Context) -> Option<Found> {
    let w = words(text);
    if w.is_empty() {
        return None;
    }
    readers(c).filter_map(|l| at(text, &w, 0, l, c, false)).find(|f| f.span.end == w.last().unwrap().span.end)
}

/// The first date in a task's name, the longest that begins there.
/// `skip` are places the person has said are ordinary words.
pub fn find(text: &str, c: &Context, skip: &[Range<usize>]) -> Option<Found> {
    let w = words(text);
    (0..w.len()).find_map(|i| readers(c).filter_map(|l| at(text, &w, i, l, c, true)).max_by_key(|f| f.span.end).filter(|f| !skip.iter().any(|s| s.start < f.span.end && f.span.start < s.end)))
}

/// "for 1h15m", "for 25 minutes", "voor 2u": how long a task takes, up to a
/// day.
pub fn find_duration(text: &str, c: &Context, skip: &[Range<usize>]) -> Option<(Range<usize>, i64)> {
    let w = words(text);
    (0..w.len()).find_map(|i| {
        readers(c).find_map(|l| {
            let r = Reader { w: &w, l, c, strict: true };
            let (minutes, end) = r.phrase(i, l.during).and_then(|n| r.length(n))?;
            let span = w[i].span.start..w[end - 1].span.end;
            ((1..=24 * 60).contains(&minutes) && !skip.iter().any(|s| s.start < span.end && span.start < s.end)).then_some((span, minutes))
        })
    })
}

impl Repeat {
    /// Its first day after `d`. None for one by the hour, and where the
    /// next can't be told for sure.
    pub fn next(&self, d: Date) -> Option<Date> {
        let next = match &self.rule {
            Rule::Every(_, Unit::Minute | Unit::Hour) => None,
            Rule::Every(n, u) => shift(d, *n, *u),
            Rule::Weekdays(days, 1) => (1..=7).map(|n| plus(d, n)).find(|x| days.contains(&weekday(*x))),
            Rule::Weekdays(..) => None,
            Rule::Days(days) => (1..=62).map(|n| plus(d, n)).find(|x| days.iter().any(|n| x.day() == if *n < 0 { x.days_in_month() } else { (*n).min(x.days_in_month()) })),
            Rule::Dates(dates) => dates.iter().filter_map(|(m, day)| coming(plus(d, 1), *m, *day)).min(),
            Rule::Nth(list) => (0..=13)
                .filter_map(|n| d.first_of_month().checked_add(n.months()).ok())
                .flat_map(|m| list.iter().filter(move |(_, _, only)| only.is_none_or(|o| o == m.month())).filter_map(move |(n, what, _)| nth(m.year(), m.month(), *n, *what)))
                .filter(|x| *x > d)
                .min(),
        }?;
        self.end.is_none_or(|e| next <= e).then_some(next)
    }

    /// The day it begins on when `d` is set: `d` itself when the repeat can
    /// fall on it, else the next day it falls on.
    pub fn first(&self, d: Date) -> Option<Date> {
        let from = |rule: Rule| Repeat { rule, ..self.clone() }.next(plus(d, -1));
        match &self.rule {
            // (Every 3 workdays begin on a workday.)
            Rule::Every(_, Unit::Workday) => from(Rule::Every(1, Unit::Workday)),
            // (Every 3 days begin on any day, and are counted from there.)
            Rule::Every(..) => self.end.is_none_or(|e| d <= e).then_some(d),
            // (Every other Monday begins on the first one.)
            Rule::Weekdays(days, _) => from(Rule::Weekdays(days.clone(), 1)),
            _ => self.next(plus(d, -1)),
        }
    }

    /// Its first day after today, counted on from `d`, the day it has.
    fn after(&self, d: Date, today: Date) -> Option<Date> {
        let step = match &self.rule {
            // (Each month counts from `d`: after a short one the 31st is the
            // 31st again.)
            Rule::Every(n, u @ (Unit::Month | Unit::Quarter | Unit::Year)) => Some((*n, *u)),
            // (Every other Monday can be told from a Monday.)
            Rule::Weekdays(days, n) if *n > 1 && days[..] == [weekday(d)] => Some((*n, Unit::Week)),
            _ => None,
        };
        let mut at = d;
        // (Fifty years, for one that comes every day.)
        for k in 1..=20_000 {
            let next = match step {
                Some((n, u)) => shift(d, n.checked_mul(k)?, u).filter(|x| self.end.is_none_or(|e| *x <= e)),
                None => self.next(at),
            };
            let next = next.filter(|x| *x > at)?;
            if next > today {
                return Some(next);
            }
            at = next;
        }
        None
    }
}

/// Where a task goes when it is postponed: tomorrow, and one that repeats
/// to its next day after today. An overdue one whose next day can't be told
/// here goes to tomorrow too, and another stays where it is (None).
pub fn postponed(due: &Due, now: &Zoned) -> Option<At> {
    let tz: &TimeZone = now.time_zone();
    let at = due.at.as_ref()?;
    let (day, today) = (at.day(tz), now.date());
    let c = Context { now: now.clone(), lang: due.lang.clone(), desk: "en", next_week: 1, weekend: 6, week_start: 1, month_first: false };
    let next = match read(&due.string, &c).filter(|_| due.recurring).map(|f| f.what) {
        // ("every!" counts from the day it is completed, so from today.)
        Some(What::Repeat(_, _, r)) => r.after(if r.from_completion { day.max(today) } else { day }, today),
        _ => None,
    };
    next.or_else(|| (!due.recurring || day < today).then(|| plus(today, 1))).map(|d| at.on(d, tz))
}

/// How a language says a repeat, for one put together from menus.
struct Says {
    code: &'static str,
    every: &'static str,
    /// "every" before one day, week, month, quarter, year and workday,
    /// with its noun.
    one: [&'static str; 6],
    /// The nouns after a number: hours, days, weeks, months, quarters,
    /// years, workdays, minutes.
    many: [&'static str; 8],
    number: &'static str,
    other: &'static str,
    last_day: &'static str,
    /// "of" between a day and a month, with its spaces.
    of: &'static str,
    at: &'static str,
    start: &'static str,
    until: &'static str,
    until_day: &'static str,
}

static SAYS: [Says; 4] = [
    Says {
        code: "en",
        every: "every",
        one: ["every day", "every week", "every month", "every quarter", "every year", "every weekday"],
        many: ["hours", "days", "weeks", "months", "quarters", "years", "workdays", "minutes"],
        number: "every",
        other: "every other",
        last_day: "every last day",
        of: " ",
        at: "at",
        start: "starting",
        until: "until",
        until_day: "",
    },
    Says {
        code: "nl",
        every: "elke",
        one: ["elke dag", "elke week", "elke maand", "elk kwartaal", "elk jaar", "elke werkdag"],
        many: ["uur", "dagen", "weken", "maanden", "kwartalen", "jaar", "werkdagen", "minuten"],
        number: "elke",
        other: "elke andere",
        last_day: "elke laatste dag",
        of: " ",
        at: "om",
        start: "vanaf",
        until: "tot",
        until_day: "",
    },
    Says {
        code: "de",
        every: "jeden",
        one: ["jeden Tag", "jede Woche", "jeden Monat", "jedes Quartal", "jedes Jahr", "jeden Werktag"],
        many: ["Stunden", "Tage", "Wochen", "Monate", "Quartale", "Jahre", "Werktage", "Minuten"],
        number: "alle",
        other: "jeden zweiten",
        last_day: "jeden letzten Tag",
        of: " ",
        at: "um",
        start: "ab",
        until: "bis",
        until_day: "",
    },
    Says {
        code: "es",
        every: "cada",
        one: ["cada día", "cada semana", "cada mes", "cada trimestre", "cada año", "cada día laborable"],
        many: ["horas", "días", "semanas", "meses", "trimestres", "años", "días laborables", "minutos"],
        number: "cada",
        other: "cada otro",
        last_day: "cada último día",
        of: " de ",
        at: "a las",
        start: "desde",
        until: "hasta",
        until_day: "el ",
    },
];

impl Repeat {
    /// The repeat in words Todoist reads, in `lang` where this app can say
    /// it there, else in English. None when neither reads back as the
    /// same.
    pub fn words(&self, lang: &str, c: &Context) -> Option<(String, &'static str)> {
        let code = lang.get(..2).unwrap_or("en");
        let own = SAYS.iter().find(|s| s.code == code);
        own.into_iter().chain([&SAYS[0]]).find_map(|s| {
            let words = self.said(s)?;
            let c = Context { lang: s.code.into(), ..c.clone() };
            let back = read(&words, &c)?;
            let same = back.span == (0..words.len()) && matches!(&back.what, What::Repeat(_, l, r) if r == self && *l == s.code);
            same.then_some((words, s.code))
        })
    }

    fn said(&self, s: &Says) -> Option<String> {
        let l = LANGUAGES.iter().find(|l| l.code == s.code)?;
        let day_of = |n: i8| match s.code {
            "en" => format!(
                "{n}{}",
                match n {
                    1 | 21 | 31 => "st",
                    2 | 22 => "nd",
                    3 | 23 => "rd",
                    _ => "th",
                }
            ),
            "nl" => format!("{n}e"),
            "de" => format!("{n}."),
            _ => n.to_string(),
        };
        let date = |m: i8, d: i8| format!("{d}{}{}{}", if s.code == "de" { "." } else { "" }, s.of, l.months[m as usize - 1][0]);
        let mut words = match &self.rule {
            Rule::Every(1, u) => {
                let i = match u {
                    Unit::Day => 0,
                    Unit::Week => 1,
                    Unit::Month => 2,
                    Unit::Quarter => 3,
                    Unit::Year => 4,
                    Unit::Workday => 5,
                    Unit::Hour => return Some(format!("{} 1 {}", s.number, l.units.iter().find(|x| x.1 == Unit::Hour)?.0)),
                    Unit::Minute => return None,
                };
                s.one[i].to_owned()
            }
            Rule::Every(n, u) => {
                let i = match u {
                    Unit::Hour => 0,
                    Unit::Day => 1,
                    Unit::Week => 2,
                    Unit::Month => 3,
                    Unit::Quarter => 4,
                    Unit::Year => 5,
                    Unit::Workday => 6,
                    Unit::Minute => 7,
                };
                format!("{} {n} {}", s.number, s.many[i])
            }
            Rule::Weekdays(days, n) => {
                let names: Vec<&str> = days.iter().filter_map(|d| Some(l.weekdays.get(*d as usize - 1)?[0])).collect();
                match n {
                    1 => format!("{} {}", s.every, names.join(", ")),
                    2 => format!("{} {}", s.other, names.join(", ")),
                    n => format!("{} {n} {} {}", s.number, s.many[2], names.join(", ")),
                }
            }
            Rule::Days(days) if days == &[-1] => s.last_day.to_owned(),
            Rule::Days(days) => format!("{} {}", s.every, days.iter().map(|d| day_of(*d)).collect::<Vec<_>>().join(", ")),
            Rule::Dates(dates) => format!("{} {}", s.every, dates.iter().map(|(m, d)| date(*m, *d)).collect::<Vec<_>>().join(", ")),
            Rule::Nth(_) => return None,
        };
        if self.from_completion {
            let end = words.find(' ')?;
            words.insert(end, '!');
        }
        if let Some(t) = self.time {
            words.push_str(&format!(" {} {:02}:{:02}", s.at, t.hour(), t.minute()));
        }
        if let Some(d) = self.start {
            words.push_str(&format!(" {} {} {}", s.start, date(d.month(), d.day()), d.year()));
        }
        if let Some(d) = self.end {
            words.push_str(&format!(" {} {}{} {}", s.until, s.until_day, date(d.month(), d.day()), d.year()));
        }
        Some(words)
    }
}
