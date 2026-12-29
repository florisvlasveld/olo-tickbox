//! A new version, as the windows show it: the line at the foot, and what
//! Check for Updates… answers. `olo-app-update`, which other apps for Olo use
//! too, finds it, checks it and puts it in place. When the program's file has
//! been replaced, from here, by `tickbox --update` or by `install.sh`, a
//! window goes on as the new one.

use std::{path::PathBuf, sync::OnceLock};

use olo_app_update::{Answer, App, Fault, Offer, Release, Step, Stop, Updates};
use olo_kit::{SharedString, WindowCx, widgets::open_alert};
use olo_sync::Mutex;
use tickbox_core::account;

use crate::{
    hub::{Told, hub, seconds},
    panel, say, service,
    words::w,
};

/// The variable with the address of a stand-in for GitHub.
const STANDIN: &str = "TICKBOX_UPDATES_FROM";

/// A test runs, against a stand-in for Todoist on this computer.
pub fn testing() -> bool {
    account::server().starts_with("http://127.0.0.1:")
}

/// Where what is known about new versions is kept. (It is about the program
/// and not about an account, so signing out leaves it.)
pub fn folder() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    state.or_else(|| Some(olo_xdg::home_dir()?.join(".local/state"))).map_or_else(account::data, |s| s.join("tickbox"))
}

pub fn app() -> App {
    // (A test asks the stand-in that it names, and never GitHub.)
    let asks = !testing() || std::env::var_os(STANDIN).is_some_and(|v| !v.is_empty());
    App {
        name: "Tickbox",
        repo: "florisvlasveld/olo-tickbox",
        program: "tickbox",
        id: crate::APP_ID,
        release: asks.then(|| format!("v{}", crate::version())),
        state: folder(),
        largest: 64 << 20,
        unpacked: 512 << 20,
        standin: STANDIN,
        clock: seconds,
    }
}

/// None for a Tickbox that was built from source.
pub fn updates() -> Option<&'static Updates> {
    static UPDATES: OnceLock<Option<Updates>> = OnceLock::new();
    UPDATES.get_or_init(|| Updates::of(app())).as_ref()
}

/// Goes on as the new version once the program's file was replaced. The kit
/// keeps what is open and waits for a form.
pub fn follow() {
    if service::replaced() && service::program().is_some_and(|p| p.is_file()) {
        olo_app_update::restart();
    }
}

/// What this program is doing about a new version. All its windows show it.
#[derive(Clone, PartialEq)]
enum Doing {
    Rest,
    Asking,
    Installing(Release, Step),
    Installed(Release),
    Failed(Release, Fault),
}

struct State {
    doing: Doing,
    /// Numbers what is begun: what an older one says is dropped.
    run: u64,
    stop: Option<Stop>,
}

static STATE: Mutex<State> = Mutex::new(State { doing: Doing::Rest, run: 0, stop: None });

/// Stops what goes on and begins something else. None: an update goes on
/// that this can't end.
fn begin(doing: Doing) -> Option<(u64, Stop)> {
    let mut s = STATE.lock().unwrap();
    let busy = match s.doing {
        Doing::Installing(_, Step::Installing) | Doing::Installed(_) => true,
        // (Stop ends a download, and asking doesn't.)
        Doing::Installing(..) => doing != Doing::Rest,
        _ => false,
    };
    if busy {
        return None;
    }
    let stop = Stop::default();
    if let Some(old) = s.stop.replace(stop.clone()) {
        old.stop();
    }
    s.run += 1;
    s.doing = doing;
    let run = s.run;
    drop(s);
    hub().tell(Told::News);
    Some((run, stop))
}

fn went(run: u64, doing: Doing) -> bool {
    let mut s = STATE.lock().unwrap();
    if s.run != run {
        return false;
    }
    s.doing = doing;
    drop(s);
    hub().tell(Told::News);
    true
}

