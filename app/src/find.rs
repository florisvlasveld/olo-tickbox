//! Quick Find: a field over the window that finds a task, a place or a
//! command by a few letters. Before anything is typed it has what was looked
//! at last, and the keys. Todoist's app has it on the same keys.

use std::sync::Arc;

use olo_kit::{Cx, Menu, menu::MenuItem};
use tickbox_core::{
    Book, World,
    places::{self, Named, Place},
    when::fold,
};

use crate::{
    hub::hub,
    markdown,
    marks::{Mark, project_of},
    panel::{self, Item, Sign},
    pick, say,
    win::{Main, Msg, letter_of, place_name, place_of, place_word},
    words::w,
};

/// How many it shows of what was looked at last, and how many it keeps:
/// what is open now is one of them, and some may be gone.
const RECENT: usize = 5;
const KEPT: usize = 12;
/// How many of each it shows for what is typed. All Results has the rest.
const PLACES: usize = 6;
const COMMANDS: usize = 6;
const TASKS: usize = 8;
const COMMENTS: usize = 3;
/// Where the words that were looked at last are kept with the account.
const KEY: &str = "recent";

/// The places with a letter of their own come first.
const VIEWS: [Place; 9] = [Place::Inbox, Place::Today, Place::Upcoming, Place::Labels, Place::Completed, Place::Mine, Place::Activity, Place::Notices, Place::Archived];

/// These are about a text, a window or the menu bar.
const NOT_HERE: [&str; 8] = ["cut", "copy", "paste", "select-all", "quick-find", "close", olo_kit::app_menu::ABOUT, olo_kit::app_menu::SHORTCUTS];

/// Something with a name, and that name as it is compared.
struct Known {
    name: String,
    item: Item,
}

impl Known {
    fn new(item: Item) -> Known {
        Known { name: fold(item.name.trim_end_matches(['…', ' '])), item }
    }
}

struct All {
    book: Arc<Book>,
    now: jiff::Zoned,
    recent: Vec<Item>,
    views: Vec<Known>,
    projects: Vec<Known>,
    sections: Vec<Known>,
    labels: Vec<Known>,
    filters: Vec<Known>,
    commands: Vec<Known>,
}

/// Opens it with `typed` in its field. `#`, `@` and `/` find projects,
/// labels and sections alone.
pub fn open(v: &mut Main, typed: &str, cx: &mut Cx<Main>) -> bool {
    if v.alone || v.account.is_none() {
        return false;
    }
    let all = All::of(v);
    let to = cx.messenger();
    panel::find(
        &mut v.picker,
        w("Quick Find"),
        w("Find a task, a project or a command"),
        typed.to_owned(),
        cx,
        move |typed| all.rows(typed),
        move |command, _| _ = to.send(Msg::Found(command.to_owned())),
    );
    true
}

/// A place or a task was looked at: `word` is one of `place_word`'s, or
/// `task:` and its ID.
pub fn seen(v: &mut Main, word: String) {
    if v.alone || v.account.is_none() || word.starts_with("search:") || v.recent.first() == Some(&word) {
        return;
    }
    v.recent = joined(std::iter::once(word).chain(v.recent.drain(..)), None);
    v.recent_new = true;
}

/// What this window saw, and behind that what was `written` down before.
fn joined(seen: impl Iterator<Item = String>, written: Option<&str>) -> Vec<String> {
    let before: Vec<String> = written.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for word in seen.chain(before) {
        if out.len() < KEPT && !out.contains(&word) {
            out.push(word);
        }
    }
    out
}

/// Writes them down, when the window is left. (With what is there by then:
/// something may be looked at before the tasks have been read.)
pub fn keep(v: &mut Main) {
    if std::mem::take(&mut v.recent_new) {
        let seen = v.recent.clone();
        hub().with(move |s| s.set_meta(KEY, &serde_json::to_string(&joined(seen.into_iter(), s.meta(KEY)?.as_deref())).unwrap_or_default()), |_| ());
    }
}

