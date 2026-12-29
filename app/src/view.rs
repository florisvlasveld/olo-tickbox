//! What the main window is made of: the menu bar, the sidebar beside the
//! place, a line at the foot when something is wrong, and the open task's
//! card over all but the menus.

use olo_kit::{
    Bounds, ClickEvent, Cx, Element, InteractiveElement as _, IntoElement as _, KeyDownEvent, MenuBar, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, SharedString,
    Styled as _, View as _, WindowCx, canvas, div, metrics as m, point, px, style, theme,
    widgets::{ArrowButton, Button, Control, ControlState, EmptyState, Panes, StringView, button_width, button_width_of, control, side_divider_within},
};
use tickbox_core::{places::Place, when::plus};

use crate::{
    board, cal, card,
    hub::Sync,
    list,
    marks::{self, Mark},
    panel::Sign,
    say, side,
    sizes::{Sizes, sized},
    win::{HEADER, Main, Msg, place_name},
    words::{self, count, w},
};

/// The list keeps at least this beside the sidebar.
const REST: f32 = 340.0;
const FOOT: f32 = 30.0;
/// In a window under this the foot's line is in the header.
const LOW: f32 = 300.0;
const BAR: f32 = 40.0;

/// A press that does a command of the window's.
pub fn does(cx: &Cx<Main>, command: &'static str) -> impl Fn(&ClickEvent, &mut WindowCx) + 'static {
    cx.msg_with(move |_: &ClickEvent| Msg::Command(command.into()))
}

/// [`does`], for a command that opens a panel: that hangs under what was
/// pressed.
pub fn does_here(cx: &Cx<Main>, command: &'static str) -> impl Fn(&ClickEvent, &mut WindowCx) + 'static {
    cx.listener(move |v: &mut Main, _: &ClickEvent, cx| {
        v.pressed_at = Some(cx.listener_bounds());
        _ = v.command(command, cx);
        v.pressed_at = None;
        cx.invalidate();
    })
}

pub fn copy(text: String) {
    olo_kit::clipboard::write(olo_kit::ClipboardItem::new_string(text));
}

/// A square button with a mark: quiet until the pointer is over it.
pub fn tool_for(id: impl Into<SharedString>, name: impl Into<SharedString>, k: Mark, on_click: impl Fn(&ClickEvent, &mut WindowCx) + 'static) -> Control {
    counting(id, name, k, 0, on_click)
}

/// The same with how many there are, when there are any.
pub fn counting(id: impl Into<SharedString>, name: impl Into<SharedString>, k: Mark, n: usize, on_click: impl Fn(&ClickEvent, &mut WindowCx) + 'static) -> Control {
    let name: SharedString = name.into();
    let figure = if n > 0 { n.to_string() } else { String::new() };
    let more = if n > 0 { style::text_width_app(&figure, style::DETAIL_SIZE, &marks::plain()).ceil() + 4.0 } else { 0.0 };
    let value = figure.clone();
    let tool = control(id.into(), 24.0 + more, 24.0, move |g, b, s: ControlState| {
        let p = theme::palette();
        let b = style::snap(g, b);
        if s.pressed {
            style::fill_rect(g, b, style::shade(&p, p.panel_background, 0.9));
            style::sunken(g, b, &p, false);
        } else if s.hovered && s.enabled {
            style::raised(g, b, &p);
        }
        if s.focused {
            style::frame_rect(g, b, style::c(p.control_highlight));
        }
        let ink = if s.hovered { style::c(p.panel_text) } else { style::secondary_text(&p) };
        marks::mark(g, k, b.center().x - px(5.5 + more / 2.0), b.center().y, ink);
        if !figure.is_empty() {
            // (Level with the words of the small button beside it, which
            // Olo's kit draws a little higher than their middle.)
            let (s, caps) = (g.scale_factor(), b.center().y + px(style::DETAIL_SIZE * style::CAP_HEIGHT / 2.0));
            let off = f32::from(style::snap_coord(g, caps) - caps) * s;
            let y = b.center().y - px((s + off).floor().max(0.0) / s);
            style::label(g, b.right() - px(6.0), y, style::Align::Right, figure.clone(), style::DETAIL_SIZE, marks::plain(), ink);
        }
    })
    .look((k, n))
    .focusable()
    .tip(name.clone())
    .on_click(on_click);
    if n > 0 { tool.agent_value("Button", name, value) } else { tool.agent("Button", name, None) }
}

pub use tool_for as tool;

/// What the foot says, what its buttons say and do, and whether it is red.
type Foot = (String, crate::update::Buttons, bool);

/// What the foot of the window says, what it offers, and whether it is
/// about something refused. `room`: how wide the foot is, unless it has no
/// place for buttons.
pub fn state_line(v: &Main, room: Option<f32>) -> Option<Foot> {
    v.account.as_ref()?;
    let waiting = v.book.unsent();
    let refused = v.book.undecided().count();
    let quiet = |s: String| Some((s, Vec::new(), false));
    if let Some(said) = &v.doing.said {
        return quiet(said.clone());
    }
    if v.sync == Sync::Token {
        let said = if waiting > 0 {
            count(waiting, "Todoist no longer accepts the token. 1 change is waiting.", "Todoist no longer accepts the token. {n} changes are waiting.")
        } else {
            w("Todoist no longer accepts the token.").into()
        };
        return Some((said, vec![(w("Sign In…"), "sign-in")], false));
    }
    if let Sync::Disk(why) = &v.sync {
        return Some((say!("The copy on this computer can't be used: {}", why), vec![(w("Try Now"), "sync")], false));
    }
    if refused > 0 && v.place != Place::Unsent {
        return Some((count(refused, "Todoist refused 1 change.", "Todoist refused {n} changes."), vec![(w("Show"), "place:unsent")], true));
    }
    match &v.sync {
        Sync::Wait(until) => return quiet(say!("Todoist asked to wait until {}.", words::moment_of(*until, &v.now))),
        Sync::Locked => return Some((w("The login keyring is locked, so the app can't sign in.").into(), vec![(w("Try Now"), "sync")], false)),
        Sync::Failing(at) => {
            let left = at.saturating_duration_since(std::time::Instant::now()).as_secs().div_ceil(60).max(1) as usize;
            return Some((count(left, "Can't reach Todoist. Trying again in 1 minute.", "Can't reach Todoist. Trying again in {n} minutes."), vec![(w("Try Now"), "sync")], false));
        }
        Sync::Offline if waiting > 0 => return quiet(count(waiting, "Offline. 1 change goes to Todoist when you're back.", "Offline. {n} changes go to Todoist when you're back.")),
        Sync::Offline => {
            return quiet(match v.book.synced() {
                Some(t) => say!("Offline. Last synced {}.", words::moment_of(t, &v.now)),
                None => w("Offline.").into(),
            });
        }
        _ => {}
    }
    let read_only = v.read_only();
    if let Some(p) = v.project().and_then(|p| v.shown().projects.get(&p)).filter(|_| !read_only) {
        if p.archived {
            return Some((w("This project is archived. Its tasks can't be changed.").into(), vec![(w("Unarchive"), "project-unarchive")], false));
        }
        if p.frozen {
            return quiet(say!("Your plan allows {} projects, so this one is locked.", v.shown().limits.projects));
        }
    }
    if v.service == Some(false) && v.settings.background {
        return Some((w("Reminders aren't running.").into(), vec![(w("Start"), "start-service")], false));
    }
    // (A new version comes before what can stay for good, or it would never
    // be told of. It waits for a window with room for what can be done
    // about it.)
    if let Some((said, buttons, waits)) = crate::update::line() {
        let need =
            || buttons.iter().map(|(word, _)| button_width_of(word.clone(), true) + m::SPACING).sum::<f32>() + style::text_width_app(&said, style::PLAIN_SIZE, &marks::plain()) + 2.0 * m::WINDOW_INSET;
        if !waits || room.is_some_and(|r| need().ceil() <= r) {
            return Some((said, buttons, false));
        }
    }
    if read_only {
        return quiet(w("Read-only. Changes are off.").into());
    }
    if let Some(p) = tickbox_core::account::only_project() {
        let name = v.shown().projects.get(p).map(|p| p.name.clone()).unwrap_or_default();
        return quiet(say!("Changes are sent only in the project “{}”.", name));
    }
    None
}

pub fn body(v: &mut Main, cx: &mut Cx<Main>) -> Element {
    let p = theme::palette();
    let vs = cx.viewport_size();
    let (wide, high) = (f32::from(vs.width), f32::from(vs.height) - olo_kit::menu::BAR_HEIGHT);
    let had = v.focused;
    v.focused = v.focus.is_focused(cx) && cx.is_window_active();
    if had != v.focused {
        v.hover = None;
    }
    v.respeak(cx);
    v.go_on(cx);
    let low = high + olo_kit::menu::BAR_HEIGHT < LOW;
    let foot = state_line(v, (!low).then_some(wide));
    let main = if !v.loaded {
        div().size_full().into_element()
    } else if v.account.is_none() {
        let sign = EmptyState::new(w("Your Todoist tasks, on this computer"))
            .icon("todo")
            .detail(w("Sign in with your Todoist account to see them here. The app keeps a copy, so it works offline too."))
            .action(w("Sign In…"), does(cx, "sign-in"));
        div().size_full().bg(style::c(p.document_background)).child(sign).into_element()
    } else if v.alone {
        card::alone(v, wide, high, cx)
    } else if v.card.is_some() && card::fills(wide) {
        // (Nothing of the list shows.)
        div().relative().size_full().child(card::over(v, wide, high, cx)).into_element()
    } else {
        v.pane.set_collapsed(!v.settings.sidebar);
        let panes = v.pane.panes(wide, REST);
        v.side.shown = false;
        let foot_h = if foot.is_some() && !low { FOOT } else { 0.0 };
        let mut row = div().relative().flex_1().min_h_0().flex().flex_row();
        match panes {
            Panes::Pane => row = row.child(div().flex_1().min_w_0().h_full().child(side::view(v, cx))),
            Panes::Both(sw) => {
                row = row.child(div().w(px(sw)).flex_shrink_0().h_full().child(side::view(v, cx))).child(div().flex_1().min_w_0().h_full().child(column(v, wide - sw, high - foot_h, low, &foot, cx)));
                let sets = cx.listener(|v: &mut Main, _: &(), cx| {
                    v.settings.sidebar_width = Some(v.pane.width());
                    if !v.pane.dragging() {
                        v.save();
                    }
                    cx.invalidate();
                });
                row = row.child(side_divider_within(&v.pane, sw, "Sidebar", sets));
            }
            Panes::Rest => row = row.child(div().flex_1().min_w_0().h_full().child(column(v, wide, high - foot_h, low, &foot, cx))),
        }
        // (Where the window's own part begins, for what is under the
        // pointer.)
        let origin = point(px(0.0), px(olo_kit::menu::BAR_HEIGHT));
        let mut all = div().relative().size_full().flex().flex_col().child(row);
        if let (Some(f), false) = (&foot, low) {
            all = all.child(foot_line(f, cx));
        }
        all = all
            .on_drag_move(cx.listener(|v: &mut Main, e: &MouseMoveEvent, cx| {
                if v.drag.is_some() {
                    list::moved(v, e, cx);
                } else if v.side.drag.is_some() {
                    side::moved(v, e, cx);
                } else if v.board.drag.is_some() {
                    board::moved(v, e, cx);
                } else if v.cal.drag.is_some() {
                    cal::moved(v, e, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(let_go))
            .on_mouse_up_out(MouseButton::Left, cx.listener(let_go))
            .children(list::ghost(v, origin))
            .children(side::ghost(v, origin))
            .children(crate::cheer::sparks(v, origin));
        if v.card.is_some() {
            all = all.child(card::over(v, wide, high, cx));
        }
        all = all.children(card::after(v));
        all.into_element()
    };
    // (The menus last: they are checked as things show now.)
    let bar = MenuBar::of(v, cx, |v, _| v.menus());
    let focus = v.focus.clone();
    div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(style::c(p.panel_background))
        .track_focus(&focus)
        .on_window_mouse_down(|_, cx| crate::panel::press_in(cx))
        .on_key_down(cx.listener(|v: &mut Main, e: &KeyDownEvent, cx| {
            if v.key(e, cx) {
                cx.stop_propagation();
            }
        }))
        .child(bar)
        .child(div().flex_1().min_h_0().w_full().child(main))
        .child(crate::panel::guard())
        .into_element()
}

fn let_go(v: &mut Main, _: &MouseUpEvent, cx: &mut Cx<Main>) {
    list::release(v, cx);
    side::release(v, cx);
    board::release(v, cx);
    cal::release(v, cx);
    crate::table::let_go(v, cx);
}

fn foot_line(f: &Foot, cx: &mut Cx<Main>) -> Element {
    let p = theme::palette();
    let (said, buttons, red) = f.clone();
    let line = canvas(|g, b| {
        let p = theme::palette();
        style::fill_rect(g, style::snap(g, b), style::c(p.panel_background));
        style::hline(g, b.left(), b.right(), b.top(), marks::line(&p));
    })
    .paint_key(4)
    .absolute()
    .inset_0();
    let ink = if red { style::c(p.hue_text(olo_theme::Hue::Red)) } else { style::secondary_text(&p) };
    let mut row = div().relative().w_full().h(px(FOOT)).flex_shrink_0().px(px(m::WINDOW_INSET)).flex().flex_row().items_center().gap(px(m::SPACING)).child(line);
    row = row.child(div().flex_1().min_w_0().child(StringView::new(said).color(ink).cut(true)));
    for (word, command) in buttons {
        row = row.child(Button::new(word).id(command).small().on_click(does(cx, command)));
    }
    row.into_element()
}

/// What the header says after the name.
fn quiet_words(v: &Main) -> String {
    // (A task that two parts of a filter find, or with two labels, is one.)
    let n = v.groups.iter().flat_map(|g| g.own()).filter(|r| !r.task.checked && !v.lingering.contains_key(&r.task.id)).map(|r| &r.task.id).collect::<std::collections::HashSet<_>>().len();
    let to_do = |n: usize| count(n, "1 to do", "{n} to do");
    if v.is_calendar() {
        return v.cal.said(v.now.date());
    }
    match &v.place {
        Place::Today => match (n, v.overdue().len()) {
            (0, _) => String::new(),
            (n, 0) => to_do(n),
            (n, late) => say!("{}, {} overdue", to_do(n), late),
        },
        Place::Inbox | Place::Project(_) => {
            let n = v.project().and_then(|p| v.counts.projects.get(&p).copied()).unwrap_or(0);
            if n == 0 { String::new() } else { to_do(n) }
        }
        Place::Label(_) | Place::Filter(_) | Place::Mine if n > 0 => to_do(n),
        Place::Notices if v.shown().unread() > 0 => count(v.shown().unread(), "1 unread", "{n} unread"),
        // (The month of the days over the list, which say only their number.
        // From a later day on, the count would be of a part.)
        Place::Upcoming if v.loaded => {
            let first = v.from.unwrap_or_else(|| v.now.date());
            let month = words::months(first, plus(first, 6));
            if n > 0 && v.from.is_none() { format!("{month} · {}", to_do(n)) } else { month }
        }
        _ => String::new(),
    }
}

/// The sign of a place that every account has.
pub fn place_sign(p: &Place) -> Sign {
    if *p == Place::Labels { Sign::Funnel(side::FILTERS.into()) } else { Sign::Icon(place_icon(p)) }
}

pub fn place_icon(p: &Place) -> &'static str {
    match p {
        Place::Inbox => "folder",
        Place::Today => "calendar",
        Place::Upcoming => "datetime",
        Place::Search(_) => "query",
        Place::Completed => "todo-done",
        Place::Archived => "archive",
        Place::Unsent => "network",
        Place::Lost => "info",
        Place::Mine => "people",
        Place::Activity => "activity",
        Place::Notices => "notifications",
        Place::Labels | Place::Project(_) | Place::Label(_) | Place::Filter(_) => "",
    }
}

/// The place: its header, its tasks, and the bar of those chosen.
fn column(v: &mut Main, wide: f32, high: f32, low: bool, foot: &Option<Foot>, cx: &mut Cx<Main>) -> Element {
    let p = theme::palette();
    let bar = !v.chosen.is_empty();
    v.margin = list::margin(v, wide, cx.scale_factor());
    let top = header_high(v);
    if v.is_calendar() {
        cal::fit(v, wide, high - top - if bar { BAR } else { 0.0 });
    }
    let head = header(v, wide, if low { foot.as_ref().map(|f| f.0.clone()) } else { None }, cx);
    let getting = v.book.synced().is_none() && v.world.projects.is_empty();
    let inner = if getting {
        let (text, stop) = match &v.sync {
            Sync::Rest => (w("Getting your tasks…"), true),
            _ => (w("Your tasks aren't on this computer yet."), false),
        };
        let mut e = EmptyState::new(text).icon("todo");
        if !stop {
            e = e.action(w("Try Now"), does(cx, "sync"));
        }
        e.into_element()
    } else if v.is_calendar() {
        cal::view(v, cx)
    } else if v.is_board() {
        board::view(v, wide, high - top - if bar { BAR } else { 0.0 }, cx)
    } else {
        list::view(v, wide, cx)
    };
    let mut col = div().size_full().flex().flex_col().child(head).child(div().flex_1().min_h_0().bg(style::c(if v.is_board() { p.panel_background } else { p.document_background })).child(inner));
    if bar {
        col = col.child(chosen_bar(v, wide, cx));
    }
    col.into_element()
}

/// What a project or a section is about: the first line of its description,
/// all of it in a tip, and a click changes it.
pub fn about(gist: &str, room: f32, opens: bool, command: String, cx: &Cx<Main>) -> Element {
    let said = gist.to_owned();
    let line = control("about", marks::about_wide(gist).min(room), marks::about_high(), move |g, b, s| {
        let p = theme::palette();
        let ink = if s.hovered && opens || s.focused { style::c(p.panel_text) } else { style::secondary_text(&p) };
        let at = marks::about(g, &said, b.left(), b.right(), b.center().y, ink);
        if s.focused {
            style::hline(g, at.left(), at.right(), at.bottom(), style::c(p.control_highlight));
        }
    })
    .look(style::key((gist, opens)))
    // (Beside the header's buttons there may be less.)
    .shrinks()
    .agent(if opens { "Button" } else { "Text" }, gist.to_owned(), None);
    if opens { line.focusable().on_click(cx.msg_with(move |_: &ClickEvent| Msg::Command(command.clone()))).into_element() } else { line.into_element() }
}

/// The project that shows and what it is about, when it says so.
fn about_here(v: &Main) -> Option<(tickbox_core::Id, String)> {
    let p = v.shown().projects.get(&v.project()?)?;
    Some((p.id.clone(), marks::gist(&p.description))).filter(|a| !a.1.is_empty())
}

/// In the usual text size two lines have the room that a name alone has.
fn header_high(v: &Main) -> f32 {
    header_in(v, sized())
}

fn header_in(v: &Main, z: Sizes) -> f32 {
    if about_here(v).is_some() { z.grown(HEADER, 2.5) } else { HEADER }
}

/// How much further down everything under the header is than it was in
/// other sizes.
pub fn lower(v: &Main, was: Sizes) -> f32 {
    header_high(v) - header_in(v, was)
}

fn header(v: &mut Main, wide: f32, said: Option<String>, cx: &mut Cx<Main>) -> Element {
    let place = v.place.clone();
    let name = place_name(v, &place);
    let cheer = v.cheer.says();
    let glad = cheer.is_some();
    let quiet = cheer.clone().map(String::from).or(said).unwrap_or_else(|| quiet_words(v));
    let sign = match &place {
        Place::Project(id) => v.shown().projects.get(id).map_or(Sign::None, |p| Sign::of(p)),
        Place::Label(n) => Sign::Label(v.shown().label(n).map_or_else(|| "charcoal".into(), |l| l.color.clone())),
        Place::Filter(id) => v.shown().filters.get(id).map_or(Sign::None, |f| Sign::Funnel(f.color.clone())),
        p => place_sign(p),
    };
    let beside = v.margin;
    let about_ = about_here(v);
    let key = style::key((&name, &quiet, glad, format!("{sign:?}"), beside.to_bits()));
    let title = canvas(move |g, b| {
        let p = theme::palette();
        olo_kit::review::own_grid(g, b);
        // (Over the list, where that begins.)
        let b = Bounds { origin: point(b.left() + px(beside), b.top()), size: olo_kit::size(b.size.width - px(beside), b.size.height) };
        let mark = style::snap_centred(g, point(b.left() + px(9.0), marks::level(g, b.center().y, sized().lead() + 4.0)), 16.0, 16.0);
        match &sign {
            Sign::Project(None, c) => marks::big_dot(g, mark, marks::colour(c, p.panel_background), &p),
            s => s.paint(g, mark.left(), mark.center().y, p.panel_background),
        }
        let base = style::baseline_at(g, b.center().y, sized().lead() + 4.0);
        // (In line with the rows' titles below it.)
        let from = b.left() + px(marks::TEXT_X - m::WINDOW_INSET);
        let room = b.right() - from;
        let at = style::label_on_baseline_fit(g, from, base, style::Align::Left, name.clone(), sized().lead() + 4.0, marks::bold(), style::c(p.panel_text), room);
        olo_kit::cut::note(g, name.clone(), at);
        g.agent(olo_kit::agent::Node { role: "Heading", name: Some(name.clone()), bounds: at, enabled: true, ..Default::default() });
        let x = at.right() + px(m::STACK);
        if !quiet.is_empty() && b.right() - x > px(40.0) {
            let at = style::label_on_baseline_fit(
                g,
                x,
                base,
                style::Align::Left,
                quiet.clone(),
                sized().plain(),
                marks::plain(),
                if glad { style::c(p.panel_text) } else { style::secondary_text(&p) },
                b.right() - x,
            );
            g.agent(olo_kit::agent::Node::label(quiet.clone(), at));
        }
    })
    .paint_key(key);
    let mut row = div().relative().w_full().h(px(header_high(v))).flex_shrink_0().px(px(m::WINDOW_INSET)).flex().flex_row().items_center().gap(px(m::TIGHT));
    if v.pane.alone() && !v.pane.showing() {
        row = row.child(ArrowButton::back(w("Show the Sidebar")).on_click(cx.listener(|v: &mut Main, _: &ClickEvent, cx| {
            v.pane.show_pane();
            cx.invalidate();
        })));
    }
    if v.place_is_search() {
        let mark = canvas(|g, b| _ = olo_kit::icons::paint(g, b, "query")).paint_key(1).ml(px(beside)).w(px(16.0)).h(px(16.0)).flex_shrink_0();
        let field = div().flex_1().min_w_0().ml(px(m::TIGHT)).h(px(m::CONTROL_HEIGHT)).child(&v.search);
        let field = if beside > 0.0 { field.max_w(px(list::most() - marks::TEXT_X - marks::CHECK_X)) } else { field };
        row = row.child(mark).child(field).children(cheer.map(StringView::new));
    } else {
        row = row.child(match about_ {
            None => title.flex_1().min_w_0().h_full().into_element(),
            Some((id, gist)) => {
                let from = beside + marks::TEXT_X - m::WINDOW_INSET;
                let opens = v.may_change(&id);
                let line = about(&gist, (wide - 2.0 * m::WINDOW_INSET - from).max(0.0), opens, format!("project-describe:{id}"), cx);
                let line = div().w_full().h(px(marks::about_high())).pl(px(from)).overflow_hidden().child(line);
                div().flex_1().min_w_0().h_full().flex().flex_col().justify_center().child(title.w_full().h(px(header_high(v) - 4.0 - marks::about_high()))).child(line).into_element()
            }
        });
    }
    if v.is_calendar() {
        if wide >= cal::ROOM_FOR_PLAN {
            row = row.child(Button::new(w("Plan")).id("plan").small().pushed(v.settings.plan).on_click(does(cx, "plan")));
        }
        row = row
            .child(tool("week-back", w("Back"), Mark::Back, does(cx, "week:back")))
            .child(Button::new(w("Today")).id("week-today").small().enabled(v.cal.from.is_some()).on_click(does(cx, "week:today")))
            .child(tool("week-next", w("Forward"), Mark::On, does(cx, "week:next")));
    } else if place == Place::Upcoming && v.loaded {
        let back = v.from.is_some();
        row = row
            .child(tool("week-back", w("The Week Before"), Mark::Back, does(cx, "week:back")).enabled(back))
            .child(Button::new(w("Today")).id("week-today").small().enabled(back).on_click(does(cx, "week:today")))
            .child(tool("week-next", w("The Week After"), Mark::On, does(cx, "week:next")));
    }
    if v.place.view_key(v.shown()).is_some() && wide >= 380.0 && !v.shown().projects.is_empty() {
        // (In the menu too, for where there is no room.)
        if let Some(p) = v.project().filter(|_| wide >= if v.is_calendar() { 600.0 } else { 420.0 }) {
            let n = v.shown().notes_on(&p).len();
            if n > 0 || crate::card::may_comment(v, &p) {
                row = row.child(counting("project-comments", w("Comments"), Mark::Comments, n, does(cx, "project-comments:")));
            }
        }
        if v.project().and_then(|p| v.shown().projects.get(&p).map(|p| p.assigns())) == Some(true) && wide >= 460.0 {
            row = row.child(Button::new(w("Share…")).id("share").small().on_click(does(cx, "share")));
        }
        let n = crate::display::changed(v);
        let said = if n > 0 { say!("Display… ({})", n).into() } else { w("Display…") };
        row = row.child(crate::panel::seen(v.display_at.clone(), Button::new(said).id("display").small().on_click(does_here(cx, "display"))));
    }
    let line = canvas(|g, b| {
        let p = theme::palette();
        style::hline_above(g, b.left(), b.right(), b.bottom(), marks::line(&p));
    })
    .paint_key(6)
    .absolute()
    .inset_0();
    row.child(line).into_element()
}

/// What can be done to all of the chosen tasks at once.
fn chosen_bar(v: &mut Main, wide: f32, cx: &mut Cx<Main>) -> Element {
    let may = v.about().iter().all(|i| v.task(i).is_some_and(|t| v.may_change(&t.project))) && !v.read_only();
    let said = count(v.chosen.len(), "1 task", "{n} tasks");
    let line = canvas(|g, b| {
        let p = theme::palette();
        style::hline(g, b.left(), b.right(), b.top(), marks::line(&p));
    })
    .paint_key(7)
    .absolute()
    .inset_0();
    let mut left = wide - 2.0 * m::WINDOW_INSET - style::text_width_app(&said, style::PLAIN_SIZE, &marks::bold()) - m::SPACING - 24.0 - m::TIGHT - button_width(&w("More"), true) - m::TIGHT;
    let mut row = div().relative().w_full().h(px(BAR)).flex_shrink_0().px(px(m::WINDOW_INSET)).flex().flex_row().items_center().gap(px(m::TIGHT)).child(line);
    row = row.child(StringView::new(said).bold(true)).child(div().flex_1());
    // (As many as fit; the others are in More.)
    let mut shown = Vec::new();
    for (word, command) in [("Complete", "complete"), ("Date…", "date"), ("Move To…", "move"), ("Labels…", "labels"), ("Priority", "priority-menu")] {
        let name = match word {
            "Complete" => w("Complete"),
            "Date…" => w("Date…"),
            "Move To…" => w("Move To…"),
            "Labels…" => w("Labels…"),
            _ => w("Priority"),
        };
        left -= button_width(&name, true) + m::TIGHT;
        if left < 0.0 {
            break;
        }
        shown.push((name, command));
    }
    for (name, command) in shown {
        let mut b = Button::new(name).id(command).small().enabled(may);
        if command == "priority-menu" {
            b = b.menu().on_click(cx.listener(|v: &mut Main, _: &ClickEvent, cx| {
                let at = cx.listener_bounds();
                v.priorities(at, cx);
            }));
        } else {
            b = b.on_click(does_here(cx, command));
        }
        row = row.child(b);
    }
    let more = Button::new(w("More")).id("more").small().menu().on_click(cx.listener(|v: &mut Main, _: &ClickEvent, cx| {
        let at = cx.listener_bounds();
        more(v, at, cx);
    }));
    row.child(more).child(tool("let-go", w("Select None"), Mark::Cross, does(cx, "let-go"))).into_element()
}

/// The Item menu under a button.
pub fn more(v: &mut Main, at: Bounds<Pixels>, cx: &mut Cx<Main>) {
    let about = v.about();
    let may = about.iter().all(|i| v.shown().tasks.get(i).is_some_and(|t| v.may_change(&t.project)));
    let done = about.len() == 1 && v.shown().done.contains_key(&about[0]);
    let mut menu = v.item_menu(&about, may, about.len() == 1, done).separator().item(w("Delete…"), "delete").english("Delete…").enabled(may);
    menu.keys_from(&v.menus());
    under(menu, at, cx);
}

/// Opens a menu of the window's commands under what was pressed.
pub fn under(menu: olo_kit::Menu, at: Bounds<Pixels>, cx: &mut Cx<Main>) {
    let view = cx.view_ref();
    olo_kit::menu::popup(cx, menu, at, olo_kit::Corner::BottomLeft, move |cmd, cx| {
        let cmd = cmd.to_owned();
        view.update(cx, move |v: &mut Main, cx| _ = v.command(&cmd, cx));
    });
}

impl Main {
    /// The four priorities, the one the tasks have marked.
    pub fn priority_items(&self) -> olo_kit::Menu {
        let p = theme::palette();
        let about = self.about();
        let mut have = about.iter().filter_map(|i| self.task(i)).map(|t| t.p());
        let now = have.next().filter(|n| have.all(|m| m == *n));
        let mut m = olo_kit::Menu::new(w("Priority"));
        for n in 1..=4u8 {
            m = m.item(words::priority(n), format!("priority:{n}")).checked(now == Some(n));
            if n < 4 {
                m = m.swatch(style::c(marks::priority(n, p.menu_background, &p)));
            }
        }
        m
    }

    /// The four priorities under a button or a field.
    pub fn priorities(&mut self, at: Bounds<Pixels>, cx: &mut Cx<Self>) {
        under(self.priority_items(), at, cx);
    }
}
