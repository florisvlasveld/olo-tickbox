//! What happened: the activity Todoist keeps, asked for when its place is
//! open and not kept, and the notifications it has for this person.

use std::{sync::Arc, time::Duration};

use olo_kit::{
    Bounds, Cx, Element, Hsla, IntoElement as _, Menu, Painter, ParentElement as _, Pixels, SharedString, Styled as _, View as _, agent, canvas, div, metrics as m, point, px, style,
    widgets::{Button, MenuField, StringView},
};
use olo_theme::Palette;
use tickbox_core::{
    Id, World, edit,
    model::Notice,
    places::{Heading, Place},
    sync::Failure,
    web::{self, Event, Thing, Which},
};

use crate::{
    list::{self, Line, at_right},
    marks::{self, CHECK, CHECK_X, Mark, TEXT_X},
    say,
    sizes::sized,
    view::does,
    win::{After, Main, Msg},
    words::{self, count, w},
};

#[derive(Default)]
pub struct Log {
    pub which: Which,
    /// What to ask for when the place opens next: one task's.
    pub next: Option<Which>,
    events: Vec<Arc<Event>>,
    cursor: Option<String>,
    run: u32,
    busy: bool,
    slow: bool,
    ended: bool,
    trouble: Option<String>,
}

pub type Page = Result<(Vec<Event>, Option<String>), String>;

