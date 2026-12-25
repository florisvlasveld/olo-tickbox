//! What goes out of the app and comes in: a project as CSV, Todoist's
//! copies of the account, a project's mail address, and paper.

use std::{path::PathBuf, time::Duration};

use olo_kit::{
    ClickEvent, Cx, Element, FocusHandle, IntoElement as _, ParentElement as _, ScrollHandle, SharedString, Styled as _, View, div,
    file_panel::{self, FilePanel, PanelResult},
    metrics as m, px, style, theme,
    widgets::{Button, ScrollView, StringView, open_alert},
};
use olo_print::{Font, Item, Page, Paper, panel::Choice};
use tickbox_core::{
    Id,
    places::{Heading, Place},
    sync::Failure,
    web,
};

use crate::{
    hub::hub,
    list, marks, panel, say,
    win::{Main, Msg as Say},
    words::{self, w},
};

/// The largest CSV file that is read: Todoist takes 300 tasks at a time.
const MOST: u64 = 5 << 20;

pub enum Msg {
    /// A file to read, into a project or into a new one.
    Import(PathBuf, Option<Id>),
    /// Todoist made the tasks: in this new project, if it is one.
    Imported(Result<Option<Id>, String>),
    Export(Id, PathBuf),
    Written(Result<(), String>),
    Print(Choice),
    PrintTo(Choice, PathBuf),
    Printed(Result<(), String>),
    Slow(u32, String),
}

/// What the window is doing with a file, for the line at its foot.
#[derive(Default)]
pub struct Doing {
    run: u32,
    pub said: Option<String>,
}

fn begin(v: &mut Main, said: String, cx: &mut Cx<Main>) {
    v.doing.run += 1;
    let run = v.doing.run;
    cx.after(Duration::from_millis(500), Say::Files(Msg::Slow(run, said)));
}

fn end(v: &mut Main) {
    v.doing.run += 1;
    v.doing.said = None;
}

