//! What a program's windows share: the account's copy in memory, one
//! thread that reads and writes it, and one that talks with Todoist.
//!
//! A window hands an edit over with [`Hub::change`]. It is on the disk
//! when the window hears of it, and the sync takes it from there. Every
//! change of the copy, by this program or another, reaches the windows
//! as [`Told::Book`].

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use jiff::Zoned;
use olo_app_update::Offer;
use olo_sync::{Condvar, Mutex};
use tickbox_core::{
    Book, Store,
    account::{self, Account, Refusal},
    command::Command,
    edit::Step,
    net::{Api, Fault},
    store::Trouble,
    sync::{self, Failure},
};

/// After an edit, the sync waits this long for the next one.
const AFTER_EDIT: Duration = Duration::from_secs(1);
/// With a window in front.
const IN_FRONT: Duration = Duration::from_secs(60);
/// A window that comes forward asks Todoist unless it was asked just now.
const FRESH: Duration = Duration::from_secs(10);
/// Another program of ours has the sync: look again.
const BUSY: Duration = Duration::from_secs(3);

/// How the last talk with Todoist went.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Sync {
    #[default]
    Rest,
    Offline,
    /// It can't be reached, or answers with a fault of its own: again at
    /// this time.
    Failing(Instant),
    /// Todoist asked to wait until then (seconds since 1970).
    Wait(i64),
    /// It doesn't know the token any more.
    Token,
    /// The keyring didn't give the token.
    Locked,
    Disk(String),
}

impl Sync {
    /// Whether an edit can't be on its way now.
    pub fn stuck(&self) -> bool {
        *self != Sync::Rest
    }
}

#[derive(Clone)]
pub enum Told {
    Book(Arc<Book>),
    Sync(Sync, bool),
    /// Someone signed in, or out.
    Account(Option<Account>),
    /// A person's picture came.
    Face,
    /// A window saved the settings.
    Settings,
    /// Something is known about new versions, or was said to one.
    News,
}

/// What is known about a newer Tickbox.
#[derive(Clone, Default)]
pub struct News {
    /// What there is to tell, unless it was put off.
    pub offer: Option<Offer>,
    /// The person wants to hear of it without asking.
    pub unasked: bool,
    /// This program can take its place.
    pub replaces: bool,
}

/// Why an edit wasn't made.
#[derive(Debug, Clone, PartialEq)]
pub enum Not {
    ReadOnly,
    SignedOut,
    Store(Trouble),
}

type Ears = Vec<(u64, Arc<dyn Fn(Told) + Send + std::marker::Sync>)>;
type Job = Box<dyn FnOnce(&mut Desk) + Send>;

struct Shared {
    account: Option<Account>,
    book: Arc<Book>,
    loaded: bool,
    sync: Sync,
    running: bool,
    ears: Ears,
    front: usize,
    /// When the next round is due, and whether someone asked for it.
    due: Option<Instant>,
    last: Option<Instant>,
    tries: u32,
    /// The account changed: the next round starts with nothing kept.
    anew: bool,
}

pub struct Hub {
    shared: Mutex<Shared>,
    bell: Condvar,
    jobs: Mutex<mpsc::Sender<Job>>,
    stop: AtomicBool,
    next_ear: AtomicU64,
    /// No round runs by itself: a one-job command, or the service, which
    /// has timers of its own.
    quiet: AtomicBool,
    news: Mutex<News>,
    /// A look for new versions is under way.
    looking: AtomicBool,
}

/// What the store's thread has.
pub struct Desk {
    pub store: Option<Store>,
    pub book: Book,
    /// Why there is no store though someone is signed in.
    trouble: Option<Trouble>,
    watch: Option<olo_kit::watch::Watch>,
}

/// While it lives, its window hears what changes.
pub struct Ear(u64);

impl Drop for Ear {
    fn drop(&mut self) {
        let gone = {
            let mut s = hub().shared.lock().unwrap();
            let at = s.ears.iter().position(|e| e.0 == self.0);
            at.map(|i| s.ears.remove(i))
        };
        drop(gone);
    }
}