/// The kinds to choose from: their words, the thing and what happened.
fn kinds() -> [(SharedString, Option<Thing>, Option<&'static str>); 8] {
    [
        (w("Everything"), None, None),
        (w("Completed Tasks"), Some(Thing::Task), Some("completed")),
        (w("New Tasks"), Some(Thing::Task), Some("added")),
        (w("Changed Tasks"), Some(Thing::Task), Some("updated")),
        (w("Deleted Tasks"), Some(Thing::Task), Some("deleted")),
        (w("Comments"), Some(Thing::Comment), None),
        (w("Projects"), Some(Thing::Project), None),
        (w("Sections"), Some(Thing::Section), None),
    ]
}

/// Asks from the beginning.
pub fn start(v: &mut Main, which: Which, cx: &mut Cx<Main>) {
    let run = v.log.run + 1;
    v.log = Log { which, run, ..Log::default() };
    reach(v, cx);
    v.rework(cx);
}

/// The next page, when there may be one.
pub fn reach(v: &mut Main, cx: &mut Cx<Main>) {
    if v.log.busy || v.log.ended || v.account.is_none() || !v.shown().limits.activity {
        return;
    }
    v.log.run += 1;
    (v.log.busy, v.log.slow, v.log.trouble) = (true, false, None);
    let (run, which, cursor) = (v.log.run, v.log.which.clone(), v.log.cursor.clone());
    cx.after_do(Duration::from_millis(500), move |v: &mut Main, cx| {
        if v.log.busy && v.log.run == run {
            v.log.slow = true;
            v.rework(cx);
        }
    });
    cx.work(move || crate::hub::ask(|_, api| web::activity(api, &which, cursor.as_deref()).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), move |r| Msg::Log(run, r));
}

pub fn reached(v: &mut Main, run: u32, r: Page, cx: &mut Cx<Main>) {
    if run != v.log.run {
        return;
    }
    v.log.busy = false;
    match r {
        Ok((events, next)) => {
            v.log.events.extend(events.into_iter().map(Arc::new));
            v.log.ended = next.is_none();
            v.log.cursor = next;
        }
        Err(why) => v.log.trouble = Some(why),
    }
    v.rework(cx);
}

/// More is asked for as the end of the list comes near.
pub fn near_end(v: &mut Main, cx: &mut Cx<Main>) {
    if v.log.trouble.is_none() {
        reach(v, cx);
    }
}

pub fn lay_events(v: &Main, lines: &mut Vec<Line>) {
    let mut last = None;
    for e in &v.log.events {
        let day = e.at.to_zoned(v.now.time_zone().clone()).date();
        if last != Some(day) {
            last = Some(day);
            lines.push(Line::Heading { of: Heading::Day(day), said: words::day_heading(day, v.now.date()), n: 0, first: lines.is_empty(), folded: false, about: String::new() });
        }
        lines.push(Line::Event(e.clone()));
    }
    let limits = &v.shown().limits;
    if !limits.activity {
        lines.push(Line::Say { text: w("The activity log isn't in your plan.").into(), does: None });
    } else if let Some(t) = &v.log.trouble {
        lines.push(Line::Say { text: t.clone(), does: Some((w("Try Again").into(), "activity-again")) });
    } else if v.log.busy && v.log.slow {
        lines.push(Line::Say { text: w("Getting the activity…").into(), does: None });
    } else if v.log.ended && !v.log.events.is_empty() && limits.activity_days < 3650 {
        lines.push(Line::Say { text: count(limits.activity_days.max(0) as usize, "Your plan shows 1 day.", "Your plan shows {n} days."), does: None });
    }
}

/// What the place says with nothing in it.
pub fn empty(v: &Main) -> Option<SharedString> {
    (v.lines.is_empty() && !v.log.busy).then(|| w("Nothing in this period."))
}

/// The menus over the list: whose, where, and what kind.
pub fn bar(v: &Main, cx: &mut Cx<Main>) -> Element {
    let world = v.shown();
    let which = &v.log.which;
    let mut row = div().w_full().flex_shrink_0().px(px(CHECK_X)).pt(px(m::STACK)).flex().flex_row().flex_wrap().items_center().gap(px(m::SPACING));
    if let Some(t) = &which.task {
        let name = v.task(t).map(|t| crate::markdown::plain(t.name())).unwrap_or_else(|| w("a task").into());
        return row
            .child(div().flex_1().min_w_0().child(StringView::new(say!("Only “{}”", name)).cut(true)))
            .child(Button::new(w("Show All")).id("activity-all").small().on_click(does(cx, "activity-all")))
            .into_element();
    }
    let mut projects: Vec<(String, SharedString)> = vec![("activity-project:".into(), w("All Projects"))];
    projects.extend(crate::pick::places(world, false, &|_| true).into_iter().filter(|i| !i.heading).map(|i| (format!("activity-{}", i.key), i.name.into())));
    let at = which.project.as_ref().and_then(|p| projects.iter().position(|x| x.0 == format!("activity-project:{p}"))).unwrap_or(0);
    let (commands, names): (Vec<_>, Vec<_>) = projects.into_iter().unzip();
    row = row.child(MenuField::new("activity-project", names, at).name(w("Project")).width(170.0).on_change(cx.msg_with(move |i: &usize| Msg::Command(commands.get(*i).cloned().unwrap_or_default()))));
    if world.shares() {
        let mut people: Vec<(String, SharedString)> = vec![("activity-who:".into(), w("Everyone")), (format!("activity-who:{}", world.user.id), w("Me"))];
        let mut others: Vec<_> = world.people.values().filter(|p| p.id != world.user.id).collect();
        others.sort_by_key(|p| tickbox_core::when::fold(&p.name));
        people.extend(others.into_iter().map(|p| (format!("activity-who:{}", p.id), p.name.clone().into())));
        let at = which.who.as_ref().and_then(|p| people.iter().position(|x| x.0 == format!("activity-who:{p}"))).unwrap_or(0);
        let (commands, names): (Vec<_>, Vec<_>) = people.into_iter().unzip();
        row = row.child(MenuField::new("activity-who", names, at).name(w("Person")).width(150.0).on_change(cx.msg_with(move |i: &usize| Msg::Command(commands.get(*i).cloned().unwrap_or_default()))));
    }
    let all = kinds();
    let at = all.iter().position(|k| k.1 == which.thing && k.2.map(str::to_owned) == which.what).unwrap_or(0);
    let commands: Vec<String> = (0..all.len()).map(|i| format!("activity-kind:{i}")).collect();
    row.child(
        MenuField::new("activity-kind", all.into_iter().map(|k| k.0).collect(), at)
            .name(w("Kind"))
            .width(160.0)
            .on_change(cx.msg_with(move |i: &usize| Msg::Command(commands.get(*i).cloned().unwrap_or_default()))),
    )
    .into_element()
}

/// What happened to it, in a few words.
fn happened(world: &World, e: &Event, today: jiff::civil::Date) -> String {
    let someone = |p: &Option<Id>| p.as_ref().and_then(|p| world.person(p)).map(|p| p.name);
    let day = |d: &str| d.get(..10).and_then(|d| d.parse().ok()).map(|d| words::day(d, today)).unwrap_or_else(|| d.to_owned());
    match (e.thing, e.what.as_str()) {
        (Thing::Comment, "added") => w("Comment added").into(),
        (Thing::Comment, "deleted") => w("Comment deleted").into(),
        (Thing::Comment, _) => w("Comment changed").into(),
        (Thing::Task, "completed") => w("Completed").into(),
        (Thing::Task, "uncompleted") => w("Reopened").into(),
        (Thing::Task, "added") => w("Added").into(),
        (Thing::Project, "added") => w("Project added").into(),
        (Thing::Section, "added") => w("Section added").into(),
        (Thing::Project, "deleted") => w("Project deleted").into(),
        (Thing::Section, "deleted") => w("Section deleted").into(),
        (Thing::Project, "archived") => w("Project archived").into(),
        (Thing::Project, "unarchived") => w("Project unarchived").into(),
        (Thing::Section, "archived") => w("Section archived").into(),
        (Thing::Section, "unarchived") => w("Section unarchived").into(),
        (_, "shared") => w("Somebody was invited").into(),
        (_, "left") => w("Somebody left").into(),
        (_, "deleted") => w("Deleted").into(),
        _ => match (&e.before, &e.day, &e.given) {
            (Some(old), ..) => say!("Renamed from “{}”", crate::markdown::plain(old)),
            (_, Some(Some(d)), _) => say!("Date changed to {}", day(d)),
            (_, Some(None), _) => w("Date removed").into(),
            (.., Some(p)) => someone(p).map_or_else(|| w("Assigned to nobody").to_string(), |n| say!("Assigned to {}", n)),
            _ if e.described => w("Description changed").into(),
            _ => w("Changed").into(),
        },
    }
}

fn who(world: &World, id: &Option<Id>) -> Option<String> {
    let id = id.as_ref()?;
    Some(world.person(id).map_or_else(|| w("Someone").into(), |p| p.name))
}

/// A row of this place: a sign or a letter at the left, a first line and a
/// quiet second one.
struct Two<'a> {
    first: String,
    bold: bool,
    second: String,
    value: String,
    ink: Hsla,
    quiet: Hsla,
    p: &'a Palette,
}