fn task_item(world: &World, t: &tickbox_core::model::Task) -> Item {
    let more = project_of(world, &t.project).map(|p| p.0).unwrap_or_default();
    Item { more, ..Item::new(format!("open:{}", t.id), markdown::plain(t.name()), Sign::Task(t.p())) }
}

fn heading(name: impl Into<String>) -> Item {
    Item { heading: true, ..Item::new("", name, Sign::None) }
}

/// How well a name fits, 0 the best: it is what is typed, or begins with
/// it, or has words that begin so, or has the letters somewhere.
fn fits(name: &str, whole: &str, words: &[&str]) -> Option<u8> {
    let starts = |w: &&str| name.split(|c: char| !c.is_alphanumeric()).any(|n| n.starts_with(w));
    match () {
        _ if name == whole => Some(0),
        _ if name.starts_with(whole) => Some(1),
        _ if words.iter().all(starts) => Some(2),
        _ => words.iter().all(|w| name.contains(w)).then_some(3),
    }
}

/// Those that fit, the best first, and how well that one does.
fn best<'a>(known: impl IntoIterator<Item = &'a Known>, typed: &str, most: usize) -> (u8, Vec<Item>) {
    let whole = fold(typed.trim());
    let words: Vec<&str> = whole.split_whitespace().collect();
    let mut found: Vec<(u8, &Known)> = known.into_iter().filter_map(|k| Some((fits(&k.name, &whole, &words)?, k))).collect();
    found.sort_by_key(|f| f.0);
    (found.first().map_or(u8::MAX, |f| f.0), found.into_iter().take(most).map(|f| f.1.item.clone()).collect())
}

/// The sign of a command that Tickbox has a drawing for.
fn sign(command: &str) -> Sign {
    Sign::Mark(match command.split(':').next().unwrap_or(command) {
        c if c == "new" || c.starts_with("new-") || matches!(c, "quick-add" | "subtask") => Mark::Plus,
        "date" | "day" | "postpone" => Mark::Date,
        "deadline" => Mark::Deadline,
        "priority" => Mark::Flag,
        "reminders" => Mark::Bell,
        "location" => Mark::Pin,
        "comment" | "project-comments" => Mark::Comments,
        "copy-link" | "open-link" => Mark::Link,
        "share" | "assign" => Mark::People,
        "search" => Mark::Loupe,
        _ => return Sign::Blank,
    })
}

/// A command by this name, with its keys: the single one that Todoist has
/// too, else `keys`.
fn command(command: &str, name: String, keys: Option<String>, checked: bool) -> Known {
    let more = letter_of(command).or(keys).unwrap_or_default();
    Known::new(Item { more, ..Item::new(command, name, if checked { Sign::Checked } else { sign(command) }) })
}

/// What the menus have and can be done now.
fn commands(menu: &Menu, inside: Option<&str>, out: &mut Vec<Known>) {
    for item in &menu.items {
        match item {
            MenuItem::Submenu(m) => {
                let from = out.len();
                commands(m, Some(&m.title), out);
                // (Return takes the first row. It asks which day or priority,
                // and doesn't set the first one there is.)
                let (asks, name) = match out.get(from).map(|k| k.item.key.as_str()) {
                    Some(k) if k.starts_with("day:") => ("date", w("Date…")),
                    Some(k) if k.starts_with("priority:") => ("priority", w("Priority…")),
                    _ => continue,
                };
                out.retain(|k| k.item.key != asks);
                out.insert(from, command(asks, name.to_string(), None, false));
            }
            MenuItem::Action(a) => {
                let c = a.command.as_str();
                if !a.enabled || a.informational || c.starts_with("place:") || NOT_HERE.contains(&c) {
                    continue;
                }
                // (Priority 1 says already what it is.)
                let name = match inside.filter(|m| !a.label.starts_with(m)) {
                    Some(m) => format!("{m} ▸ {}", a.label),
                    None => a.label.to_string(),
                };
                out.push(command(c, name, a.keys.as_ref().map(|k| k.to_string()), a.checked));
            }
            MenuItem::Separator => {}
        }
    }
}

