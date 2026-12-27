//! Share…: who is in a project, what they may do in it, and a field to
//! invite somebody.

use std::sync::Arc;

use olo_kit::{
    Child, ClickEvent, Cx, Element, IntoElement as _, Messenger, ParentElement as _, SharedString, Styled as _, View, canvas, div, metrics as m, point, px, style, theme,
    widgets::{Button, MenuField, ScrollView, StringView, TextControl, TextField, TextFieldEvent, open_alert, text_field},
};
use tickbox_core::{
    Book, Id,
    edit::{self, Step},
    model::{Member, Person},
};

use crate::{
    hub::{Ear, Told, hub},
    marks::{self, Mark},
    panel, say,
    view::tool_for,
    win::{After, Main, Msg as Say},
    words::{count, w},
};

const WIDE: f32 = 440.0;
const ROW: f32 = 40.0;
const MOST: usize = 7;
/// What somebody may do in a team's project.
const ROLES: [&str; 4] = ["ADMIN", "READ_WRITE", "EDIT_ONLY", "COMPLETE_ONLY"];

pub fn role(r: &str) -> SharedString {
    match r {
        "CREATOR" => w("Made It"),
        "ADMIN" => w("Everything"),
        "EDIT_ONLY" => w("Edit Tasks"),
        "COMPLETE_ONLY" => w("Complete Tasks"),
        _ => w("Add and Edit"),
    }
}

pub enum Msg {
    Told(Told),
    Invite,
    Role(usize),
    Give(Id, usize),
    Remove(Id),
    Leave,
}

pub struct Share {
    book: Arc<Book>,
    project: Id,
    email: Child<TextField>,
    role: usize,
    /// What the last invitation was for.
    asked: Option<String>,
    scroll: olo_kit::ScrollHandle,
    to: Messenger<Say>,
    _ear: Ear,
}

pub fn open(v: &mut Main, project: Id, cx: &mut Cx<Main>) {
    if v.shown().projects.get(&project).is_none_or(|p| p.inbox || p.archived) {
        return;
    }
    let (to, book) = (cx.messenger(), v.book.clone());
    let name = v.shown().projects.get(&project).map(|p| p.name.clone()).unwrap_or_default();
    panel::open(&mut v.picker, say!("Share {}", name), WIDE, move |cx| {
        let email = text_field(cx, |f| f.name(w("E-mail address")).hint(w("E-mail address")).max_len(254));
        cx.subscribe(&email, |_: &mut Share, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Entered => cx.send(Msg::Invite),
            TextFieldEvent::Changed => cx.invalidate(),
            _ => {}
        });
        email.focus(cx);
        let me = cx.messenger();
        let ear = hub().listen(move |t| _ = me.send(Msg::Told(t)));
        Share { book, project, email, role: 1, asked: None, scroll: olo_kit::ScrollHandle::new(), to, _ear: ear }
    });
}

/// Whether it could be somebody's address: Todoist says the rest.
fn address(text: &str) -> bool {
    let t = text.trim();
    t.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.')) && !t.contains(char::is_whitespace)
}

impl Share {
    fn change(&self, step: Step) {
        self.to.send(Say::Change(step, After::Quiet));
    }

    fn team(&self) -> bool {
        self.book.shown.projects.get(&self.project).is_some_and(|p| p.workspace.is_some())
    }

    /// Whether this person can ask others in and send them away.
    fn may(&self) -> bool {
        !hub().read_only() && self.book.shown.projects.get(&self.project).is_some_and(|p| !p.frozen && p.role.as_deref().is_none_or(|r| matches!(r, "CREATOR" | "ADMIN")))
    }

    fn invite(&mut self, cx: &mut Cx<Self>) {
        let text = self.email.read(cx).text().trim().to_owned();
        if !address(&text) || !self.may() || self.full() {
            return;
        }
        let role = self.team().then(|| ROLES[self.role]);
        self.change(edit::share(&self.project, &text, role));
        self.email.update(cx, |f, cx| f.set_text("", cx));
        self.asked = Some(text);
    }

    fn full(&self) -> bool {
        let w = &self.book.shown;
        w.members_of(&self.project).len() as i64 >= w.limits_of(&self.project).people
    }

    fn maker(&self) -> Option<Id> {
        self.book.shown.projects.get(&self.project).and_then(|p| p.creator.clone())
    }