fn two(g: &mut Painter, b: Bounds<Pixels>, end: Pixels, t: Two) {
    let x = b.left() + px(TEXT_X);
    let font = if t.bold { marks::bold() } else { marks::plain() };
    style::label_fit(g, x, b.top() + px(sized().first()), style::Align::Left, t.first.clone(), sized().plain(), font, t.ink, end - x);
    style::label_fit(g, x, b.top() + px(sized().second()), style::Align::Left, t.second, sized().detail(), marks::plain(), t.quiet, b.right() - px(CHECK_X) - x);
    g.agent(agent::Node { role: "ListItem", name: Some(t.first.into()), value: Some(t.value.into()), bounds: b, enabled: true, clickable: true, ..Default::default() });
    let _ = t.p;
}

pub fn paint_event(v: &Main, g: &mut Painter, b: Bounds<Pixels>, e: &Event, hover: bool, p: &Palette) {
    let world = v.shown();
    let ground = if hover { style::hovered_ground(p, p.document_background) } else { p.document_background };
    if hover {
        style::fill_rect(g, b, style::c(ground));
    }
    let quiet = style::secondary_text(p);
    let cy = b.top() + px(sized().first());
    let middle = point(b.left() + px(CHECK_X + CHECK / 2.0), cy);
    let left = middle.x - px(5.5);
    match (e.thing, e.what.as_str()) {
        (Thing::Task, "completed") => marks::check(g, middle, CHECK, 4, true, ground, p),
        (Thing::Comment, _) => marks::mark(g, Mark::Comments, left, cy, quiet),
        (_, "added") => marks::mark(g, Mark::Plus, left, cy, quiet),
        (_, "deleted") => marks::mark(g, Mark::Cross, left, cy, quiet),
        _ => marks::disc(g, middle, 5.0, quiet),
    }
    let mut end = b.right() - px(CHECK_X);
    let by = who(world, &e.who);
    if world.shares() {
        if let Some(n) = &by {
            marks::person(g, point(end - px(marks::PERSON / 2.0), cy), marks::PERSON, n, n, ground);
        }
        end -= px(marks::PERSON + 8.0);
    }
    let project = e.project.as_ref().filter(|_| e.thing != Thing::Project).and_then(|p| marks::Home::of(world, p));
    if let Some(home) = &project {
        end = marks::project_at(g, end, cy, b.size.width, home, ground, quiet);
    }
    let z = e.at.to_zoned(v.now.time_zone().clone());
    let mut second = format!("{}, {}", happened(world, e, v.now.date()), words::time(z.time()));
    if e.thing == Thing::Comment
        && let Some(t) = e.task.as_ref().and_then(|t| v.task(t))
    {
        second = format!("{second} · {}", crate::markdown::plain(t.name()));
    }
    let value = [Some(second.clone()), by, project.map(|p| p.name)].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let first = crate::markdown::plain(e.name.lines().next().unwrap_or_default());
    let first = if first.is_empty() { w("Without a name").into() } else { first };
    two(g, b, end, Two { first, bold: false, second, value, ink: style::c(p.document_text), quiet, p });
}