fn wrong(title: SharedString, why: &str, cx: &mut Cx<Main>) {
    open_alert(cx, &title, "warning", why, &[&w("OK")], |_, _| ());
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// A name for a file: what a project is called, without what a path
/// can't hold.
fn file_name(name: &str, ending: &str) -> String {
    let name: String = name.chars().map(|c| if c == '/' || c.is_control() { '-' } else { c }).take(100).collect();
    format!("{}.{ending}", name.trim_start_matches('.').trim())
}

pub fn message(v: &mut Main, message: Msg, cx: &mut Cx<Main>) {
    match message {
        Msg::Slow(run, said) => {
            if v.doing.run == run {
                v.doing.said = Some(said);
            }
        }
        Msg::Import(path, into) => {
            if v.read_only() {
                return;
            }
            begin(v, w("Todoist is reading the file…").into(), cx);
            cx.work(
                move || {
                    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let size = std::fs::metadata(&path).map_err(|e| say!("The file can't be read: {}", e))?.len();
                    if size > MOST {
                        return Err(w("The file is too large for a list of tasks.").into());
                    }
                    let bytes = std::fs::read(&path).map_err(|e| say!("The file can't be read: {}", e))?;
                    crate::hub::ask(|_, api| web::import(api, &name, &bytes, into.as_deref()).map_err(Failure::Net)).map(|made| made.filter(|_| into.is_none())).map_err(|e| list::trouble(&e))
                },
                |r| Say::Files(Msg::Imported(r)),
            );
        }
        Msg::Imported(r) => {
            end(v);
            match r {
                Ok(made) => {
                    v.expected = made;
                    hub().sync_now();
                }
                Err(why) => wrong(w("Import from CSV"), &why, cx),
            }
        }
        Msg::Export(project, path) => {
            begin(v, w("Todoist is writing the file…").into(), cx);
            cx.work(
                move || {
                    let text = crate::hub::ask(|_, api| web::csv(api, &project, false).map_err(Failure::Net)).map_err(|e| list::trouble(&e))?;
                    olo_xdg::replace_file(&path, text.as_bytes()).map_err(|e| say!("The file can't be written: {}", e))
                },
                |r| Say::Files(Msg::Written(r)),
            );
        }
        Msg::Written(r) => {
            end(v);
            if let Err(why) = r {
                wrong(w("Export as CSV"), &why, cx);
            }
        }
        Msg::Print(choice) => match choice.printer.clone() {
            Some(printer) => {
                let paper = sheet(v);
                begin(v, w("Printing…").into(), cx);
                cx.work(
                    move || {
                        let job = olo_print::ipp::Job { name: paper.title.clone(), copies: choice.copies, media: Some(choice.paper.pwg.into()), pages: None, two_sided: false };
                        olo_print::ipp::print(&printer, &made(&paper, &choice)?, &job).map(|_| ())
                    },
                    |r| Say::Files(Msg::Printed(r)),
                );
            }
            None => {
                let to = cx.messenger();
                let name = file_name(&crate::win::place_name(v, &v.place), "pdf");
                file_panel::show(w("Save as PDF"), FilePanel::save(home(), name).types(&["pdf"]), move |a| {
                    if let PanelResult::Chosen(path) = a.result {
                        to.send(Say::Files(Msg::PrintTo(choice, path)));
                    }
                });
            }
        },
        Msg::PrintTo(choice, path) => {
            let paper = sheet(v);
            cx.work(move || made(&paper, &choice).and_then(|pdf| olo_xdg::replace_file(&path, &pdf).map_err(|e| say!("The file can't be written: {}", e))), |r| Say::Files(Msg::Printed(r)));
        }
        Msg::Printed(r) => {
            end(v);
            if let Err(why) = r {
                wrong(w("Print"), &why, cx);
            }
        }
    }
    cx.invalidate();
}

/// Import from CSV…, into a project or as a new one.
pub fn import(v: &mut Main, into: Option<Id>, path: &str, cx: &mut Cx<Main>) {
    if v.read_only() || v.account.is_none() {
        return;
    }
    let to = cx.messenger();
    if !path.is_empty() {
        to.send(Say::Files(Msg::Import(path.into(), into)));
        return;
    }
    file_panel::show(w("Import from CSV"), FilePanel::open(home()).types(&["csv"]), move |a| {
        if let PanelResult::Chosen(path) = a.result {
            to.send(Say::Files(Msg::Import(path, into)));
        }
    });
}

pub fn export(v: &mut Main, project: Id, path: &str, cx: &mut Cx<Main>) {
    let to = cx.messenger();
    if !path.is_empty() {
        to.send(Say::Files(Msg::Export(project, path.into())));
        return;
    }
    let name = marks::project_of(v.shown(), &project).map(|p| p.0).unwrap_or_default();
    file_panel::show(w("Export as CSV"), FilePanel::save(home(), file_name(&name, "csv")).types(&["csv"]), move |a| {
        if let PanelResult::Chosen(path) = a.result {
            to.send(Say::Files(Msg::Export(project, path)));
        }
    });
}

/// Whether the place holds tasks to put on paper.
pub fn prints(v: &Main) -> bool {
    v.account.is_some()
        && !v.alone
        && v.groups.iter().any(|g| !g.rows.is_empty())
        && !matches!(v.place, Place::Activity | Place::Notices | Place::Labels | Place::Archived | Place::Unsent | Place::Lost)
}

/// Print…: a printer or a PDF. With a path the PDF goes there.
pub fn print(v: &mut Main, path: &str, cx: &mut Cx<Main>) {
    if !prints(v) {
        return;
    }
    let to = cx.messenger();
    if !path.is_empty() {
        let choice = Choice { printer: None, copies: 1, pages: None, paper: olo_print::local_paper() };
        to.send(Say::Files(Msg::PrintTo(choice, path.into())));
        return;
    }
    olo_print::panel::kit::show(olo_print::panel::kit::window_options(w("Print")), None, move |c| {
        if let Some(c) = c {
            to.send(Say::Files(Msg::Print(c)));
        }
    });
}

/// What goes on paper, before it is set on pages.
struct Sheet {
    title: String,
    date: String,
    lines: Vec<Printed>,
}

enum Printed {
    Heading(String),
    Task { depth: usize, ticks: bool, done: bool, title: String, facts: String },
}

fn sheet(v: &Main) -> Sheet {
    let world = v.shown();
    let day = matches!(v.place, Place::Today | Place::Upcoming);
    let elsewhere = !matches!(v.place, Place::Inbox | Place::Project(_));
    let mut lines = Vec::new();
    for g in &v.groups {
        if g.rows.is_empty() {
            continue;
        }
        if g.heading != Heading::Plain {
            lines.push(Printed::Heading(list::heading_words(v, &g.heading)));
        }
        for r in &g.rows {
            let t = &r.task;
            let of = match &g.heading {
                Heading::Day(d) if day => Some(*d),
                _ => None,
            };
            let mut facts = marks::said(&marks::facts(world, t, &v.now, r.kids, false, of, 0, false));
            let project = marks::project_of(world, &t.project).filter(|_| elsewhere).map(|p| p.0);
            for more in [project, marks::whose(world, t)].into_iter().flatten() {
                facts = if facts.is_empty() { more } else { format!("{facts}, {more}") };
            }
            lines.push(Printed::Task { depth: r.depth, ticks: !t.uncompletable(), done: t.checked, title: crate::markdown::plain(t.name()), facts });
        }
    }
    Sheet { title: crate::win::place_name(v, &v.place).to_string(), date: words::day_in_full(v.now.date(), v.now.date()), lines }
}

/// The PDF of the pages that were asked for.
fn made(s: &Sheet, choice: &Choice) -> Result<Vec<u8>, String> {
    let all = pages(s, choice.paper);
    let wanted = match choice.pages {
        Some((a, b)) => all.into_iter().skip(a.saturating_sub(1) as usize).take((b.saturating_sub(a) + 1) as usize).collect(),
        None => all,
    };
    olo_print::pdf(&wanted, &s.title)
}

const MARGIN: f32 = 56.0;
const INK: [u8; 3] = [0, 0, 0];
const GRAY: [u8; 3] = [90, 90, 90];
const RULE: [u8; 3] = [190, 190, 190];

/// Breaks a line where it is too long, between words and in a word that is
/// longer than the line by itself.
fn wrapped(text: &str, size: f32, bold: bool, room: f32) -> Vec<(String, f32)> {
    let font = if bold { marks::bold() } else { marks::plain() };
    let wide = |t: &str| style::text_width_app(t, size, &font);
    let mut out = vec![String::new()];
    for word in text.split_inclusive(char::is_whitespace) {
        let line = out.last_mut().unwrap();
        if wide(&format!("{line}{}", word.trim_end())) <= room {
            line.push_str(word);
            continue;
        }
        if !line.is_empty() {
            out.push(String::new());
        }
        for c in word.chars() {
            let line = out.last_mut().unwrap();
            if !line.is_empty() && !c.is_whitespace() && wide(&format!("{line}{c}")) > room {
                out.push(String::new());
            }
            out.last_mut().unwrap().push(c);
        }
    }
    out.into_iter()
        .map(|l| {
            let l = l.trim_end().to_owned();
            let w = wide(&l);
            (l, w)
        })
        .collect()
}

fn pages(s: &Sheet, paper: Paper) -> Vec<Page> {
    let family = marks::plain().family.to_string();
    let font = |bold: bool| Font { family: family.clone(), bold, italic: false, mono: false };
    let text =
        |x: f32, y: f32, (t, width): (String, f32), size: f32, bold: bool, color: [u8; 3], strike: bool| Item::Text { x, y, text: t, font: font(bold), size, color, width, underline: false, strike };
    let (right, bottom) = (paper.width - MARGIN, paper.height - MARGIN);
    let blank = || Page { width: paper.width, height: paper.height, items: Vec::new() };
    let mut all = vec![blank()];
    let mut y = MARGIN + 16.0;
    let title = wrapped(&s.title, 18.0, true, right - MARGIN - 150.0);
    let date = wrapped(&s.date, 9.0, false, 150.0).remove(0);
    all[0].items.push(text(right - date.1, y, date, 9.0, false, GRAY, false));
    for l in title {
        all[0].items.push(text(MARGIN, y, l, 18.0, true, INK, false));
        y += 22.0;
    }
    y += 6.0;
    for (i, line) in s.lines.iter().enumerate() {
        match line {
            Printed::Heading(h) => {
                // (With a first task under it on the same page.)
                if y + 60.0 > bottom {
                    all.push(blank());
                    y = MARGIN + 12.0;
                } else if i > 0 {
                    y += 14.0;
                }
                let page = all.last_mut().unwrap();
                for l in wrapped(h, 11.0, true, right - MARGIN) {
                    page.items.push(text(MARGIN, y, l, 11.0, true, INK, false));
                    y += 14.0;
                }
                page.items.push(Item::Line { from: (MARGIN, y - 9.0), to: (right, y - 9.0), width: 0.5, color: RULE });
                y += 8.0;
            }
            Printed::Task { depth, ticks, done, title, facts } => {
                let left = MARGIN + 16.0 * (*depth).min(8) as f32;
                let x = left + 16.0;
                let lines = wrapped(title, 10.0, false, right - x);
                let facts = if facts.is_empty() { Vec::new() } else { wrapped(facts, 8.0, false, right - x) };
                let high = lines.len() as f32 * 13.0 + facts.len() as f32 * 10.0 + 5.0;
                if y + high - 13.0 > bottom && y > MARGIN + 12.0 {
                    all.push(blank());
                    y = MARGIN + 12.0;
                }
                let page = all.last_mut().unwrap();
                // (A box to tick with a pen.)
                let (a, b, c, d) = ((left, y - 8.0), (left + 9.0, y - 8.0), (left + 9.0, y + 1.0), (left, y + 1.0));
                for (from, to) in [(a, b), (b, c), (c, d), (d, a)].into_iter().filter(|_| *ticks) {
                    page.items.push(Item::Line { from, to, width: 0.7, color: GRAY });
                }
                if *done {
                    page.items.push(Item::Line { from: (left + 2.0, y - 3.5), to: (left + 4.0, y - 1.0), width: 1.0, color: INK });
                    page.items.push(Item::Line { from: (left + 4.0, y - 1.0), to: (left + 7.5, y - 6.5), width: 1.0, color: INK });
                }
                for l in lines {
                    page.items.push(text(x, y, l, 10.0, false, if *done { GRAY } else { INK }, *done));
                    y += 13.0;
                }
                y -= 1.0;
                for l in facts {
                    page.items.push(text(x, y, l, 8.0, false, GRAY, false));
                    y += 10.0;
                }
                y += 6.0;
            }
        }
    }
    let n = all.len();
    if n > 1 {
        for (i, page) in all.iter_mut().enumerate() {
            let said = wrapped(&say!("{} of {}", i + 1, n), 8.0, false, 100.0).remove(0);
            page.items.push(text(right - said.1, paper.height - MARGIN + 22.0, said, 8.0, false, GRAY, false));
        }
    }
    all
}

/// The copies Todoist keeps of the account.
pub struct Backups {
    frame: FocusHandle,
    all: Option<Result<Vec<(String, String)>, String>>,
    saving: Option<String>,
    trouble: Option<String>,
    scroll: ScrollHandle,
}

pub enum BackupMsg {
    All(Result<Vec<(String, String)>, String>),
    Save(usize),
    To(String, PathBuf),
    Saved(Result<(), String>),
}

pub fn backups(v: &mut Main, _: &mut Cx<Main>) {
    if v.account.is_none() {
        return;
    }
    panel::open(&mut v.picker, w("Backups"), 380.0, |cx| {
        cx.work(|| crate::hub::ask(|_, api| web::backups(api).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), BackupMsg::All);
        Backups { frame: FocusHandle::new(), all: None, saving: None, trouble: None, scroll: ScrollHandle::new() }
    });
}

/// “23 December at 02:06” of “2026-12-23 02:06”.
fn made_at(version: &str) -> String {
    let now = crate::hub::now();
    match jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", version) {
        Ok(d) => format!("{} {}", words::day(d.date(), now.date()), words::time(d.time())),
        Err(_) => version.to_owned(),
    }
}