    fn members(&self) -> Vec<(Person, Arc<Member>)> {
        self.book.shown.members_of(&self.project)
    }

    fn sure(&self, title: SharedString, what: String, verb: SharedString, step: Step, cx: &mut Cx<Self>) {
        let to = self.to.clone();
        open_alert(cx, &title, "warning", &what, &[&w("Cancel"), &verb], move |c, _| {
            if *c == Some(1) {
                to.send(Say::Change(step.clone(), After::Quiet));
            }
        });
    }

    fn person(&self, person: &Person, member: &Member, first: bool, cx: &mut Cx<Self>) -> Element {
        let me = person.id == self.book.shown.user.id;
        let (name, email, invited) = (person.name.clone(), person.email.clone(), member.invited);
        let shown = if name.is_empty() { email.clone() } else { name.clone() };
        let about = match (invited, name.is_empty()) {
            (true, true) => w("Invited").to_string(),
            (true, false) => say!("Invited, {}", email),
            (false, _) => email.clone(),
        };
        let title = if me { say!("{} (you)", shown) } else { shown.clone() };
        let key = style::key((&title, &about));
        let words = canvas(move |g, b| {
            let p = theme::palette();
            let cy = b.center().y;
            marks::person(g, point(b.left() + px(20.0), cy), 24.0, &shown, &title, p.document_background);
            let (x, room) = (b.left() + px(42.0), b.size.width - px(50.0));
            let two = !about.is_empty();
            style::label_fit(g, x, if two { cy - px(8.0) } else { cy }, style::Align::Left, title.clone(), style::PLAIN_SIZE, marks::plain(), style::c(p.document_text), room);
            if two {
                style::label_fit(g, x, cy + px(8.0), style::Align::Left, about.clone(), style::DETAIL_SIZE, marks::plain(), style::secondary_text(&p), room);
            }
            g.agent(olo_kit::agent::Node { role: "ListItem", name: Some(title.clone().into()), value: Some(about.clone().into()), bounds: b, enabled: true, ..Default::default() });
        })
        .paint_key(key)
        .flex_1()
        .min_w_0()
        .h(px(ROW));
        let rule = canvas(move |g, b| {
            if !first {
                let p = theme::palette();
                style::hline(g, b.left(), b.right(), b.top(), marks::rule(&p));
            }
        })
        .paint_key(first as u64)
        .absolute()
        .inset_0();
        let mut row = div().relative().w_full().h(px(ROW)).pr(px(m::STACK)).flex().flex_row().items_center().child(rule).child(words);
        let made = member.role.as_deref() == Some("CREATOR") || self.maker().as_ref() == Some(&person.id);
        if self.team()
            && let Some(r) = &member.role
        {
            let id = person.id.clone();
            row = row.child(if made || me || !self.may() {
                div().flex_shrink_0().child(StringView::new(role(r)).dim(true)).into_element()
            } else {
                let at = ROLES.iter().position(|x| x == r).unwrap_or(1);
                MenuField::new(SharedString::from(format!("role-{id}")), ROLES.iter().map(|r| role(r)).collect(), at)
                    .name(say!("Role of {}", if person.name.is_empty() { &person.email } else { &person.name }))
                    .width(150.0)
                    .on_change(cx.msg_with(move |i: &usize| Msg::Give(id.clone(), *i)))
                    .into_element()
            });
        }
        if !me && !made {
            let id = person.id.clone();
            let who = if person.name.is_empty() { person.email.clone() } else { person.name.clone() };
            row = row.child(tool_for(format!("remove-{id}"), say!("Remove {}…", who), Mark::Cross, cx.msg_with(move |_: &ClickEvent| Msg::Remove(id.clone()))).enabled(self.may()));
        }
        row.into_element()
    }
}