impl All {
    fn of(v: &Main) -> All {
        let world = v.shown();
        let mut bar = v.menus();
        olo_kit::menu::resolve(&mut bar, false);
        let keys = |command: &str| letter_of(command).or_else(|| bar.iter().find_map(|m| m.find_action(command)?.keys.as_ref().map(|k| k.to_string()))).unwrap_or_default();

        let views = VIEWS.iter().filter(|p| !matches!(p, Place::Mine) || world.shares()).map(|p| {
            let command = format!("place:{}", place_word(p));
            Known::new(Item { more: keys(&command), ..Item::new(command, place_name(v, p).to_string(), crate::view::place_sign(p)) })
        });

        let (mut projects, mut sections) = (Vec::new(), Vec::new());
        for i in pick::places(world, true, &|_| true).into_iter().filter(|i| !i.heading) {
            match i.key.split_once(':') {
                Some(("section", id)) => sections.push(Known::new(Item { key: format!("section-show:{id}"), depth: 0, sign: Sign::Blank, ..i })),
                // (The Inbox is one of the views.)
                Some((_, id)) if world.inbox().is_none_or(|x| **x != *id) => projects.push(Known::new(Item { key: format!("place:project:{id}"), depth: 0, ..i })),
                _ => {}
            }
        }

        let label = |name: &str, color: &str| Known::new(Item { more: w("Label").to_string(), ..Item::new(format!("place:label:{name}"), name, Sign::Label(color.to_owned())) });
        let labels = world.labels_in_order().iter().map(|l| label(&l.name, &l.color)).chain(world.shared_labels().iter().map(|l| label(l, "charcoal"))).collect();
        let teams = world.workspaces_in_order();
        let filters = std::iter::once(None).chain(teams.iter().map(|t| Some(&*t.id))).flat_map(|t| world.filters_in_order(t));
        let filters = filters.map(|f| Known::new(Item { more: w("Filter").to_string(), ..Item::new(format!("place:filter:{}", f.id), f.name.clone(), Sign::Funnel(f.color.clone())) }));

        let mut done = Vec::new();
        for m in &bar {
            commands(m, None, &mut done);
        }
        if !v.about().is_empty() && !v.read_only() {
            done.push(command("comment", w("Comment").to_string(), None, false));
        }
        // (As in Todoist, where Quick Add is the first of them.)
        done.sort_by_key(|k| match k.item.key.as_str() {
            "quick-add" => 0,
            "shortcuts" => 2,
            _ => 1,
        });

        let mut all = All { book: v.book.clone(), now: v.now.clone(), recent: Vec::new(), views: views.collect(), projects, sections, labels, filters: filters.collect(), commands: done };
        let (here, open) = (place_word(&v.place), v.card.as_ref().and_then(|c| c.task()));
        all.recent = joined(v.recent.iter().cloned(), v.book.setting(KEY)).iter().filter(|r| **r != here).filter_map(|r| all.again(r, open.map(|id| &**id))).take(RECENT).collect();
        all
    }

    /// What was looked at before, if it is still there. Not the task that is
    /// open now.
    fn again(&self, word: &str, open: Option<&str>) -> Option<Item> {
        let world = &self.book.shown;
        if let Some(id) = word.strip_prefix("task:") {
            let t = world.tasks.get(&self.book.now(id)).filter(|t| world.listed(t) && open != Some(&*t.id))?;
            return Some(task_item(world, t));
        }
        let word = match word.split_once(':') {
            Some((kind @ ("project" | "filter"), id)) => format!("{kind}:{}", self.book.now(id)),
            _ => word.to_owned(),
        };
        let key = format!("place:{}", place_word(&place_of(&word, world)?));
        let known = [&self.views, &self.projects, &self.labels, &self.filters].into_iter().flatten().find(|k| k.item.key == key)?;
        Some(known.item.clone())
    }