impl View for Backups {
    type Message = BackupMsg;

    fn message(&mut self, message: BackupMsg, cx: &mut Cx<Self>) {
        match message {
            BackupMsg::All(r) => self.all = Some(r),
            BackupMsg::Save(i) => {
                let Some((version, url)) = self.all.as_ref().and_then(|r| r.as_ref().ok()).and_then(|a| a.get(i)).cloned() else { return };
                let to = cx.messenger();
                let name = file_name(&format!("Todoist {}", version.replace(':', ".")), "zip");
                file_panel::show(w("Save Backup"), FilePanel::save(home(), name), move |a| {
                    if let PanelResult::Chosen(path) = a.result {
                        to.send(BackupMsg::To(url, path));
                    }
                });
            }
            BackupMsg::To(url, path) => {
                (self.saving, self.trouble) = (Some(url.clone()), None);
                cx.work(move || crate::hub::ask(|_, api| api.download(&url, &path, &|_, _| true).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), BackupMsg::Saved);
            }
            BackupMsg::Saved(r) => (self.saving, self.trouble) = (None, r.err()),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command.split_once(':').unwrap_or((command, "")) {
            ("close", _) => cx.close_window(),
            ("save", path) => {
                let Some(Ok(all)) = &self.all else { return false };
                let Some((_, url)) = all.first().cloned() else { return false };
                cx.send(BackupMsg::To(url, path.into()));
            }
            _ => return false,
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let mut col = panel::bare_form(&self.frame, cx).child(panel::note(w("Todoist makes a copy of your account each day. A copy is a ZIP file with a CSV file for each project."), false));
        match &self.all {
            None => col = col.child(StringView::new(w("Asking Todoist…")).dim(true)),
            Some(Err(why)) => col = col.child(panel::note(why.clone(), true)),
            Some(Ok(all)) if all.is_empty() => col = col.child(StringView::new(w("Todoist has no copies yet.")).dim(true)),
            Some(Ok(all)) => {
                let mut rows = div().w_full().flex().flex_col();
                for (i, (version, url)) in all.iter().enumerate() {
                    let busy = self.saving.as_ref() == Some(url);
                    let button = Button::new(if busy { w("Saving…") } else { w("Save…") }).id(SharedString::from(format!("save-{i}"))).small().enabled(self.saving.is_none());
                    rows = rows.child(
                        div()
                            .w_full()
                            .h(px(32.0))
                            .px(px(m::STACK))
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(div().flex_1().min_w_0().child(StringView::new(made_at(version)).cut(true)))
                            .child(button.on_click(cx.msg_with(move |_: &ClickEvent| BackupMsg::Save(i)))),
                    );
                }
                let high = all.len().min(8) as f32 * 32.0 + 4.0;
                col = col.child(div().w_full().h(px(high)).child(ScrollView::new(&self.scroll).auto_hide(true).background(p.document_background).child(rows)));
            }
        }
        if let Some(t) = &self.trouble {
            col = col.child(panel::note(t.clone(), true));
        }
        col.child(div().mt(px(m::SPACING)).flex().justify_end().child(Button::new(w("Done")).id("done").default(true).on_click(cx.listener(|_: &mut Self, _: &ClickEvent, cx| cx.close_window()))))
            .into_element()
    }
}

/// The address that mail is sent to for it to become a task.
pub struct Mail {
    frame: FocusHandle,
    project: Id,
    name: String,
    address: Option<Result<String, String>>,
    gone: bool,
}

pub enum MailMsg {
    Has(Result<String, String>),
    Remove,
    Removed(Result<(), String>),
}

pub fn mail(v: &mut Main, project: Id, _: &mut Cx<Main>) {
    let Some((name, _)) = marks::project_of(v.shown(), &project).filter(|_| !v.read_only()) else { return };
    panel::open(&mut v.picker, w("Mail to a Project"), 420.0, move |cx| {
        let id = project.clone();
        cx.work(move || crate::hub::ask(|_, api| web::address(api, "project", &id, &id).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), MailMsg::Has);
        Mail { frame: FocusHandle::new(), project, name, address: None, gone: false }
    });
}

impl View for Mail {
    type Message = MailMsg;

    fn message(&mut self, message: MailMsg, cx: &mut Cx<Self>) {
        match message {
            MailMsg::Has(r) => self.address = Some(r),
            MailMsg::Remove => {
                let id = self.project.clone();
                cx.work(move || crate::hub::ask(|_, api| web::drop_address(api, "project", &id, &id).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), MailMsg::Removed);
            }
            MailMsg::Removed(Ok(())) => self.gone = true,
            MailMsg::Removed(Err(why)) => self.address = Some(Err(why)),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "close" => cx.close_window(),
            "copy" => match &self.address {
                Some(Ok(a)) => crate::view::copy(a.clone()),
                _ => return false,
            },
            "remove" => cx.send(MailMsg::Remove),
            _ => return false,
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let mut col = panel::bare_form(&self.frame, cx);
        let has = matches!(&self.address, Some(Ok(_))) && !self.gone;
        col = match &self.address {
            _ if self.gone => col.child(StringView::new(w("The address is removed. Mail to it no longer arrives.")).wrap(true)),
            None => col.child(StringView::new(w("Asking Todoist…")).dim(true)),
            Some(Err(why)) => col.child(panel::note(why.clone(), true)),
            Some(Ok(a)) => {
                col.child(StringView::new(say!("Mail to this address becomes a task in “{}”. The subject is its title.", self.name)).wrap(true)).child(StringView::new(a.clone()).bold(true).wrap(true))
            }
        };
        let mut foot = div().mt(px(m::SPACING)).flex().flex_row().gap(px(m::SPACING));
        if has {
            foot = foot.child(Button::new(w("Remove Address")).id("remove").on_click(cx.msg_with(|_: &ClickEvent| MailMsg::Remove)));
        }
        foot = foot.child(div().flex_1());
        if let Some(Ok(a)) = self.address.clone().filter(|_| has) {
            foot = foot.child(Button::new(w("Copy")).id("copy").on_click(move |_: &ClickEvent, _| crate::view::copy(a.clone())));
        }
        col.child(foot.child(Button::new(w("Done")).id("done").default(true).on_click(cx.listener(|_: &mut Self, _: &ClickEvent, cx| cx.close_window())))).into_element()
    }
}