/// Buttons with their commands.
pub type Buttons = Vec<(SharedString, &'static str)>;

/// What the foot of a window says about a new version, its buttons, and
/// whether it may be left out where they don't fit. What goes on is at the
/// right, as in an alert.
pub fn line() -> Option<(String, Buttons, bool)> {
    let doing = STATE.lock().unwrap().doing.clone();
    Some(match doing {
        Doing::Asking => (w("Asking GitHub…").into(), vec![(w("Stop"), "stop-update")], false),
        Doing::Installing(v, Step::Getting(part)) => (say!("Getting Tickbox {}… {}%", v, part), vec![(w("Stop"), "stop-update")], false),
        Doing::Installing(v, _) => (say!("Installing Tickbox {}…", v), Vec::new(), false),
        Doing::Installed(v) if !olo_app_update::restarts() => (say!("Tickbox {} is installed. Quit Tickbox and start it again.", v), Vec::new(), false),
        Doing::Installed(v) if panel::form_open() => (say!("Tickbox {} is installed. It starts when you close the form.", v), Vec::new(), false),
        Doing::Installed(v) => (say!("Installing Tickbox {}…", v), Vec::new(), false),
        Doing::Failed(v, why) => (say!("Tickbox {} couldn't be installed: {}. Nothing was changed.", v, reason(&why)), vec![(w("Later"), "later-update"), (w("Try Again"), "install-update")], false),
        Doing::Rest => {
            let news = hub().news();
            let page = (w("What's New"), "update-page");
            match news.offer.filter(|_| news.unasked)? {
                Offer::New(v) | Offer::NewerOlo(v) => {
                    let mut buttons = vec![(w("Later"), "later-update"), page];
                    if news.replaces {
                        buttons.push((w("Install"), "install-update"));
                    }
                    (say!("Tickbox {} is available.", v), buttons, true)
                }
            }
        }
    })
}

/// Why there is no new version, as a part of a sentence. (The log has the
/// rest.)
fn reason(why: &Fault) -> String {
    match why {
        Fault::Network(_) => w("GitHub couldn't be reached").into(),
        Fault::Damaged(_) => w("the download was damaged").into(),
        Fault::Contents(_) => w("the archive doesn't hold what it should").into(),
        Fault::WontStart(_) => w("the new version didn't start on this computer").into(),
        Fault::DiskFull(_) => w("the disk is full").into(),
        Fault::CantWrite(folder, _) => say!("it couldn't write to {}", folder),
        Fault::Stopped => String::new(),
    }
}

/// Asks GitHub, whatever is known. `then` hears the answer, unless it was
/// stopped.
pub fn ask(then: impl FnOnce(Result<Answer, Fault>) + Send + 'static) {
    let (Some(u), Some((run, stop))) = (updates(), begin(Doing::Asking)) else { return };
    std::thread::spawn(move || {
        let said = u.ask(&stop);
        hub().read_news();
        if let Err(e) = &said {
            tracing::info!("asking for new versions: {e}");
        }
        if went(run, Doing::Rest) {
            then(said);
        }
    });
}

/// Says in an alert what GitHub answered. `to` does a command of the window.
///
/// Olo looks up what a button of an alert says as if it were English. Most of
/// ours pass through that as they are. French for Install is “Installer”,
/// which is also Olo's English for a program that installs, so Olo gets the
/// English and translates it.
pub fn answer(said: Result<Answer, Fault>, to: impl Fn(&'static str) + 'static, cx: &mut WindowCx) {
    let Some(u) = updates() else { return };
    let title = w("Check for Updates");
    let ok = w("OK");
    match said {
        // (By the answer, and not by the offer: that has nothing for a version
        // that an older Tickbox told of once and for all.)
        Ok(which @ (Answer::New(r) | Answer::Beyond(r))) => {
            let (later, page) = (w("Later"), w("What's New"));
            let mut buttons: Vec<&str> = vec![&later, &page];
            if hub().news().replaces {
                buttons.push("Install");
            }
            open_alert(cx, &title, "info", &say!("Tickbox {} is available.", r), &buttons, move |c, cx| match c {
                Some(0) => to("later-update"),
                Some(1) => open(r),
                Some(2) if matches!(which, Answer::Beyond(_)) => sure(r, cx),
                Some(2) => get(r),
                _ => {}
            });
        }
        Ok(Answer::Newest) => _ = open_alert(cx, &title, "info", &say!("You have the newest Tickbox for your Olo ({}).", u.own()), &[&ok], |_, _| {}),
        Ok(Answer::NotYet(olo)) => {
            _ = open_alert(cx, &title, "info", &say!("There is no Tickbox for Olo {} yet. The one you have was made for Olo {}.", olo, u.own().olo), &[&ok], |_, _| {})
        }
        Err(e) => _ = open_alert(cx, &title, "warning", &say!("Tickbox couldn't look for a new version: {}.", reason(&e)), &[&ok], |_, _| {}),
    }
}

/// Install and Try Again, at the foot of a window.
pub fn install(cx: &mut WindowCx) {
    let failed = if let Doing::Failed(r, _) = &STATE.lock().unwrap().doing { Some(*r) } else { None };
    match (hub().news().offer, failed) {
        // (Who tries again has answered already.)
        (Some(Offer::New(r)), _) | (_, Some(r)) => get(r),
        (Some(Offer::NewerOlo(r)), None) => sure(r, cx),
        (None, None) => {}
    }
}

/// Nothing tells whether the Olo here is the one that `r` was made for: only
/// the person knows. With another one it may not work, so everything but
/// Install is Cancel, also closing the alert from its tab. (Olo finds the
/// button for Escape by the English.)
fn sure(r: Release, cx: &mut WindowCx) {
    let asks = say!("Does your Olo include release {}?", r.olo);
    let why = say!("Tickbox {} is made for it. Tickbox can't tell, because your Olo was built from source. Without that release, Tickbox may not work properly.", r);
    open_alert(cx, &w("Check for Updates"), "warning", &format!("{asks}\n\n{why}"), &["Install", "Cancel"], move |c, _| {
        if *c == Some(0) {
            get(r);
        }
    });
}

/// Gets that version and puts it in place, away from the windows.
fn get(r: Release) {
    let Some(u) = updates() else { return };
    let Some((run, stop)) = begin(Doing::Installing(r, Step::Getting(0))) else { return };
    std::thread::spawn(move || {
        let done = u.prepare(r, &stop, &mut |s| _ = went(run, Doing::Installing(r, s))).and_then(|new| new.place());
        went(
            run,
            match done {
                Ok(()) => Doing::Installed(r),
                Err(Fault::Stopped) => Doing::Rest,
                Err(e) => Doing::Failed(r, e),
            },
        );
    });
}

/// Ends the asking or the download.
pub fn stop() {
    begin(Doing::Rest);
}

/// Its page in the browser.
fn open(r: Release) {
    if let Some(u) = updates() {
        olo_kit::links::open_with_policy(&u.page(r), olo_kit::links::Policy::WebOnly);
    }
}

/// The page of the version that the line tells of.
pub fn page() {
    if let Some(Offer::New(r) | Offer::NewerOlo(r)) = hub().news().offer {
        open(r);
    }
}

/// What [`note`] is still writing.
static NOTES: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());

/// Keeps what the person said to a new version, off the window's thread.
fn note(say: impl FnOnce(&Updates) + Send + 'static) {
    let Some(u) = updates() else { return };
    let writes = std::thread::spawn(move || {
        say(u);
        hub().read_news();
    });
    NOTES.lock().unwrap().push(writes);
}

/// Nothing is said until the next day.
pub fn later() {
    begin(Doing::Rest);
    note(|u| u.later());
}

/// Waits for that before the program ends.
pub fn written() {
    for n in std::mem::take(&mut *NOTES.lock().unwrap()) {
        let _ = n.join();
    }
}