/// This program's one hub, started the first time it is asked for.
pub fn hub() -> &'static Hub {
    static HUB: OnceLock<Hub> = OnceLock::new();
    HUB.get_or_init(|| {
        let (jobs, inbox) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("tickbox-store".into())
            .spawn(move || {
                let mut desk = Desk { store: None, book: Book::default(), trouble: None, watch: None };
                while let Ok(job) = inbox.recv() {
                    job(&mut desk);
                }
            })
            .expect("a thread for the store");
        Hub {
            shared: Mutex::new(Shared {
                account: None,
                book: Arc::default(),
                loaded: false,
                sync: Sync::Rest,
                running: false,
                ears: Vec::new(),
                front: 0,
                due: None,
                last: None,
                tries: 0,
                anew: true,
            }),
            bell: Condvar::new(),
            jobs: Mutex::new(jobs),
            stop: AtomicBool::new(false),
            next_ear: AtomicU64::new(1),
            quiet: AtomicBool::new(false),
            news: Mutex::default(),
            looking: AtomicBool::new(false),
        }
    })
}

pub fn now() -> Zoned {
    sync::clock()
}

pub fn seconds() -> i64 {
    now().timestamp().as_second()
}

impl Hub {
    /// Reads who is signed in and their copy, watches both, and starts
    /// the sync.
    pub fn start(&'static self) {
        self.open();
        olo_net::watch();
        olo_net::on_change(|| {
            let h = hub();
            let was = h.shared.lock().unwrap().sync.clone();
            if olo_net::online() && matches!(was, Sync::Offline | Sync::Failing(_)) {
                h.sync_now();
            }
        });
        std::thread::Builder::new().name("tickbox-sync".into()).spawn(move || self.syncing()).expect("a thread for the sync");
        // (Signing in or out, in another of our programs.)
        let folder = account::data();
        let _ = std::fs::create_dir_all(&folder);
        std::mem::forget(olo_kit::watch::watch([account::watched()], move |_| hub().open()));
        std::mem::forget(olo_kit::watch::watch([crate::update::folder().join("updates.json")], move |_| hub().read_news()));
    }

    pub fn news(&self) -> News {
        self.news.lock().unwrap().clone()
    }

    /// Reads what is kept about new versions, and says so to the windows.
    /// Reads files: not for a window's own thread.
    pub fn read_news(&self) {
        let Some(u) = crate::update::updates() else { return };
        let offer = u.offer();
        let replaces = u.prefix().is_some();
        *self.news.lock().unwrap() = News { offer, unasked: crate::win::Settings::shared().updates, replaces };
        self.tell(Told::News);
    }

    /// Asks GitHub whether there is a newer Tickbox, when that is due and the
    /// person wants it (`on`).
    pub fn look_for_news(&'static self, on: bool) {
        let Some(u) = crate::update::updates() else { return };
        if self.looking.swap(true, Ordering::Relaxed) {
            return;
        }
        std::thread::spawn(move || {
            u.wake(on);
            self.read_news();
            self.looking.store(false, Ordering::Relaxed);
        });
    }

    /// Without a sync of its own.
    pub fn start_quietly(&'static self) {
        self.quiet.store(true, Ordering::Relaxed);
        self.open();
    }