pub fn paint_notice(v: &Main, g: &mut Painter, b: Bounds<Pixels>, n: &Notice, hover: bool, p: &Palette) {
    let ground = if hover { style::hovered_ground(p, p.document_background) } else { p.document_background };
    if hover {
        style::fill_rect(g, b, style::c(ground));
    }
    let quiet = style::secondary_text(p);
    let cy = b.top() + px(sized().first());
    let middle = point(b.left() + px(CHECK_X + CHECK / 2.0), cy);
    let from = words::notice_from(v.shown(), n);
    match &from {
        Some(name) => marks::person(g, middle, marks::PERSON, name, name, ground),
        None => marks::check(g, middle, CHECK, 4, true, ground, p),
    }
    let mut end = b.right() - px(CHECK_X);
    if n.invitation.is_some() && !v.read_only() {
        for word in answers() {
            let r = style::label(g, end, cy, style::Align::Right, word.clone(), sized().plain(), marks::plain(), style::c(p.hue_text(olo_theme::Hue::Blue)));
            g.agent(agent::Node::button(word, r));
            end = r.left() - px(m::SPACING + 4.0);
        }
    }
    let (first, text) = words::notice(v.shown(), n);
    let at = n.at.map(|t| words::moment(t, &v.now)).unwrap_or_default();
    let second = if text.is_empty() { at } else { format!("{at} · {}", crate::markdown::plain(&text.replace('\n', " "))) };
    let value = if n.unread { format!("{}, {second}", w("Unread")) } else { second.clone() };
    two(g, b, end, Two { first: crate::markdown::plain(&first), bold: n.unread, second, value, ink: style::c(p.document_text), quiet, p });
}

/// From the right.
fn answers() -> [SharedString; 2] {
    [w("Decline"), w("Accept")]
}

pub fn lay_notices(v: &Main, lines: &mut Vec<Line>) {
    let all = v.shown().notices_in_order();
    let new = all.iter().filter(|n| n.unread).count();
    for (i, n) in all.into_iter().enumerate() {
        if i == 0 && new > 0 {
            lines.push(Line::Heading { of: Heading::News, said: w("New").into(), n: new, first: true, folded: false, about: String::new() });
        } else if i == new {
            lines.push(Line::Heading { of: Heading::Earlier, said: w("Earlier").into(), n: 0, first: lines.is_empty(), folded: false, about: String::new() });
        }
        lines.push(Line::Notice(n));
    }
}

/// A click on something that happened goes to it.
pub fn press_event(v: &mut Main, e: &Event, cx: &mut Cx<Main>) {
    let task = if e.thing == Thing::Task { Some(e.id.clone()) } else { e.task.clone() };
    let project = if e.thing == Thing::Project { Some(e.id.clone()) } else { e.project.clone() };
    show(v, task, project, e.thing == Thing::Comment, cx);
}

/// Shows a task, or else a project, or the comments on that.
fn show(v: &mut Main, task: Option<Id>, project: Option<Id>, comment: bool, cx: &mut Cx<Main>) {
    if let Some(t) = task.map(|t| v.book.now(&t)).filter(|t| v.task(t).is_some()) {
        crate::card::open(v, &t, cx);
    } else if let Some(p) = project.map(|p| v.book.now(&p)).filter(|p| v.shown().projects.contains_key(p)) {
        if comment && crate::card::comments(v, &p, cx) {
            return;
        }
        let to = if v.shown().inbox() == Some(&p) { Place::Inbox } else { Place::Project(p) };
        v.go(to, cx);
    }
}

