//! `tickbox --service`: rings reminders, tells what others did and keeps
//! the copy in step while no window is open. The session starts it at login, and a window starts
//! it when it isn't there.
//!
//! It sleeps until the next reminder or the next round, on the wall's
//! clock, and is woken when the copy changes, by a notification's button
//! and by the network coming back.

use std::{
    collections::HashMap,
    fs::{File, OpenOptions, TryLockError},
    os::unix::process::CommandExt as _,
    path::PathBuf,
    process::{Command, ExitCode, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use jiff::Timestamp;
use olo_kit::{
    clock::{Alarm, AlarmWaker},
    notify::{Note, NoteEvent, NoteId, NoteKind, Notifier},
};
use olo_sync::Mutex;
use tickbox_core::{
    Id, World, account, edit,
    model::About,
    push,
    remind::{self, Ring},
    sync::Failure,
};

use crate::{
    hub::{Sync, Told, hub, now, seconds},
    marks, say,
    win::{Settings, settings_path},
    words::{self, w},
};

/// The background sync runs this often.
const EVERY: i64 = 3 * 60;
/// While push is on and its line is there.
const SELDOM: i64 = 30 * 60;
/// An edit nobody sent goes after this long: an open window is quicker.
const LEFT: Duration = Duration::from_secs(4);
/// A reminder the notifications didn't take rings again after this long.
const AGAIN: i64 = 30;
/// More than this many missed reminders are one notification.
const FEW: usize = 3;

/// Beside the copy: there is one service for one copy.
fn lock_file() -> PathBuf {
    tickbox_core::account::data().join("service.lock")
}

/// Holds the lock that says a service runs. None while another has it.
fn hold() -> Option<File> {
    let f = OpenOptions::new().create(true).truncate(false).write(true).open(lock_file()).ok()?;
    f.try_lock().ok().map(|()| f)
}

pub fn running() -> bool {
    let Ok(f) = File::open(lock_file()) else { return false };
    matches!(f.try_lock_shared(), Err(TryLockError::WouldBlock))
}

pub fn program() -> Option<PathBuf> {
    // (An update replaced the file: the new one has its old name.)
    let exe = std::env::current_exe().ok()?;
    Some(PathBuf::from(exe.to_string_lossy().trim_end_matches(" (deleted)")))
}

fn login_item() -> Option<PathBuf> {
    Some(olo_xdg::user_config_home()?.join("autostart").join("io.github.florisvlasveld.Tickbox.Service.desktop"))
}

/// Makes sure the service runs now and after each login, when the person
/// wants it and someone is signed in. Not for a window's own thread.
pub fn keep_running() {
    if !Settings::load().background || tickbox_core::account::current().is_none() {
        return;
    }
    let (Some(exe), Some(item)) = (program(), login_item()) else { return };
    let text = format!("[Desktop Entry]\nType=Application\nName=Tickbox reminders\nExec=\"{}\" --service\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n", exe.display());
    if std::fs::read_to_string(&item).ok().as_deref() != Some(&text) {
        if let Some(dir) = item.parent() {
            _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = olo_xdg::replace_file(&item, text.as_bytes()) {
            tracing::warn!("the login item: {e}");
        }
    }
    if running() {
        return;
    }
    let started = Command::new(exe).arg("--service").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    match started {
        Ok(child) => _ = olo_xdg::reap_child(child),
        Err(e) => {
            tracing::warn!("starting the service: {e}");
            return;
        }
    }
    let until = Instant::now() + Duration::from_secs(3);
    while !running() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Signed out, or not wanted: no login item. A service that runs ends by
/// itself.
pub fn forget() {
    if let Some(item) = login_item() {
        _ = std::fs::remove_file(item);
    }
}

/// What a notification is about. One about several opens a place.
#[derive(Clone)]
enum Shown {
    Several(&'static str),
    Ring(Ring),
    Notice(Id),
}

type Showing = Mutex<HashMap<NoteId, Shown>>;

pub fn run() -> ExitCode {
    let Some(held) = hold() else { return ExitCode::SUCCESS };
    let alarm = match Alarm::new() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("tickbox: no timer to remind with: {e}");
            return ExitCode::FAILURE;
        }
    };
    let showing: Arc<Showing> = Arc::default();
    let asked: Arc<Mutex<Vec<(NoteId, String, Shown)>>> = Arc::default();
    let notes = {
        let (showing, asked, waker) = (showing.clone(), asked.clone(), alarm.waker());
        Notifier::with_events("Tickbox", crate::DESKTOP, move |e| match e {
            NoteEvent::Action { id, key, token } => {
                let Some(shown) = showing.lock().unwrap().get(&id).cloned() else { return };
                if matches!(key.as_str(), "show" | "default") {
                    match &shown {
                        Shown::Several(place) => show(place, token),
                        Shown::Ring(r) => show(&r.task, token),
                        Shown::Notice(n) => show(&goes_to(&hub().book().shown, n), token),
                    }
                }
                if !matches!(shown, Shown::Several(_)) {
                    asked.lock().unwrap().push((id, key, shown));
                    waker.wake();
                }
            }
            NoteEvent::Closed { id } => _ = showing.lock().unwrap().remove(&id),
            _ => {}
        })
    };
    let waker = alarm.waker();
    let _ear = hub().listen(move |t| {
        if !matches!(t, Told::Sync(..)) {
            waker.wake();
        }
    });
    let waker = alarm.waker();
    let folder = program().and_then(|p| p.parent().map(PathBuf::from));
    let _watch = olo_kit::watch::watch(folder.into_iter().chain([settings_path()]), move |_| waker.wake());
    hub().start();
    let mut tried = seconds();
    let mut ear: Option<Ear> = None;
    // (On another network the old line would stay silent for ever.)
    let moved: Arc<AtomicBool> = Arc::default();
    olo_net::on_change({
        let (waker, moved) = (alarm.waker(), moved.clone());
        move || {
            moved.store(true, Ordering::Relaxed);
            waker.wake();
        }
    });
    loop {
        if replaced() {
            let Some(exe) = program().filter(|p| p.is_file()) else { return ExitCode::SUCCESS };
            drop(held);
            let e = Command::new(exe).arg("--service").exec();
            eprintln!("tickbox: starting the new version: {e}");
            return ExitCode::FAILURE;
        }
        let settings = Settings::load();
        if !settings.background || hub().loaded() && hub().account().is_none() {
            return ExitCode::SUCCESS;
        }
        olo_kit::words::choose();
        hub().look_for_news(settings.updates);
        let book = hub().book();
        let world = &book.shown;
        for (id, key, shown) in std::mem::take(&mut *asked.lock().unwrap()) {
            match shown {
                Shown::Ring(ring) if !matches!(key.as_str(), "show" | "default") => answer(&notes, &showing, world, id, &key, &ring),
                Shown::Notice(n) => answer_notice(world, &n, &key),
                _ => {}
            }
        }
        // What was completed or deleted meanwhile rings no longer, and
        // what was read is told no longer.
        let over = |s: &Shown| match s {
            Shown::Several(_) => false,
            Shown::Ring(r) => !world.tasks.contains_key(&book.now(&r.task)),
            Shown::Notice(n) => world.notices.get(n).is_none_or(|n| !n.unread),
        };
        let gone: Vec<NoteId> = showing.lock().unwrap().iter().filter(|(_, s)| over(s)).map(|(id, _)| *id).collect();
        for id in gone {
            notes.close(id);
            showing.lock().unwrap().remove(&id);
        }
        let mut next = None;
        if hub().loaded() && settings.reminders {
            next = ring(&notes, &showing, world, book.setting("signed_in"));
        }
        if hub().loaded() {
            let more = tell(&notes, &showing, world, book.setting("signed_in"), &settings);
            next = next.into_iter().chain(more).min();
        }
        let at = seconds();
        let (sync, busy) = hub().state();
        let last = tried.max(book.synced().unwrap_or(0));
        if olo_net::online() && !matches!(sync, Sync::Token | Sync::Offline) {
            let listens = settings.push.then(|| ear.get_or_insert_with(|| Ear::new(alarm.waker())));
            let every = if listens.is_some_and(|e| e.on.load(Ordering::Relaxed)) { SELDOM } else { EVERY };
            if at - last >= every && !busy {
                tried = at;
                hub().nudge(Duration::ZERO);
            }
            let round = tried.max(book.synced().unwrap_or(0)) + every;
            next = Some(next.map_or(round, |n: i64| n.min(round)));
        } else {
            ear = None;
        }
        let anew = moved.swap(false, Ordering::Relaxed) && ear.is_some();
        if anew || !settings.push {
            ear = None;
        }
        if anew && settings.push {
            // (Round again for a new one, at once.)
            next = Some(at);
        }
        if book.unsent() > 0 && !hub().read_only() && sync == Sync::Rest && !busy {
            hub().nudge(LEFT);
        }
        // (The clock may be a test's: the alarm goes by the real one.)
        let real = Timestamp::now().as_second() - seconds();
        alarm.wait(next.map(|n| n.max(at + 1) + real));
    }
}

/// Listens for push on a thread of its own until it is dropped. A message
/// is a reason to sync and nothing else.
struct Ear {
    stop: push::Stop,
    /// The line is there.
    on: Arc<AtomicBool>,
}

impl Ear {
    fn new(waker: AlarmWaker) -> Ear {
        let ear = Ear { stop: push::Stop::default(), on: Arc::default() };
        let (stop, on) = (ear.stop.clone(), ear.on.clone());
        let listens = move || {
            let mut pause = Duration::from_secs(30);
            while !stop.stopped() {
                let begun = Instant::now();
                let asked = crate::hub::ask(|_, api| api.get("user").map_err(Failure::Net)).map(|u| u["websocket_url"].as_str().unwrap_or("").to_owned());
                let ended = match asked {
                    Ok(address) if !address.is_empty() => {
                        on.store(true, Ordering::Relaxed);
                        push::listen(&address, &account::server(), &stop, &mut |_| hub().sync_now()).map_err(|e| e.to_string())
                    }
                    Ok(_) => Err("Todoist gives no push address".into()),
                    Err(e) => Err(format!("{e:?}")),
                };
                if on.swap(false, Ordering::Relaxed) {
                    waker.wake();
                }
                if let Err(e) = ended {
                    tracing::info!("push: {e}");
                }
                // (One that lasted starts again soon. One that doesn't is
                // tried less and less.)
                pause = if begun.elapsed() > Duration::from_secs(600) { Duration::from_secs(30) } else { (pause * 2).min(Duration::from_secs(1800)) };
                stop.wait(pause);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("push".into()).spawn(listens) {
            tracing::warn!("no thread to listen for push: {e}");
        }
        ear
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

/// An update put another file in this one's place, or it was removed.
pub fn replaced() -> bool {
    std::fs::read_link("/proc/self/exe").is_ok_and(|p| p.to_string_lossy().ends_with(" (deleted)"))
}

/// Opens the window on a task or a place.
fn show(what: &str, token: Option<String>) {
    let Some(exe) = program() else { return };
    let mut c = Command::new(exe);
    c.args(["--show", what]);
    if let Some(t) = token {
        c.env("XDG_ACTIVATION_TOKEN", t);
    }
    if let Ok(child) = c.stdin(Stdio::null()).process_group(0).spawn() {
        olo_xdg::reap_child(child);
    }
}

fn answer(notes: &Notifier, showing: &Showing, world: &World, id: NoteId, key: &str, ring: &Ring) {
    let task = hub().book().now(&ring.task);
    let later = |until: i64| {
        let key = ring.key.clone();
        if let Err(e) = hub().wait(move |s| s.set_reminded(&[(key, Some(until))], seconds())) {
            tracing::warn!("putting a reminder off: {e:?}");
        }
        showing.lock().unwrap().remove(&id);
        notes.close(id);
    };
    match key {
        "complete" => {
            if let Some(t) = world.tasks.get(&task) {
                hub().change(edit::complete(world, t), |r| {
                    if let Err(e) = r {
                        tracing::warn!("completing from a reminder: {e:?}");
                    }
                });
            }
            showing.lock().unwrap().remove(&id);
            notes.close(id);
        }
        "snooze" => {
            let Some(t) = world.tasks.get(&task) else { return };
            let note = Note::new(crate::markdown::plain(t.name()))
                .body(w("Remind again:"))
                .icon(crate::ICON)
                .kind(NoteKind::Important)
                .action("10", w("In 10 Minutes"))
                .action("60", w("In 1 Hour"))
                .action("morning", w("Tomorrow Morning"))
                .answers()
                .sticky(true);
            // (With a number of its own. The first one's end can be heard
            // after this one shows, and would end it too.)
            let next = notes.new_id();
            showing.lock().unwrap().insert(next, Shown::Ring(ring.clone()));
            notes.show(Some(next), note);
            showing.lock().unwrap().remove(&id);
            notes.close(id);
        }
        "morning" => later(remind::tomorrow_morning(&now())),
        m => {
            if let Ok(m) = m.parse::<i64>() {
                later(seconds() + m * 60);
            }
        }
    }
}

/// Rings what is due, and says when the next one is.
fn ring(notes: &Notifier, showing: &Showing, world: &World, since: Option<&str>) -> Option<i64> {
    let z = now();
    let shown = match hub().wait(|s| s.reminded()) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("reading the reminders: {e:?}");
            return Some(seconds() + 60);
        }
    };
    let due = remind::now(world, &shown, since.and_then(|s| s.parse().ok()).unwrap_or(0), &z);
    if due.ring.is_empty() {
        return due.next;
    }
    let keys: Vec<String> = due.ring.iter().map(|r| r.key.clone()).collect();
    let again = seconds() + AGAIN;
    if !put(&keys, Some(again)) {
        return Some(seconds() + 60);
    }
    let mut ids = Vec::new();
    let missed = due.ring.iter().filter(|r| seconds() - r.at > 120).count();
    if missed > FEW {
        let titles: Vec<String> = due.ring.iter().rev().filter_map(|r| world.tasks.get(&r.task)).map(|t| crate::markdown::plain(t.name())).take(4).collect();
        let note = Note::new(words::count(due.ring.len(), "1 reminder while you were away", "{n} reminders while you were away"))
            .body(titles.join("\n"))
            .icon(crate::ICON)
            .kind(NoteKind::Important)
            .action("show", w("Show"))
            .shows(["--show".to_owned(), "today".to_owned()])
            .sticky(true);
        ids.push(notes.new_id());
        showing.lock().unwrap().insert(ids[0], Shown::Several("today"));
        notes.show(Some(ids[0]), note);
    }
    for r in due.ring {
        let Some(t) = world.tasks.get(&r.task).filter(|_| missed <= FEW) else { continue };
        let (project, color) = marks::project_of(world, &t.project).unwrap_or_default();
        let when = t.due.as_ref().map(|d| words::due(d, &z)).unwrap_or_default();
        let c = words::COLOURS.iter().find(|x| x.0 == color).map_or([0x80; 3], |x| x.2);
        let note = Note::new(crate::markdown::plain(t.name()))
            .body(if when.is_empty() { project } else { say!("{}, {}", when, project) })
            .icon(crate::ICON)
            .kind(NoteKind::Important)
            .accent(c)
            .action("complete", w("Complete"))
            .action("snooze", w("Snooze…"))
            .action("show", w("Show"))
            .shows(["--show".to_owned(), r.task.to_string()])
            .sticky(true);
        let id = notes.new_id();
        showing.lock().unwrap().insert(id, Shown::Ring(r));
        notes.show(Some(id), note);
        ids.push(id);
    }
    if had(notes, showing, &keys, ids) {
        return due.next;
    }
    Some(due.next.map_or(again, |n| n.min(again)))
}

/// Writes down that these were shown. They are put off first, and shown
/// once the notifications have them: right after login those may not be
/// there yet.
fn put(keys: &[String], until: Option<i64>) -> bool {
    let keys: Vec<_> = keys.iter().map(|k| (k.clone(), until)).collect();
    let r = hub().wait(move |s| s.set_reminded(&keys, seconds()));
    r.inspect_err(|e| tracing::warn!("writing down a notification: {e:?}")).is_ok()
}

/// Whether the notifications took them.
fn had(notes: &Notifier, showing: &Showing, keys: &[String], ids: Vec<NoteId>) -> bool {
    if notes.sync(Duration::from_secs(5)) {
        return put(keys, None);
    }
    for id in ids {
        showing.lock().unwrap().remove(&id);
    }
    false
}

/// What the window opens on for a notice: its task, its project or the
/// comments on that, or the list of notifications.
fn goes_to(world: &World, id: &Id) -> String {
    let Some(n) = world.notices.get(id) else { return "notifications".into() };
    let task = n.task.as_ref().filter(|t| world.tasks.contains_key(*t));
    let project = n.project.as_ref().filter(|p| world.projects.contains_key(*p));
    match (task, project) {
        (Some(id), _) => id.to_string(),
        (None, Some(id)) if n.kind == "note_added" => format!("comments:{id}"),
        (None, Some(id)) => id.to_string(),
        _ => "notifications".into(),
    }
}

/// Tells what others did, and says when to look again.
fn tell(notes: &Notifier, showing: &Showing, world: &World, since: Option<&str>, settings: &Settings) -> Option<i64> {
    let about: Vec<About> = [(About::Comments, settings.comments), (About::Assignments, settings.assignments), (About::Completed, settings.completed), (About::People, settings.people)]
        .into_iter()
        .filter_map(|(a, on)| on.then_some(a))
        .collect();
    if about.is_empty() || world.unread() == 0 {
        return None;
    }
    let shown = match hub().wait(|s| s.reminded()) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("reading what was told: {e:?}");
            return Some(seconds() + 60);
        }
    };
    let (new, next) = remind::notices(world, &shown, since.and_then(|s| s.parse().ok()).unwrap_or(i64::MAX), &about, &now());
    if new.is_empty() {
        return next;
    }
    let keys: Vec<String> = new.iter().map(|n| remind::notice_key(&n.id)).collect();
    let again = seconds() + AGAIN;
    if !put(&keys, Some(again)) {
        return Some(seconds() + 60);
    }
    let mut ids = Vec::new();
    if new.len() > FEW {
        let titles: Vec<String> = new.iter().rev().map(|n| words::notice(world, n).0).take(4).collect();
        let note = Note::new(words::count(new.len(), "1 new notification", "{n} new notifications"))
            .body(titles.join("\n"))
            .icon(crate::ICON)
            .action("show", w("Show"))
            .shows(["--show".to_owned(), "notifications".to_owned()]);
        ids.push(notes.new_id());
        showing.lock().unwrap().insert(ids[0], Shown::Several("notifications"));
        notes.show(Some(ids[0]), note);
    }
    for n in new.iter().filter(|_| new.len() <= FEW) {
        let (title, text) = words::notice(world, n);
        let color = n.project.as_ref().and_then(|p| marks::project_of(world, p)).unwrap_or_default().1;
        let c = words::COLOURS.iter().find(|x| x.0 == color).map_or([0x80; 3], |x| x.2);
        let mut note = Note::new(crate::markdown::plain(&title)).body(crate::markdown::plain(&text)).icon(crate::ICON).kind(NoteKind::Important).accent(c);
        note = if n.invitation.is_some() && !hub().read_only() { note.action("accept", w("Accept")).action("decline", w("Decline")).sticky(true) } else { note.action("show", w("Show")) };
        let id = notes.new_id();
        showing.lock().unwrap().insert(id, Shown::Notice(n.id.clone()));
        notes.show(Some(id), note.shows(["--show".to_owned(), goes_to(world, &n.id)]));
        ids.push(id);
    }
    if had(notes, showing, &keys, ids) { next } else { Some(next.map_or(again, |n| n.min(again))) }
}

/// A notice's button: an invitation is answered, and what was shown is
/// read.
fn answer_notice(world: &World, id: &Id, key: &str) {
    let Some(n) = world.notices.get(id) else { return };
    let step = match key {
        "accept" | "decline" => edit::answer(n, key == "accept"),
        _ => n.unread.then(|| edit::read_notices(std::slice::from_ref(id), false)),
    };
    if let Some(step) = step.filter(|_| !hub().read_only()) {
        hub().change(step, |r| {
            if let Err(e) = r {
                tracing::warn!("answering a notification: {e:?}");
            }
        });
    }
}