    /// Opens the account that is signed in now.
    pub fn open(&'static self) {
        self.job(move |desk| {
            let who = account::current();
            if who.is_some() && desk.store.is_some() && who == self.account() {
                return;
            }
            (desk.store, desk.watch, desk.book) = (None, None, Book::default());
            let mut trouble = None;
            if let Some(a) = &who {
                match a.store() {
                    Ok(store) => {
                        desk.watch = olo_kit::watch::watch([store.marker()], move |_| hub().refresh());
                        match Book::open(&store) {
                            Ok(b) => desk.book = b,
                            Err(e) => trouble = Some(e),
                        }
                        desk.store = Some(store);
                    }
                    Err(e) => trouble = Some(e),
                }
            }
            desk.trouble = trouble.clone();
            {
                let mut s = self.shared.lock().unwrap();
                s.account = who.clone();
                s.anew = true;
                s.loaded = true;
                s.sync = trouble.map_or(Sync::Rest, |t| Sync::Disk(crate::words::disk(&t)));
                s.due = s.account.is_some().then(Instant::now);
            }
            self.bell.notify_all();
            self.tell(Told::Account(who));
            self.publish(desk);
            self.tell_sync();
        });
    }

    fn job(&self, f: impl FnOnce(&mut Desk) + Send + 'static) {
        let _ = self.jobs.lock().unwrap().send(Box::new(f));
    }