pub fn press_notice(v: &mut Main, n: &Arc<Notice>, x: f32, cx: &mut Cx<Main>) {
    if n.invitation.is_some()
        && !v.read_only()
        && let Some(i) = at_right(v, x, &answers())
    {
        _ = notice_command(v, if i == 1 { "accept" } else { "decline" }, &n.id, cx);
        return;
    }
    _ = notice_command(v, "show", &n.id, cx);
}

pub fn notice_menu(v: &mut Main, n: &Notice, at: olo_kit::Point<Pixels>, cx: &mut Cx<Main>) {
    let write = !v.read_only();
    let mut menu = Menu::new(w("Notification")).item(w("Show"), "show").enabled(n.task.is_some() || n.project.is_some());
    if n.invitation.is_some() {
        menu = menu.separator().item(w("Accept"), "accept").enabled(write).item(w("Decline"), "decline").enabled(write);
    }
    menu = menu.separator().item(if n.unread { w("Mark as Read") } else { w("Mark as Unread") }, if n.unread { "read" } else { "unread" }).enabled(write);
    let (id, view) = (n.id.clone(), cx.view_ref());
    olo_kit::menu::context_menu(cx, menu, at, move |c, cx| {
        let command = format!("notice-{c}:{id}");
        view.update(cx, move |v: &mut Main, cx| _ = v.command(&command, cx));
    });
}

/// notice-show, notice-accept, notice-decline, notice-read, notice-unread
/// and notice-all (every one is read).
pub fn notice_command(v: &mut Main, what: &str, id: &str, cx: &mut Cx<Main>) -> bool {
    if what == "all" {
        if v.read_only() || v.shown().unread() == 0 {
            return false;
        }
        v.change(edit::read_all_notices(), After::Quiet, cx);
        return true;
    }
    let Some(n) = v.shown().notices.get(id).cloned() else { return false };
    let step = match what {
        "show" => {
            if n.unread && !v.read_only() {
                v.change(edit::read_notices(std::slice::from_ref(&n.id), false), After::Quiet, cx);
            }
            show(v, n.task.clone(), n.project.clone(), n.kind == "note_added", cx);
            return true;
        }
        _ if v.read_only() => return false,
        "accept" | "decline" => match edit::answer(&n, what == "accept") {
            Some(s) => s,
            None => return false,
        },
        "read" | "unread" => edit::read_notices(std::slice::from_ref(&n.id), what == "unread"),
        _ => return false,
    };
    v.change(step, After::Quiet, cx);
    true
}

/// activity-project:ID, activity-who:ID, activity-kind:N, activity-task:ID,
/// activity-all and activity-again.
pub fn activity_command(v: &mut Main, what: &str, rest: &str, cx: &mut Cx<Main>) -> bool {
    let id = (!rest.is_empty()).then(|| v.book.now(rest));
    let mut which = Which { task: None, ..v.log.which.clone() };
    match what {
        "again" => {
            v.log.trouble = None;
            reach(v, cx);
            v.rework(cx);
            return true;
        }
        "all" => which = Which::default(),
        "project" => which.project = id,
        "who" => which.who = id,
        "kind" => {
            let Some((_, thing, what)) = rest.parse::<usize>().ok().and_then(|i| kinds().into_iter().nth(i)) else { return false };
            (which.thing, which.what) = (thing, what.map(str::to_owned));
        }
        "task" if id.is_some() => which = Which { task: id, ..Which::default() },
        _ => return false,
    }
    if v.place == Place::Activity {
        crate::card::close(v, cx);
        if v.card.is_none() {
            start(v, which, cx);
        }
    } else {
        v.log.next = Some(which);
        v.go(Place::Activity, cx);
    }
    true
}

/// A line under the bar, so that the list's first heading stands clear.
pub fn rule() -> Element {
    canvas(|g, b| {
        let p = olo_kit::theme::palette();
        style::hline_above(g, b.left(), b.right(), b.bottom(), marks::rule(&p));
    })
    .paint_key(4)
    .w_full()
    .h(px(m::STACK))
    .flex_shrink_0()
    .into_element()
}