impl View for Share {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Told(Told::Book(b)) => {
                self.book = b;
                self.project = self.book.now(&self.project);
                if !self.book.shown.projects.contains_key(&self.project) {
                    cx.close_window();
                }
            }
            Msg::Told(_) => {}
            Msg::Invite => self.invite(cx),
            Msg::Role(i) => self.role = i.min(ROLES.len() - 1),
            Msg::Give(who, i) => {
                let was = self.members().into_iter().find(|(p, _)| p.id == who).and_then(|(_, m)| m.role.clone());
                self.change(edit::set_role(&self.project, &who, ROLES[i.min(ROLES.len() - 1)], was.as_deref()));
            }
            Msg::Remove(who) => {
                let name = self.book.shown.projects.get(&self.project).map(|p| p.name.clone()).unwrap_or_default();
                if let Some((p, _)) = self.members().into_iter().find(|(p, _)| p.id == who).filter(|_| self.may()) {
                    let who = if p.name.is_empty() { p.email.clone() } else { p.name.clone() };
                    self.sure(w("Remove"), say!("Remove {} from “{}”? Coming back takes a new invitation.", who, name), w("Remove"), edit::unshare(&self.project, &p), cx);
                }
            }
            Msg::Leave => {
                let world = &self.book.shown;
                let Some(p) = world.projects.get(&self.project).filter(|p| p.creator.as_ref() != Some(&world.user.id)) else { return };
                let me = world.person(&world.user.id).unwrap_or_default();
                let step = if p.workspace.is_some() { edit::leave_project(&p.id) } else { edit::unshare(&p.id, &me) };
                self.sure(w("Leave Project"), say!("Leave “{}”? It goes from your list, and coming back takes a new invitation.", p.name), w("Leave"), step, cx);
            }
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command.split_once(':').unwrap_or((command, "")) {
            ("close", _) => cx.close_window(),
            ("invite", who) => {
                if !who.is_empty() {
                    let who = who.to_owned();
                    self.email.update(cx, |f, cx| f.set_text(who, cx));
                }
                self.invite(cx);
            }
            ("remove", who) => cx.send(Msg::Remove(who.into())),
            ("leave", _) => cx.send(Msg::Leave),
            _ => return false,
        }
        cx.invalidate();
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let all = self.members();
        let (may, full, team) = (self.may(), self.full(), self.team());
        let text = self.email.read(cx).text().trim().to_owned();
        let mut col = panel::form(cx);
        self.email.update(cx, |f, cx| f.set_enabled(may && !full, cx));
        let mut line = div().flex().flex_row().items_center().gap(px(m::STACK)).child(div().flex_1().min_w_0().child(TextControl::new(cx, &self.email)));
        if team {
            line = line.child(MenuField::new("role", ROLES.iter().map(|r| role(r)).collect(), self.role).name(w("Role")).width(150.0).enabled(may && !full).on_change(cx.msg_with(|i: &usize| Msg::Role(*i))));
        }
        col = col.child(line.child(Button::new(w("Invite")).id("invite").default(true).enabled(may && !full && address(&text)).on_click(cx.msg_with(|_: &ClickEvent| Msg::Invite))));
        let said = if hub().read_only() {
            w("Read-only. Changes are off.").to_string()
        } else if !may {
            w("Only the project's administrators can invite people.").into()
        } else if full {
            count(self.book.shown.limits_of(&self.project).people.max(0) as usize, "Your plan has room for 1 person in a project.", "Your plan has room for {n} people in a project.")
        } else if let Some(who) = &self.asked {
            say!("Todoist sends {} an e-mail.", who)
        } else {
            w("Todoist sends the invitation by e-mail.").into()
        };
        col = col.child(panel::note(said, false));
        // The people, in a frame of their own.
        let p = theme::palette();
        let mut rows = div().w_full().flex().flex_col();
        for (i, (person, member)) in all.iter().enumerate() {
            rows = rows.child(self.person(person, member, i == 0, cx));
        }
        if all.is_empty() {
            col = col.child(StringView::new(w("Only you are in this project.")).dim(true));
        } else {
            let high = all.len().min(MOST) as f32 * ROW + 4.0;
            col = col.child(div().w_full().h(px(high)).child(ScrollView::new(&self.scroll).auto_hide(true).background(p.document_background).child(rows)));
        }
        let me = &self.book.shown.user.id;
        let others = all.iter().any(|(p, _)| p.id != *me);
        let made = all.iter().any(|(p, m)| p.id == *me && m.role.as_deref() == Some("CREATOR")) || self.maker().as_ref() == Some(me);
        let mut foot = div().mt(px(m::SPACING)).flex().flex_row();
        if others && !made {
            foot = foot.child(Button::new(w("Leave Project…")).id("leave").enabled(!hub().read_only()).on_click(cx.msg_with(|_: &ClickEvent| Msg::Leave)));
        }
        col.child(foot.child(div().flex_1()).child(Button::new(w("Done")).id("done").on_click(cx.listener(|_: &mut Share, _: &ClickEvent, cx| cx.close_window())))).into_element()
    }
}