    /// Does something with the store on its thread, and shows what
    /// changed.
    pub fn with<T: Send + 'static>(&'static self, f: impl FnOnce(&Store) -> Result<T, Trouble> + Send + 'static, then: impl FnOnce(Result<T, Not>) + Send + 'static) {
        self.job(move |desk| {
            let done = match &desk.store {
                Some(s) => f(s).map_err(Not::Store),
                None => Err(desk.trouble.clone().map_or(Not::SignedOut, Not::Store)),
            };
            self.read(desk);
            then(done);
        });
    }

    fn publish(&self, desk: &Desk) {
        let book = Arc::new(desk.book.clone());
        self.shared.lock().unwrap().book = book.clone();
        crate::faces::know(&book.shown);
        self.tell(Told::Book(book));
    }

    fn read(&self, desk: &mut Desk) {
        if let Some(store) = &desk.store {
            match desk.book.refresh(store) {
                Ok(true) => self.publish(desk),
                Ok(false) => {}
                Err(e) => tracing::warn!("reading the copy: {e}"),
            }
        }
    }

    pub fn refresh(&'static self) {
        self.job(move |desk| self.read(desk));
    }

    /// Writes an edit to the queue. `then` hears of it when it is on the
    /// disk, with its commands as they were written.
    pub fn change(&'static self, step: Step, then: impl FnOnce(Result<Step, Not>) + Send + 'static) {
        if self.read_only() {
            then(Err(Not::ReadOnly));
            return;
        }
        let forward = step.forward.clone();
        self.with(
            move |s| s.enqueue(&forward, sync::now()),
            move |r| {
                if r.is_ok() {
                    self.soon();
                }
                then(r.map(|forward| Step { forward, ..step }));
            },
        );
    }

    /// Shows a place in another way while Read-Only is on: here, and
    /// until the program ends. Nothing is written.
    pub fn look(&'static self, commands: Vec<Command>) {
        self.job(move |desk| {
            desk.book.look(&commands);
            self.publish(desk);
        });
    }

    /// A round after this long, unless one that failed is to be tried
    /// again later anyway.
    pub fn nudge(&self, after: Duration) {
        self.at(Instant::now() + after);
    }

    /// Does something with the store and waits for it: for a program
    /// without a window.
    pub fn wait<T: Send + 'static>(&'static self, f: impl FnOnce(&Store) -> Result<T, Trouble> + Send + 'static) -> Result<T, Not> {
        let (to, from) = mpsc::channel();
        self.with(f, move |r| _ = to.send(r));
        from.recv().unwrap_or(Err(Not::SignedOut))
    }

    /// The last things a program does: what was edited just before its
    /// last window closed still goes to Todoist, when no service is there
    /// to send it.
    pub fn finish(&'static self) {
        if self.wait(|s| s.queue()).is_ok_and(|q| q.iter().any(|q| q.unsent()))
            && !self.read_only()
            && !crate::service::running()
            && let Some(who) = self.account()
        {
            let (to, from) = mpsc::channel();
            std::thread::spawn(move || {
                let mut kept = None;
                _ = to.send(hub().one_round(&who, &mut kept).is_ok());
            });
            _ = from.recv_timeout(Duration::from_secs(10));
        }
    }

    /// Sends what was just written a moment from now.
    pub fn soon(&self) {
        self.at(Instant::now() + AFTER_EDIT);
    }

    pub fn sync_now(&self) {
        {
            let mut s = self.shared.lock().unwrap();
            s.tries = 0;
        }
        self.at(Instant::now());
    }

    fn at(&self, when: Instant) {
        {
            let mut s = self.shared.lock().unwrap();
            // (An edit while Todoist can't be reached doesn't hurry the
            // next try: that would try at every key.)
            if let Sync::Failing(again) = s.sync
                && s.tries > 0
                && when < again
            {
                return;
            }
            s.due = Some(s.due.map_or(when, |d| d.min(when)));
        }
        self.bell.notify_all();
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// A window came to the front, or left it.
    pub fn front(&self, on: bool) {
        let fresh = {
            let mut s = self.shared.lock().unwrap();
            s.front = if on { s.front + 1 } else { s.front.saturating_sub(1) };
            s.last.is_some_and(|l| l.elapsed() < FRESH)
        };
        if on && !fresh {
            self.at(Instant::now());
        }
        self.bell.notify_all();
    }

    pub fn account(&self) -> Option<Account> {
        self.shared.lock().unwrap().account.clone()
    }

    pub fn book(&self) -> Arc<Book> {
        self.shared.lock().unwrap().book.clone()
    }

    /// Whether the copy has been looked for.
    pub fn loaded(&self) -> bool {
        self.shared.lock().unwrap().loaded
    }

    pub fn state(&self) -> (Sync, bool) {
        let s = self.shared.lock().unwrap();
        (s.sync.clone(), s.running)
    }

    pub fn read_only(&self) -> bool {
        self.book().setting("read_only") == Some("1")
    }

    /// Calls `f` with what changes from now on, on another thread: a
    /// window sends itself a message.
    #[must_use]
    pub fn listen(&self, f: impl Fn(Told) + Send + std::marker::Sync + 'static) -> Ear {
        let id = self.next_ear.fetch_add(1, Ordering::Relaxed);
        self.shared.lock().unwrap().ears.push((id, Arc::new(f)));
        Ear(id)
    }

    pub fn faces(&self) {
        self.tell(Told::Face);
    }

    pub fn settings(&self) {
        self.tell(Told::Settings);
    }

    pub fn tell(&self, told: Told) {
        let ears: Vec<_> = self.shared.lock().unwrap().ears.iter().map(|e| e.1.clone()).collect();
        for f in ears {
            f(told.clone());
        }
    }

    fn tell_sync(&self) {
        let (s, r) = self.state();
        self.tell(Told::Sync(s, r));
    }

    /// The sync's own thread: sleeps until a round is due.
    fn syncing(&'static self) {
        let mut kept: Option<(Store, Api)> = None;
        loop {
            let who = {
                let mut s = self.shared.lock().unwrap();
                loop {
                    if s.anew {
                        kept = None;
                        s.anew = false;
                    }
                    let now = Instant::now();
                    match (&s.account, s.due) {
                        (Some(a), Some(due)) if due <= now => {
                            let a = a.clone();
                            s.due = None;
                            s.running = true;
                            break a;
                        }
                        (Some(_), Some(due)) => s = self.bell.wait_timeout(s, due - now).unwrap().0,
                        _ => s = self.bell.wait(s).unwrap(),
                    }
                }
            };
            self.stop.store(false, Ordering::Relaxed);
            self.tell_sync();
            let done = self.one_round(&who, &mut kept);
            self.refresh();
            let next = |s: &Shared| (s.front > 0).then(|| Instant::now() + IN_FRONT);
            {
                let mut s = self.shared.lock().unwrap();
                s.running = false;
                s.last = Some(Instant::now());
                let mut again = None;
                s.sync = match done {
                    Ok(report) => {
                        s.tries = 0;
                        again = if report.again > 0 { Some(Instant::now() + Duration::from_secs(30)) } else { next(&s) };
                        Sync::Rest
                    }
                    Err(Failure::Busy) => {
                        again = Some(Instant::now() + BUSY);
                        s.sync.clone()
                    }
                    Err(Failure::Store(e)) => Sync::Disk(crate::words::disk(&e)),
                    Err(Failure::Net(f)) => match f {
                        Fault::Stopped => Sync::Rest,
                        Fault::Token => {
                            kept = None;
                            Sync::Token
                        }
                        // (The keyring, said this way by `one_round`.)
                        Fault::Guarded(_) => {
                            kept = None;
                            again = next(&s);
                            Sync::Locked
                        }
                        Fault::Wait(n) => {
                            again = Some(Instant::now() + Duration::from_secs(n.max(1) as u64));
                            Sync::Wait(seconds() + n)
                        }
                        Fault::Unreachable(_) if !olo_net::online() => Sync::Offline,
                        f => {
                            tracing::info!("sync: {f}");
                            s.tries += 1;
                            let wait = Duration::from_secs(60 << (s.tries - 1).min(4));
                            again = Some(Instant::now() + wait);
                            Sync::Failing(Instant::now() + wait)
                        }
                    },
                };
                // (An edit made during the round has asked already.)
                s.due = match (s.due, again) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                if s.front == 0 && s.sync == Sync::Rest && s.due.is_none() {
                    s.tries = 0;
                }
            }
            self.tell_sync();
        }
    }

    fn one_round(&self, who: &Account, kept: &mut Option<(Store, Api)>) -> Result<sync::Report, Failure> {
        // (Read-Only may have been turned on or off since.)
        if kept.as_ref().is_some_and(|(s, api)| account::guard(s) != api.guard) {
            *kept = None;
        }
        if kept.is_none() {
            let store = who.store()?;
            let api = who.api(&store).map_err(|r| match r {
                Refusal::Token => Failure::Net(Fault::Token),
                Refusal::Store(t) => Failure::Store(t),
                Refusal::Net(f) => Failure::Net(f),
                Refusal::Locked => Failure::Net(Fault::Guarded("locked".into())),
                Refusal::Another(_) | Refusal::Stopped => Failure::Net(Fault::Stopped),
                Refusal::Keyring(e) => {
                    tracing::warn!("the keyring: {e}");
                    Failure::Net(Fault::Guarded("keyring".into()))
                }
            })?;
            *kept = Some((store, api));
        }
        let (store, api) = kept.as_ref().expect("just made");
        sync::round(store, api, sync::now(), &|| self.stop.load(Ordering::Relaxed))
    }
}