    fn rows(&self, typed: &str) -> Vec<Item> {
        let typed = typed.trim();
        let nothing = || heading(say!("Nothing found for “{}”.", typed));
        if typed.is_empty() {
            return self.first();
        }
        for (sign, name, known) in [('#', w("Projects"), &self.projects), ('@', w("Labels"), &self.labels), ('/', w("Sections"), &self.sections)] {
            if let Some(rest) = typed.strip_prefix(sign) {
                let found = best(known, rest, usize::MAX).1;
                return if found.is_empty() { vec![nothing()] } else { std::iter::once(heading(name.to_string())).chain(found).collect() };
            }
        }

        let world = &self.book.shown;
        let places = best([&self.views, &self.projects, &self.sections, &self.labels, &self.filters].into_iter().flatten(), typed, PLACES);
        let commands = best(&self.commands, typed, COMMANDS);
        // (Search's own order, but one that is named so comes before one that
        // has the words here and there, or in its description.)
        let mut tasks = places::sought(world, typed, &self.now);
        let whole = fold(typed);
        let words: Vec<&str> = whole.split_whitespace().collect();
        tasks.sort_by_cached_key(|t| fits(&fold(&markdown::plain(t.name())), &whole, &words).unwrap_or(u8::MAX));
        let on = |t: &Option<tickbox_core::Id>, p: &Option<tickbox_core::Id>| {
            t.as_ref().and_then(|t| world.tasks.get(t)).map(|t| markdown::plain(t.name())).or_else(|| project_of(world, p.as_ref()?).map(|p| p.0))
        };
        let comments = places::named(world, typed, true).into_iter().filter_map(|n| match n {
            Named::Comment(_, t, p, text) => {
                let command = t.as_ref().map(|t| format!("open:{t}")).or_else(|| p.as_ref().map(|p| format!("project-comments:{p}")))?;
                let said = markdown::plain(text.lines().find(|l| !l.trim().is_empty())?);
                Some(Item { more: on(&t, &p).unwrap_or_default(), ..Item::new(command, said, Sign::Mark(Mark::Comments)) })
            }
            _ => None,
        });

        let loupe = |command: &str, name: String, more: String| Item { more, ..Item::new(format!("{command}:{typed}"), name, Sign::Mark(Mark::Loupe)) };
        let mut shown: Vec<Item> = tasks.iter().take(TASKS).map(|t| task_item(world, t)).collect();
        // (Without a task that is still open it comes last.)
        let to = if shown.is_empty() { 5 } else { 2 };
        if !shown.is_empty() {
            shown.push(loupe("search", w("All Results").into(), if tasks.len() > TASKS { tasks.len().to_string() } else { String::new() }));
        }
        shown.push(loupe("search-completed", w("Search Completed Tasks").into(), String::new()));
        let comments: Vec<Item> = comments.take(COMMENTS).collect();
        if to == 5 && places.1.is_empty() && commands.1.is_empty() && comments.is_empty() {
            return std::iter::once(nothing()).chain(shown).collect();
        }
        // (Return takes the first row. So what is named as typed comes
        // first, and a place or a command with the letters in the middle of
        // a word comes after the tasks.)
        let mut groups = [(places.0, w("Go To"), places.1), (commands.0, w("Commands"), commands.1), (to, w("Tasks"), shown), (4, w("Comments"), comments)];
        groups.sort_by_key(|g| g.0);
        groups.into_iter().filter(|g| !g.2.is_empty()).flat_map(|(_, name, items)| std::iter::once(heading(name.to_string())).chain(items)).collect()
    }

    /// Before anything is typed: what was looked at last, the places, and
    /// the commands that have keys, to learn them.
    fn first(&self) -> Vec<Item> {
        let mut out = Vec::new();
        if !self.recent.is_empty() {
            out.push(heading(w("Recently Viewed").to_string()));
            out.extend(self.recent.iter().cloned());
        }
        out.push(heading(w("Go To").to_string()));
        out.extend(self.views.iter().map(|k| k.item.clone()));
        out.push(heading(w("Commands").to_string()));
        out.extend(self.commands.iter().filter(|k| !k.item.more.is_empty()).map(|k| k.item.clone()));
        out
    }
}