/// A connection for one question to Todoist (older completed tasks, a
/// file), on a worker's own thread.
pub fn ask<T>(f: impl FnOnce(&Store, &Api) -> Result<T, Failure>) -> Result<T, Failure> {
    // (Who is signed in may not have been read yet, and that isn't a
    // token Todoist refused.)
    if !hub().loaded() {
        _ = hub().wait(|_| Ok(()));
    }
    let who = hub().account().ok_or(Failure::Net(Fault::Token))?;
    let store = who.store()?;
    let api = who.api(&store).map_err(|r| match r {
        Refusal::Token => Failure::Net(Fault::Token),
        r => Failure::Net(Fault::Unreachable(format!("{r:?}"))),
    })?;
    f(&store, &api)
}

/// Copies a file into the folder of those that wait to be sent. The name
/// it has there keeps the file's own at its end.
pub fn keep_file(from: &Path) -> Result<(PathBuf, String, i64), String> {
    let who = hub().account().ok_or("signed out")?;
    let store = who.store().map_err(|e| crate::words::disk(&e))?;
    let name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = store.outbox().join(tickbox_core::command::new_id());
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let to = folder.join(&name);
    let size = std::fs::copy(from, &to).map_err(|e| e.to_string())?;
    Ok((to, name, size as i64))
}
