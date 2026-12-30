//! The main window: the sidebar and a place, with a task over them when
//! one is open. A task's own window is the same view with only its card
//! ([`Main::alone`]), so each command works in both.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use jiff::{Zoned, civil::Date};
use olo_kit::{
    Bounds, Child, Cx, Element, FocusHandle, KeyDownEvent, Menu, Modifiers, Pixels, ScrollHandle, View, WindowCx, WindowHandle, WindowOptions,
    due::Due as Alarm,
    open_window, px,
    widgets::{SidePane, TextField, TextFieldEvent, open_alert, text_field},
};
use olo_sync::Mutex;
use serde::{Deserialize, Serialize};
use tickbox_core::{
    Book, Command, Id, World,
    account::Account,
    command,
    edit::{self, Back, History, New, Step},
    look::{Layout, Only},
    model::{Due, Task, Tint},
    places::{self, By, Counts, Group, Heading, Look, Place, Sort},
    quick::{self, Meant, Quick},
    store::Trouble,
    when::{self, Context, plus},
};

use crate::{
    acts::{self, Act},
    board, card,
    card::Card,
    hub::{Ear, Not, Sync, Told, hub, now},
    list::{self, Line},
    lit,
    motion::{self, Here, Slide, Tick},
    quick::SavedTitle,
    say, side,
    sizes::{self, Sizes, Spacing, sized},
    words::{self, count, w},
};

pub const HEADER: f32 = 46.0;
pub const MIN: (f32, f32) = (346.0, 220.0);
/// How long what a letter opened may take to get the keyboard. After that it
/// isn't coming.
const AHEAD: Duration = Duration::from_secs(5);

/// What a key alone does, as in Todoist. None: with ⇧ or without. The first
/// one of a command is the one that Quick Find shows.
const SINGLE: [(&str, Option<bool>, &str); 25] = [
    ("e", Some(false), "complete"),
    ("space", None, "complete"),
    ("f2", None, "rename"),
    ("delete", None, "delete"),
    ("backspace", None, "delete"),
    ("q", Some(false), "quick-add"),
    ("a", Some(false), "new"),
    ("/", None, "quick-find"),
    ("f", Some(false), "quick-find"),
    ("?", None, "shortcuts"),
    ("t", Some(false), "date"),
    ("t", Some(true), "day:none"),
    ("d", Some(false), "deadline"),
    ("y", Some(false), "priority"),
    ("1", Some(false), "priority:1"),
    ("2", Some(false), "priority:2"),
    ("3", Some(false), "priority:3"),
    ("4", Some(false), "priority:4"),
    ("l", Some(false), "labels"),
    ("v", Some(false), "move"),
    ("c", Some(false), "comment"),
    ("s", Some(false), "new-section"),
    ("m", Some(false), "sidebar"),
    ("v", Some(true), "layout"),
    ("r", Some(true), "assign"),
];
/// And what it does after a G.
const AFTER_G: [(&str, &str); 9] = [
    ("i", "place:inbox"),
    ("t", "place:today"),
    ("u", "place:upcoming"),
    ("v", "place:labels"),
    ("a", "place:activity"),
    ("n", "place:notifications"),
    ("p", "quick-find:#"),
    ("l", "quick-find:@"),
    ("/", "quick-find:/"),
];

/// The key alone that does a command, as the window with the single keys
/// writes it.
pub fn letter_of(command: &str) -> Option<String> {
    if let Some((k, _)) = AFTER_G.iter().find(|(_, c)| *c == command) {
        return Some(format!("G {}", k.to_uppercase()));
    }
    let (k, shift, _) = SINGLE.iter().find(|(k, _, c)| *c == command && k.len() == 1)?;
    Some(format!("{}{}", if *shift == Some(true) { "⇧" } else { "" }, k.to_uppercase()))
}

/// What this computer keeps about the windows. Everything about tasks is
/// in Todoist.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sidebar: bool,
    pub sidebar_width: Option<f32>,
    /// How many tasks a place has stands beside it there.
    pub sidebar_counts: bool,
    /// The headings folded in the sidebar.
    pub folded: Vec<String>,
    /// Reminders and the sync go on with no window open.
    pub background: bool,
    pub reminders: bool,
    /// What others did is told with a notification.
    pub comments: bool,
    pub assignments: bool,
    pub completed: bool,
    pub people: bool,
    /// The service listens on Todoist's push address, which Todoist
    /// doesn't document. No window sets it: it is off until one
    /// connection has shown what comes.
    pub push: bool,
    /// What is to be planned stands beside a calendar.
    pub plan: bool,
    /// A title's size in points, and the room rows have. (A word, not an
    /// enum: one that a later version writes costs nothing here.)
    pub text_size: u8,
    pub spacing: String,
    /// Rows make room for each other, and a circle fills.
    pub animations: bool,
    /// GitHub is asked once a day whether there is a newer Tickbox.
    pub updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            sidebar: true,
            sidebar_width: None,
            sidebar_counts: true,
            folded: Vec::new(),
            background: true,
            reminders: true,
            comments: true,
            assignments: true,
            completed: false,
            people: true,
            push: false,
            text_size: sizes::USUAL_TEXT,
            spacing: Spacing::Standard.word().into(),
            animations: true,
            updates: true,
            plan: false,
        }
    }
}

pub fn settings_path() -> PathBuf {
    olo_xdg::user_config_home().unwrap_or_else(|| PathBuf::from("/nonexistent")).join("tickbox").join("settings.json")
}

impl Settings {
    /// What there can be notifications for: its word, its name, whether
    /// it is on.
    pub fn told(&self) -> [(&'static str, olo_kit::SharedString, bool); 5] {
        [
            ("reminders", w("Reminders"), self.reminders),
            ("comments", w("Comments"), self.comments),
            ("assignments", w("Tasks given to you"), self.assignments),
            ("completed", w("Completed tasks"), self.completed),
            ("people", w("Invitations"), self.people),
        ]
    }

    pub fn tell(&mut self, word: &str, on: bool) -> bool {
        let which = match word {
            "reminders" => &mut self.reminders,
            "comments" => &mut self.comments,
            "assignments" => &mut self.assignments,
            "completed" => &mut self.completed,
            "people" => &mut self.people,
            _ => return false,
        };
        *which = on;
        true
    }

    fn sizes(&self) -> Sizes {
        Sizes::new(self.text_size, Spacing::of(&self.spacing).unwrap_or(Spacing::Standard))
    }

    /// As the file has them.
    pub fn load() -> Settings {
        olo_kit::store::load(&settings_path()).unwrap_or_default()
    }

    /// As this program's windows have them: what one of them saves, the
    /// others have at once ([`Told::Settings`]), or the next one that saves
    /// would put its old ones back.
    pub fn shared() -> Settings {
        SHARED.lock().unwrap().get_or_insert_with(Settings::load).clone()
    }

    fn save(&self) {
        *SHARED.lock().unwrap() = Some(self.clone());
        olo_kit::store::save(settings_path(), self);
        hub().settings();
    }
}

static SHARED: Mutex<Option<Settings>> = Mutex::new(None);

/// Which title is typed in. In a card it can be both.
#[derive(Clone, Copy)]
pub enum Which {
    /// That of a task: the open one, or in its row.
    Own,
    /// That of a new subtask, in the card of its task.
    Subtask,
}

/// What follows once an edit is on the disk.
#[derive(Debug, Clone, PartialEq)]
pub enum After {
    /// It goes in this window's Undo.
    Step,
    /// It doesn't (a fold).
    Quiet,
    /// It is chosen in the list.
    Show(Id),
    /// It was typed in the new-task line.
    Added(Id),
    /// Several lines were pasted there.
    Lines,
    /// The comment field empties, but for what was typed since.
    Said(card::Of, String),
    /// It was typed in the subtask line of this task.
    Subtask(Id, String, SavedTitle),
    Place(Place),
}

pub enum Msg {
    Told(Told),
    /// What GitHub answered to Check for Updates….
    Newer(Result<olo_app_update::Answer, olo_app_update::Fault>),
    Made(Result<Step, Not>, After),
    Act(Vec<Id>, Act),
    Change(Step, After),
    Go(Place),
    Open(Id),
    Command(String),
    /// Chosen in Quick Find, which is on its way out.
    Found(String),
    /// The keyboard didn't come back from it.
    FoundLate,
    EntryChanged,
    EntryEntered,
    AddLines(Vec<String>),
    SearchChanged,
    Pasted(String),
    Older(u64, Result<list::Older, String>),
    Log(u32, crate::log::Page),
    Files(crate::files::Msg),
    Card(card::Msg),
    Cheer(crate::cheer::Msg),
    Tick,
    Again,
}

/// Where the line for a new task stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    End(Heading),
    Before(Id),
    After(Id),
    Under(Id),
    /// A day of the calendar, or from a minute of it for so many.
    Slot(Date, Option<(i32, i64)>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Adding {
    pub at: Spot,
    /// What the place gives a task made there.
    pub into: New,
}

/// A line that was entered and isn't on the disk yet.
struct Entered {
    id: Id,
    line: String,
    meant: Meant,
    at: Adding,
    step: Step,
}

pub struct Main {
    pub book: Arc<Book>,
    /// What the list shows: the book, with what was completed a moment
    /// ago still in its place.
    pub world: Arc<World>,
    pub account: Option<Account>,
    pub loaded: bool,
    pub sync: Sync,
    pub running: bool,
    pub now: Zoned,
    pub counts: Counts,
    pub settings: Settings,
    /// Those this window was last laid out in.
    sizes: Sizes,
    /// What the words in it are written in.
    spoken: (&'static str, bool),
    pub pane: SidePane,
    pub side: side::State,

    pub place: Place,
    back: Vec<Place>,
    forward: Vec<Place>,
    /// The first day Upcoming shows.
    pub from: Option<Date>,
    pub groups: Vec<Group>,
    pub lines: Vec<Line>,
    /// A row of them has somebody's letter.
    pub lines_have_people: bool,
    /// The most that one of them counts.
    pub lines_count_to: usize,
    /// Where each begins, and last where they end, once nothing moves.
    pub tops: Rc<[f32]>,
    /// The lines on their way there.
    pub slide: Option<Slide<Line>>,
    /// The place they were last laid out for, and its layout.
    pub laid: Option<(Place, Layout)>,
    /// An edit was made here a moment ago: what it moves is shown moving.
    pub here: Here,
    pub scale: f32,
    pub scroll: ScrollHandle,
    pub on: Option<Id>,
    pub chosen: Vec<Id>,
    /// Where a run of chosen rows begins.
    anchor: Option<Id>,
    pub lingering: HashMap<Id, (Instant, Arc<Task>)>,
    /// When a task was completed here, for its circle.
    pub ticked: HashMap<Id, Instant>,
    /// The task that is lit to say where it is, and since when.
    pub lit: Option<(Id, Instant)>,
    pub cheer: crate::cheer::State,
    pub sweep: crate::sweep::Sweep,
    /// Folded here only: with Read-Only on, a fold isn't sent.
    pub folds: HashMap<Id, bool>,
    /// The tasks whose subtasks show under them in this window, on a card
    /// and where each task stands by itself.
    pub opened: HashSet<Id>,
    /// Which of the rows, counted from the top, has the keyboard: the same
    /// task may be there twice.
    pub on_row: usize,
    pub hover: Option<usize>,
    /// The pointer is on that row's circle.
    pub on_circle: bool,
    /// Or on this part of its second line.
    pub on_part: Option<crate::marks::Part>,
    /// The room at each side of a list that is narrower than the window.
    pub margin: f32,
    /// Where the button Display is.
    pub display_at: crate::panel::Seen,
    /// What was pressed for the command that runs now: its panel hangs
    /// there.
    pub pressed_at: Option<Bounds<Pixels>>,
    pub drag: Option<list::Drag>,
    pub dropped: Option<list::Dropped>,
    pub older: list::Reaching,
    pub log: crate::log::Log,
    pub found_done: bool,
    pub board: board::State,
    pub cal: crate::cal::State,
    pub table: crate::table::State,

    pub entry: Child<TextField>,
    pub adding: Option<Adding>,
    pub typed: Quick,
    /// The task that was made of the line last.
    pub typed_in: Option<Id>,
    /// The lines on their way to the disk.
    entered: Vec<Entered>,
    /// What was said of the line's words.
    meant: Meant,
    pub search: Child<TextField>,
    pub renaming: Option<(Id, crate::quick::Title)>,

    pub card: Option<Card>,
    /// When a card rose over the list, or went from it.
    pub rose: Option<Instant>,
    pub went: Option<Instant>,
    /// A task's own window.
    pub alone: bool,

    pub history: History,
    pub focus: FocusHandle,
    /// Whether the list has the keyboard: its selection is brighter.
    pub focused: bool,
    /// The names offered under the new-task line.
    pub names: Option<crate::quick::Suggest>,
    /// Whether that line is wider than its field.
    over: lit::Over,
    /// Closes the panel or form that is open.
    pub picker: Option<crate::panel::Closer>,
    pub account_window: Option<Box<dyn Fn() -> bool>>,
    /// The windows there is one of, by their names: each comes to the
    /// front, or says that it closed.
    windows: HashMap<&'static str, Box<dyn Fn() -> bool>>,
    /// What is being read, written or printed.
    pub doing: crate::files::Doing,
    /// A project Todoist made, to go to when the sync brings it.
    pub expected: Option<Id>,
    /// What was looked at in this window, the last one first, for Quick
    /// Find. And whether that is still to be written down.
    pub recent: Vec<String>,
    pub recent_new: bool,
    /// What was chosen in Quick Find, until this window has the keyboard: a
    /// panel hangs at its task only then.
    found: Option<String>,
    g: Option<Instant>,
    /// When a letter opened a window that hasn't the keyboard yet.
    opening: Option<Instant>,
    alarm: Alarm,
    active: bool,
    /// The service that rings reminders: None until it was looked for.
    pub service: Option<bool>,
    _ear: Ear,
    /// What it was before an upgrade, or was asked to open, until the
    /// copy is read.
    starting: Option<(Saved, Option<Id>)>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Saved {
    place: String,
    on: Option<String>,
    chosen: Vec<String>,
    entry: String,
    #[serde(flatten)]
    meant: Meant,
    adding: Option<String>,
    card: Option<card::Saved>,
    alone: bool,
    title: String,
    /// The day the person went to, in Upcoming or a calendar.
    from: Option<String>,
    history: serde_json::Value,
    /// The tasks whose subtasks show.
    opened: Vec<String>,
}

/// What each window keeps while the app becomes a newer one.
#[derive(Serialize, Deserialize)]
pub enum Kept {
    Main(Box<Saved>),
    QuickAdd(crate::quick::Saved),
}

/// A place as one word, for commands and for coming back to it.
pub fn place_word(p: &Place) -> String {
    match p {
        Place::Inbox => "inbox".into(),
        Place::Today => "today".into(),
        Place::Upcoming => "upcoming".into(),
        Place::Labels => "labels".into(),
        Place::Completed => "completed".into(),
        Place::Archived => "archived".into(),
        Place::Unsent => "unsent".into(),
        Place::Lost => "lost".into(),
        Place::Project(id) => format!("project:{id}"),
        Place::Label(n) => format!("label:{n}"),
        Place::Search(t) => format!("search:{t}"),
        Place::Filter(id) => format!("filter:{id}"),
        Place::Mine => "mine".into(),
        Place::Activity => "activity".into(),
        Place::Notices => "notifications".into(),
    }
}

/// A heading as one word, for the command that adds a task under it.
pub fn heading_word(h: &Heading) -> String {
    let day = |d: &Option<Date>| d.map_or_else(|| "none".into(), |d| d.to_string());
    match h {
        Heading::Section(id) => id.to_string(),
        Heading::Day(d) => d.to_string(),
        Heading::NoDate => "no-date".into(),
        Heading::Added(d) => format!("added-{d}"),
        Heading::Deadline(d) => format!("deadline-{}", day(d)),
        Heading::Priority(p) => format!("p{p}"),
        Heading::Label(l) => format!("@{}", l.as_deref().unwrap_or("")),
        Heading::Who(w) => format!("+{}", w.as_deref().unwrap_or("")),
        Heading::In(p) => format!("#{p}"),
        Heading::Query(t) => format!("={t}"),
        _ => String::new(),
    }
}

/// The place a word names: one of the above, or a project's or label's
/// name.
pub fn place_of(word: &str, world: &World) -> Option<Place> {
    Some(match word {
        "inbox" => Place::Inbox,
        "today" => Place::Today,
        "upcoming" => Place::Upcoming,
        "labels" => Place::Labels,
        "completed" => Place::Completed,
        "archived" => Place::Archived,
        "unsent" => Place::Unsent,
        "lost" => Place::Lost,
        "mine" => Place::Mine,
        "activity" => Place::Activity,
        "notifications" => Place::Notices,
        _ => {
            // (Todoist's words for the page to begin with.)
            if let Some((kind, name)) = word.split_once("?id=").or(word.split_once("?name=")) {
                return place_of(&format!("{kind}:{name}"), world);
            }
            let filter = |n: &str| world.filters.get(n).or_else(|| world.filters.values().find(|f| f.name.eq_ignore_ascii_case(n))).map(|f| Place::Filter(f.id.clone()));
            if let Some(n) = word.strip_prefix("filter:") {
                return filter(n);
            }
            if let Some(t) = word.strip_prefix("search:") {
                return Some(Place::Search(t.into()));
            }
            if let Some(n) = word.strip_prefix("label:").or(word.strip_prefix('@')) {
                let shared = || world.shared_labels().into_iter().find(|l| l == n);
                return world.label(n).map(|l| l.name.clone()).or_else(shared).map(Place::Label);
            }
            let name = word.strip_prefix("project:").or(word.strip_prefix('#')).unwrap_or(word);
            let Some(p) = world.projects.get(name).or_else(|| world.projects.values().find(|p| p.name.eq_ignore_ascii_case(name))) else {
                // (A filter's ID or name alone, after the projects.)
                return filter(word);
            };
            if p.inbox { Place::Inbox } else { Place::Project(p.id.clone()) }
        }
    })
}

pub fn place_name(v: &Main, p: &Place) -> olo_kit::SharedString {
    match p {
        Place::Inbox => w("Inbox"),
        Place::Today => w("Today"),
        Place::Upcoming => w("Upcoming"),
        Place::Labels => w("Filters & Labels"),
        Place::Completed => w("Completed"),
        Place::Archived => w("Archived Projects"),
        Place::Unsent => w("Unsent Changes"),
        Place::Lost => w("No Longer in Todoist"),
        Place::Search(_) => w("Search"),
        Place::Project(id) => v.book.shown.projects.get(id).map(|p| p.name.clone().into()).unwrap_or_default(),
        Place::Label(n) => n.clone().into(),
        Place::Filter(id) => v.book.shown.filters.get(id).map(|f| f.name.clone().into()).unwrap_or_default(),
        Place::Mine => w("Assigned to Me"),
        Place::Activity => w("Activity"),
        Place::Notices => w("Notifications"),
    }
}

/// A line that is put back, before what was typed since.
pub fn before(line: String, now: &str) -> String {
    if now.trim().is_empty() { line } else { format!("{line} {now}") }
}

/// The line a new task is typed in, in the person's text size.
fn entry_field(text: &str, cx: &mut Cx<Main>) -> Child<TextField> {
    let f = text_field(cx, |f| f.name(w("New Task")).no_controls().font_size(sized().plain()).window_handles_paste().with_text(text));
    cx.subscribe(&f, |_: &mut Main, e: &TextFieldEvent, cx| match e {
        TextFieldEvent::Changed => cx.send(Msg::EntryChanged),
        TextFieldEvent::Entered => cx.send(Msg::EntryEntered),
        _ => {}
    });
    f
}

/// A title that is changed in its row.
fn name_field(text: &str, cx: &mut Cx<Main>) -> Child<TextField> {
    let f = text_field(cx, |f| f.name(w("Title")).no_controls().font_size(sized().plain()).max_len(edit::TITLE).with_text(text));
    cx.subscribe(&f, |v: &mut Main, e: &TextFieldEvent, cx| match e {
        TextFieldEvent::Changed => v.reread_title(Which::Own, cx),
        TextFieldEvent::Entered => v.renamed(cx),
        _ => {}
    });
    f
}

/// Gives a field another text size, which the kit asks for when a field is
/// made. It stays the same field: with one made anew the keyboard belonged to
/// nothing until its first picture, and a letter typed then was lost.
pub fn refit_field(f: &Child<TextField>, size: f32, cx: &mut Cx<Main>) {
    f.update(cx, |f, cx| {
        *f = std::mem::take(f).font_size(size);
        cx.notify();
    });
}

/// Whether ⌘ is held with a key or a click. An app of Olo's hears it as the
/// right Ctrl, and never as `Modifiers::platform`.
pub fn with_command(held: &Modifiers) -> bool {
    olo_kit::keys::opens_links(held)
}

impl Main {
    pub fn new(cx: &mut Cx<Main>, only: Option<Id>, saved: Saved) -> Main {
        let settings = Settings::shared();
        sizes::set(settings.sizes());
        motion::set(settings.animations);
        let entry = entry_field(&saved.entry, cx);
        let search = text_field(cx, |f| f.name(w("Search")).hint(w("Search tasks, projects, labels and comments")).no_controls());
        cx.subscribe(&search, |_: &mut Main, e: &TextFieldEvent, cx| {
            if matches!(e, TextFieldEvent::Changed) {
                cx.send(Msg::SearchChanged);
            }
        });
        olo_kit::app_menu::on_about(cx, crate::panel::about);
        olo_kit::agent::tree_from(cx, |cx, mut tree| {
            card::cover(tree.nodes());
            crate::told::rows(tree.nodes());
            tree.finish(cx);
        });
        let to = cx.messenger();
        let ear = hub().listen(move |t| {
            to.send(Msg::Told(t));
        });
        let to = cx.messenger();
        // (The clock's hours, the language.)
        olo_kit::settings::watch(move |_| _ = to.send(Msg::Tick));
        let h = hub();
        let (sync, running) = h.state();
        let pane = SidePane::new(192.0, 140.0).first(olo_kit::widgets::side_pane::Front::Rest).restored(settings.sidebar_width, !settings.sidebar);
        let mut v = Main {
            book: h.book(),
            world: Arc::default(),
            account: h.account(),
            loaded: h.loaded(),
            sync,
            running,
            now: now(),
            counts: Counts::default(),
            settings,
            sizes: sized(),
            spoken: words::spoken(),
            pane,
            side: side::State::default(),
            place: Place::Today,
            back: Vec::new(),
            forward: Vec::new(),
            from: None,
            groups: Vec::new(),
            lines: Vec::new(),
            lines_have_people: false,
            lines_count_to: 0,
            tops: Rc::from([0.0]),
            slide: None,
            laid: None,
            here: Here::default(),
            scale: cx.scale_factor(),
            scroll: ScrollHandle::new(),
            on: saved.on.clone().map(Into::into),
            chosen: saved.chosen.iter().map(|i| i.as_str().into()).collect(),
            anchor: None,
            lingering: HashMap::new(),
            ticked: HashMap::new(),
            lit: None,
            cheer: Default::default(),
            sweep: Default::default(),
            folds: HashMap::new(),
            opened: saved.opened.iter().map(|i| i.as_str().into()).collect(),
            on_row: 0,
            hover: None,
            on_circle: false,
            on_part: None,
            margin: 0.0,
            display_at: Default::default(),
            pressed_at: None,
            drag: None,
            dropped: None,
            older: list::Reaching::default(),
            log: crate::log::Log::default(),
            found_done: false,
            board: board::State::default(),
            cal: crate::cal::State::default(),
            table: crate::table::State::default(),
            entry,
            adding: None,
            typed: Quick::default(),
            typed_in: None,
            entered: Vec::new(),
            meant: saved.meant.clone(),
            search,
            renaming: None,
            card: None,
            rose: None,
            went: None,
            alone: only.is_some() || saved.alone,
            history: History::restore(&saved.history),
            focus: FocusHandle::new(),
            focused: false,
            names: None,
            over: lit::Over::default(),
            picker: None,
            account_window: None,
            windows: HashMap::new(),
            doing: crate::files::Doing::default(),
            expected: None,
            recent: Vec::new(),
            recent_new: false,
            found: None,
            g: None,
            opening: None,
            alarm: Alarm::default(),
            active: false,
            service: None,
            _ear: ear,
            starting: None,
        };
        v.focus.focus(cx);
        v.starting = Some((saved, only));
        if v.loaded {
            v.begin(cx);
        }
        v.rework(cx);
        v.look_for_service(cx);
        v
    }

    /// Goes where the window was, or where the person begins, once the
    /// copy is there to look in.
    fn begin(&mut self, cx: &mut Cx<Self>) {
        let Some((saved, only)) = self.starting.take() else { return };
        let world = self.book.shown.clone();
        // (The page the person chose in Todoist to begin with.)
        let first = if saved.place.is_empty() { world.user.start_page.clone() } else { saved.place };
        self.place = place_of(&first, &world).unwrap_or(Place::Today);
        if let Place::Search(t) = &self.place {
            let t = t.clone();
            self.search.update(cx, |f, cx| f.set_text(t, cx));
        }
        self.rework(cx);
        if let Some(day) = saved.from.and_then(|d| d.parse::<Date>().ok()) {
            if self.is_calendar() {
                self.cal.from = Some(day)
            } else {
                self.from = Some(day)
            }
            self.rework(cx);
        }
        if let Some(at) = saved.adding {
            self.adding = self.adding_at(&at);
            self.read_entry(cx);
        }
        if let Some(c) = saved.card {
            card::open_saved(self, c, cx);
        }
        if let Some(id) = only {
            card::open(self, &self.book.now(&id), cx);
        }
    }

    pub fn save(&self) {
        self.settings.save();
    }

    /// Another text size or row spacing, for all of this program's windows.
    fn resize(&mut self, to: Sizes, cx: &mut Cx<Self>) {
        if to != sized() {
            sizes::set(to);
            (self.settings.text_size, self.settings.spacing) = (to.text(), to.spacing.word().into());
            self.refit(cx);
            self.save();
        }
    }

    /// Shows everything in the sizes now in force. What the person looks at
    /// stays where it is, and what they were typing goes on.
    fn refit(&mut self, cx: &mut Cx<Self>) {
        let to = sized();
        let was = std::mem::replace(&mut self.sizes, to);
        if was == to {
            return;
        }
        if was.text() != to.text() {
            for f in std::iter::once(&self.entry).chain(self.renaming.as_ref().map(|(_, t)| &t.field)) {
                refit_field(f, to.plain(), cx);
            }
            card::refit(self, cx);
        }
        list::refit(self, was, cx);
        side::refit(self, cx);
        if self.is_board() {
            board::refit(self, was, cx);
        }
        if self.is_calendar() {
            crate::cal::refit(self, was, cx);
        }
        cx.refresh();
    }

    /// Olo draws every window anew when its language or its clock changes. But
    /// a list is laid out with its words in it, and a field keeps its name and
    /// its hint.
    pub fn respeak(&mut self, cx: &mut Cx<Self>) {
        let now = words::spoken();
        if std::mem::replace(&mut self.spoken, now) == now {
            return;
        }
        self.search.update(cx, |f, cx| {
            f.set_name(w("Search"), cx);
            f.set_hint(w("Search tasks, projects, labels and comments"), cx);
        });
        self.entry.update(cx, |f, cx| f.set_name(w("New Task"), cx));
        if let Some((_, t)) = &self.renaming {
            t.field.update(cx, |f, cx| f.set_name(w("Title"), cx));
        }
        card::respeak(self, cx);
        self.rework(cx);
    }

    pub fn shown(&self) -> &World {
        &self.book.shown
    }

    pub fn context(&self) -> Context {
        crate::words::reads(self.now.clone(), &self.book.shown.user)
    }

    pub fn read_only(&self) -> bool {
        self.book.setting("read_only") == Some("1")
    }

    /// Whether a new task can be typed in the place shown.
    pub fn may_add(&self) -> bool {
        !self.read_only() && self.project().is_none_or(|p| self.may_change(&p))
    }

    /// Whether what is in this project can be changed.
    pub fn may_change(&self, project: &str) -> bool {
        !self.read_only() && self.book.shown.projects.get(project).is_none_or(|p| !p.frozen && !p.archived)
    }

    pub fn task(&self, id: &str) -> Option<&Arc<Task>> {
        self.book.shown.tasks.get(id).or_else(|| self.book.shown.done.get(id))
    }

    /// The project new things go in from here.
    pub fn project(&self) -> Option<Id> {
        self.place.project(&self.book.shown).cloned()
    }

    /// What the place shows, worked out again.
    pub fn rework(&mut self, cx: &mut Cx<Self>) {
        let shown = &self.book.shown;
        self.folds.retain(|id, _| shown.tasks.contains_key(id) || shown.sections.contains_key(id) || shown.projects.contains_key(id) || shown.workspaces.contains_key(id));
        self.world = if self.lingering.is_empty() && self.folds.is_empty() {
            Arc::new(shown.clone())
        } else {
            let mut world = shown.clone();
            for (id, (_, t)) in &self.lingering {
                world.done.remove(id);
                world.tasks.insert(id.clone(), t.clone());
            }
            for (id, on) in &self.folds {
                if let Some(t) = world.tasks.get_mut(id) {
                    Arc::make_mut(t).collapsed = *on;
                }
                if let Some(s) = world.sections.get_mut(id) {
                    Arc::make_mut(s).collapsed = *on;
                }
                if let Some(p) = world.projects.get_mut(id) {
                    Arc::make_mut(p).collapsed = *on;
                }
                if let Some(s) = world.workspaces.get_mut(id) {
                    Arc::make_mut(s).collapsed = *on;
                }
            }
            Arc::new(world)
        };
        // (A project or label that went: its place goes with it. A new
        // project has another ID once Todoist knows it.)
        let place = match &self.place {
            Place::Project(id) => {
                let id = self.book.now(id);
                if self.world.projects.contains_key(&id) || !self.loaded || self.book.synced().is_none() { Place::Project(id) } else { Place::Today }
            }
            Place::Label(n) if self.loaded && self.world.label(n).is_none() && !self.world.tasks.values().any(|t| t.labels.contains(n)) => Place::Labels,
            Place::Filter(id) => {
                let id = self.book.now(id);
                if self.world.filters.contains_key(&id) || !self.loaded || self.book.synced().is_none() { Place::Filter(id) } else { Place::Labels }
            }
            Place::Unsent if self.loaded && self.book.queue.iter().all(|q| !q.unsent() && q.refusal.is_none()) => Place::Today,
            Place::Lost if self.loaded && self.book.lost.is_empty() => Place::Today,
            p => p.clone(),
        };
        self.place = place;
        for id in self.on.iter_mut().chain(self.chosen.iter_mut()).chain(self.anchor.iter_mut()) {
            *id = self.book.now(id);
        }
        self.opened = self.opened.iter().map(|id| self.book.now(id)).collect();
        let world = self.world.clone();
        self.chosen.retain(|id| world.tasks.contains_key(id));
        // (Before the copy is there nothing is known to be gone.)
        if self.loaded {
            self.opened.retain(|id| world.tasks.contains_key(id));
        }
        self.counts = places::counts(&self.book.shown, &self.now);
        // (A query is run where its figure shows: the favourites, and all
        // of them in their list.)
        let every = self.place == Place::Labels;
        self.counts.filters = places::found(&self.book.shown, self.book.shown.filters.values().filter(|f| every || f.favorite), &self.now);
        let look = Look { show_completed: self.show_completed(), from: self.from, open: self.opened.clone() };
        self.groups = places::lay(&world, &self.place, &look, &self.now);
        self.scale = cx.scale_factor();
        // (What changes while something is dragged is under the pointer at
        // once, and so is another place.)
        let to = Some((self.place.clone(), self.place.layout(&world)));
        let was = std::mem::replace(&mut self.laid, to.clone());
        let same = was == to;
        let turned = !same && self.adding.is_some() && was.is_some_and(|w| w.0 == self.place);
        if turned && !self.is_calendar() {
            self.move_entry();
        }
        let dragged = self.drag.as_ref().is_some_and(|d| d.at.is_some()) || self.board.drag.is_some();
        let moves = same && self.active && !dragged && motion::moves();
        list::lay(self, moves && self.place.layout(&world) == Layout::List);
        side::lay(self);
        if self.place.board(&world) {
            board::lay(self, moves);
        }
        if self.slide.is_some() || self.board.columns.iter().any(|c| c.slide.is_some()) {
            self.here.forget();
        }
        if self.dropped.as_ref().is_some_and(|d| d.waits) {
            list::land(self);
        }
        if self.is_calendar() {
            crate::cal::lay(self);
            // (Its days are known now.)
            if turned && self.move_entry() {
                crate::cal::lay(self);
            }
        }
        if turned {
            self.read_entry(cx);
            list::reveal_entry(self);
        }
        // (The row that had the focus is gone: the one that took its
        // place has it.)
        if let Some(on) = &self.on
            && !self.lines.iter().any(|l| l.id() == Some(on))
            && !self.is_board()
            && !self.is_calendar()
            && self.loaded
        {
            self.on = None;
        }
        card::follow(self, cx);
        self.wake(cx);
        cx.invalidate();
    }

    /// What moves goes on to where it is by now, and asks for the next
    /// frame while it isn't there. Nothing runs once it is.
    pub fn go_on(&mut self, cx: &mut Cx<Self>) {
        fn step<T>(s: &mut Option<Slide<T>>) -> bool {
            let on = s.as_mut().is_some_and(|s| s.step());
            if !on {
                *s = None;
            }
            on
        }
        let mut more = step(&mut self.slide);
        for c in &mut self.board.columns {
            more |= step(&mut c.slide);
        }
        if let Some(since) = self.dropped.as_ref().and_then(|d| d.since) {
            if motion::progress(since, motion::SLIDE) < 1.0 {
                more = true;
            } else {
                self.dropped = None;
            }
        }
        more |= card::moves(self) || crate::cheer::flies(self);
        more |= self.ticked.values().any(|since| motion::progress(*since, motion::TICK) < 1.0);
        more |= self.lit.as_ref().is_some_and(|l| motion::light_moves(l.1));
        if more {
            let me = cx.view_ref();
            cx.on_next_frame(move |cx| me.update(cx, |_: &mut Main, cx| cx.invalidate()));
        }
    }

    /// Shows where a task is, if it is in this place: it is chosen, brought
    /// into view and lit for a moment.
    pub fn point_out(&mut self, id: &Id, cx: &mut Cx<Self>) {
        let id = self.book.now(id);
        if self.row_ids().contains(&id) {
            self.on = Some(id.clone());
            self.reveal(&id);
            self.lit = Some((id, Instant::now()));
            self.wake(cx);
            cx.invalidate();
        }
    }

    pub fn is_board(&self) -> bool {
        self.place.board(&self.world)
    }

    pub fn is_calendar(&self) -> bool {
        self.lays() && self.place.layout(&self.world) == Layout::Calendar
    }

    pub fn is_table(&self) -> bool {
        self.lays() && self.place.layout(&self.world) == Layout::Table
    }

    pub fn show_completed(&self) -> bool {
        match &self.place {
            Place::Search(_) => self.found_done,
            p => p.view_key(&self.book.shown).and_then(|k| self.book.shown.views.get(k.as_str())).is_some_and(|v| v.show_completed),
        }
    }

    /// One timer for what comes next: a date that passes, midnight, a
    /// completed row that goes.
    pub fn wake(&mut self, cx: &mut Cx<Self>) {
        let tz = self.now.time_zone();
        let midnight = plus(self.now.date(), 1).to_zoned(tz.clone()).map(|z| z.timestamp()).ok();
        let next = self.world.tasks.values().filter_map(|t| t.due.as_ref()?.at.as_ref()?.moment(tz)).filter(|t| *t > self.now.timestamp()).min();
        let at = [midnight, next].into_iter().flatten().min().map(|t| Instant::now() + Duration::from_secs((t.as_second() - self.now.timestamp().as_second()).max(1) as u64));
        let light = self.lit.as_ref().and_then(|l| motion::light_goes(l.1)).filter(|t| *t > Instant::now());
        let at = self.lingering.values().map(|l| l.0).chain(self.cheer.until()).chain(light).chain(at).min();
        self.alarm.at(at, cx, |v: &mut Main, cx| v.tick(cx));
    }

    fn tick(&mut self, cx: &mut Cx<Self>) {
        self.now = now();
        let at = Instant::now();
        let n = self.lingering.len();
        self.lingering.retain(|_, l| l.0 > at);
        if self.lingering.len() < n {
            self.here.now();
        }
        self.cheer.tick(at);
        self.rework(cx);
    }

    /// Does an edit: written first, shown when it is written.
    pub fn change(&mut self, step: Step, after: After, cx: &mut Cx<Self>) {
        if step.is_empty() {
            return;
        }
        self.here.now();
        if let Some(d) = &mut self.dropped {
            d.waits = true;
        }
        let to = cx.messenger();
        hub().change(step, move |r| {
            to.send(Msg::Made(r, after));
        });
    }

    pub fn act(&mut self, ids: &[Id], act: &Act, cx: &mut Cx<Self>) {
        if ids.is_empty() || self.read_only() {
            return;
        }
        let step = acts::step(&self.book.shown, ids, act, &self.now);
        if matches!(act, Act::Complete | Act::ForGood) {
            let (at, stay) = (Instant::now(), self.show_completed());
            self.ticked.retain(|_, since| motion::progress(*since, motion::TICK) < 1.0);
            for id in ids {
                let Some(t) = self.book.shown.tasks.get(id) else { continue };
                self.ticked.insert(id.clone(), at);
                if !stay {
                    self.lingering.insert(id.clone(), (at, t.clone()));
                }
            }
            // (Those that are still there wait for the last one, so that the
            // list stands still for who completes one after the other.)
            for l in self.lingering.values_mut() {
                l.0 = at + motion::linger();
            }
            crate::cheer::completed(self, ids);
        }
        self.change(step, After::Step, cx);
    }

    /// How far a task is drawn as completed.
    pub fn done(&self, t: &Task) -> Tick {
        Tick::of(t.checked || self.lingering.contains_key(&t.id), self.ticked.get(&t.id).copied())
    }

    /// How strongly a task is lit, to say where it is.
    pub fn light(&self, id: &Id) -> f32 {
        self.lit.as_ref().filter(|l| l.0 == *id).map_or(0.0, |l| motion::lit(l.1))
    }

    /// Checks a task, or takes the check back.
    pub fn check(&mut self, id: &Id, cx: &mut Cx<Self>) {
        if self.read_only() {
            return;
        }
        // (A row that is still there is to come back, and no other: more may
        // have been completed since.)
        if self.lingering.contains_key(id) {
            let book = self.book.clone();
            let done = book.shown.done.contains_key(id);
            if !done && !book.shown.tasks.contains_key(id) {
                self.lingering.remove(id);
            } else if let Some(back) = self.history.undo_completing(id, &|id| book.now(id)) {
                self.lingering.remove(id);
                self.take_back(back, cx);
            } else if done {
                self.lingering.remove(id);
                self.act(std::slice::from_ref(id), &Act::Uncomplete, cx);
            }
            return;
        }
        if self.book.shown.done.contains_key(id) {
            self.act(std::slice::from_ref(id), &Act::Uncomplete, cx);
        } else {
            self.act(std::slice::from_ref(id), &Act::Complete, cx);
        }
    }

    pub fn undo(&mut self, cx: &mut Cx<Self>) {
        if self.read_only() {
            return;
        }
        let Some(back) = self.history.undo() else { return };
        self.lingering.clear();
        self.take_back(back, cx);
    }

    fn take_back(&mut self, back: Back, cx: &mut Cx<Self>) {
        self.here.now();
        let to = cx.messenger();
        hub().with(
            move |s| {
                if !s.withdraw(&back.withdraw)? {
                    s.enqueue(&back.send, tickbox_core::sync::now())?;
                }
                Ok(())
            },
            move |r| {
                hub().soon();
                if let Err(e) = r {
                    to.send(Msg::Made(Err(e), After::Quiet));
                }
            },
        );
        self.rework(cx);
    }

    pub fn redo(&mut self, cx: &mut Cx<Self>) {
        if self.read_only() {
            return;
        }
        let book = self.book.clone();
        let Some(again) = self.history.redo(&|id| book.now(id)) else { return };
        self.here.now();
        let to = cx.messenger();
        hub().with(
            move |s| s.enqueue(&again, tickbox_core::sync::now()),
            move |r| {
                hub().soon();
                if let Err(e) = r {
                    to.send(Msg::Made(Err(e), After::Quiet));
                }
            },
        );
        cx.invalidate();
    }

    /// Whether subtasks are shown and hidden in this window alone. In a
    /// project's own list Todoist keeps which are folded.
    pub fn folds_here(&self) -> bool {
        self.is_board() || !self.place.nests(&self.world)
    }

    /// Whether a task's open subtasks are hidden. None when it has none.
    pub fn folded(&self, id: &Id) -> Option<bool> {
        let t = self.world.tasks.get(id).filter(|t| !t.checked)?;
        let has = self.world.tasks.values().any(|k| k.parent.as_ref() == Some(id));
        has.then(|| if self.folds_here() { !self.opened.contains(id) } else { t.collapsed })
    }

    pub fn fold(&mut self, id: &Id, on: bool, cx: &mut Cx<Self>) {
        if self.folds_here() && self.world.tasks.contains_key(id) {
            if on {
                self.opened.remove(id);
            } else {
                self.opened.insert(id.clone());
            }
            self.here.now();
            self.rework(cx);
            return;
        }
        let step = if let Some(t) = self.world.tasks.get(id) {
            edit::fold(t, on)
        } else if let Some(s) = self.world.sections.get(id) {
            edit::fold_section(s, on)
        } else if let Some(p) = self.world.projects.get(id) {
            edit::set_project(p, "is_collapsed", on.into(), p.collapsed.into())
        } else if self.world.workspaces.contains_key(id) {
            edit::fold_workspace(id, on)
        } else {
            return;
        };
        if self.read_only() {
            self.folds.insert(id.clone(), on);
            self.here.now();
            self.rework(cx);
        } else {
            self.change(step, After::Quiet, cx);
        }
    }

    pub fn go(&mut self, place: Place, cx: &mut Cx<Self>) {
        card::close(self, cx);
        // (A text in it that is too long waits for the person.)
        if self.card.is_some() {
            return;
        }
        self.pane.show_rest();
        if self.place == place {
            cx.invalidate();
            return;
        }
        crate::find::seen(self, place_word(&self.place));
        self.back.push(std::mem::replace(&mut self.place, place));
        self.forward.clear();
        self.arrive(cx);
    }

    fn arrive(&mut self, cx: &mut Cx<Self>) {
        (self.on, self.anchor, self.hover, self.drag, self.adding, self.renaming, self.from) = (None, None, None, None, None, None, None);
        self.cal.leave();
        self.chosen.clear();
        self.lingering.clear();
        self.dropped = None;
        self.found_done = false;
        crate::find::seen(self, place_word(&self.place));
        self.scroll.set_offset(cx, olo_kit::point(px(0.0), px(0.0)));
        if let Place::Search(t) = &self.place {
            let t = t.clone();
            if self.search.read(cx).text() != t {
                self.search.update(cx, |f, cx| f.set_text(t, cx));
            }
            self.search.focus(cx);
        } else {
            self.focus.focus(cx);
        }
        self.rework(cx);
        if self.place == Place::Completed {
            list::reach(self, cx);
        }
        if self.place == Place::Archived {
            self.fetch_archived(cx);
        }
        if self.place == Place::Activity {
            let which = self.log.next.take().unwrap_or_default();
            crate::log::start(self, which, cx);
        }
        if self.show_completed() {
            self.fetch_shown();
        }
    }

    /// Completed tasks of a project, or of the task they are under.
    /// They show when they are in; a failure changes nothing, and the
    /// next visit asks again.
    pub fn fetch_completed(&self, project: bool, id: Id) {
        // (One Todoist doesn't know yet has none.)
        if self.account.is_none() || self.book.now(&id).contains('-') {
            return;
        }
        std::thread::spawn(move || {
            use tickbox_core::sync::{Of, fetch_completed};
            let of = if project { Of::Project(&id) } else { Of::Task(&id) };
            match crate::hub::ask(|store, api| fetch_completed(store, api, of, tickbox_core::sync::now())) {
                Ok(()) => hub().refresh(),
                Err(e) => tracing::info!("fetching completed tasks: {}", list::trouble(&e)),
            }
        });
    }

    /// The place shows its completed tasks: all of them.
    fn fetch_shown(&self) {
        let of = match &self.place {
            Place::Inbox => self.book.shown.inbox().cloned(),
            Place::Project(p) => Some(p.clone()),
            _ => None,
        };
        if let Some(id) = of {
            self.fetch_completed(true, id);
        }
    }

    fn fetch_archived(&mut self, cx: &mut Cx<Self>) {
        self.older.run += 1;
        self.older.busy = true;
        self.older.trouble = None;
        let run = self.older.run;
        cx.work(move || crate::hub::ask(tickbox_core::sync::archived_projects).map(|()| list::Older { ended: true, ..Default::default() }).map_err(|e| list::trouble(&e)), move |r| Msg::Older(run, r));
    }

    /// The tasks a command is about: the one that is open, else those
    /// chosen, else the one with the focus.
    pub fn about(&self) -> Vec<Id> {
        if let Some(c) = &self.card {
            return c.task().cloned().into_iter().collect();
        }
        if !self.chosen.is_empty() {
            return self.chosen.clone();
        }
        self.on.iter().filter(|id| self.task(id).is_some()).cloned().collect()
    }

    /// The IDs of the rows that show, in order.
    pub fn row_ids(&self) -> Vec<Id> {
        if self.is_calendar() {
            return self.cal.ids();
        }
        if self.is_board() { board::ids(self) } else { self.lines.iter().filter_map(|l| l.id().cloned()).collect() }
    }

    /// Which of the rows `ids` has the keyboard.
    pub fn row_with_keyboard(&self, ids: &[Id]) -> Option<usize> {
        let on = self.on.as_ref()?;
        Some(self.on_row).filter(|n| ids.get(*n) == Some(on)).or_else(|| ids.iter().position(|i| i == on))
    }

    pub fn step_focus(&mut self, by: isize, cx: &mut Cx<Self>) {
        let ids = self.row_ids();
        if ids.is_empty() {
            return;
        }
        let to = match self.row_with_keyboard(&ids) {
            Some(a) => (a as isize + by).clamp(0, ids.len() as isize - 1) as usize,
            None if by < 0 => ids.len() - 1,
            None => 0,
        };
        self.on = Some(ids[to].clone());
        self.on_row = to;
        self.reveal(&ids[to].clone());
        cx.invalidate();
    }

    pub fn reveal(&mut self, id: &Id) {
        if self.is_calendar() {
            crate::cal::reveal(self, id);
        } else if self.is_board() {
            board::reveal(self, id);
        } else {
            list::reveal(self, id);
        }
    }

    /// Adds a row to those chosen, or lets it go; with `run`, all from
    /// the last one chosen.
    pub fn choose(&mut self, id: &Id, run: bool, cx: &mut Cx<Self>) {
        if run && let Some(from) = self.anchor.clone().or(self.on.clone()) {
            let ids = self.row_ids();
            if let (Some(a), Some(b)) = (ids.iter().position(|i| *i == from), ids.iter().position(|i| i == id)) {
                for i in &ids[a.min(b)..=a.max(b)] {
                    if self.world.tasks.contains_key(i) && !self.chosen.contains(i) {
                        self.chosen.push(i.clone());
                    }
                }
            }
        } else if let Some(at) = self.chosen.iter().position(|i| i == id) {
            self.chosen.remove(at);
        } else if self.world.tasks.contains_key(id) {
            self.chosen.push(id.clone());
        }
        self.anchor = Some(id.clone());
        self.on = Some(id.clone());
        cx.invalidate();
    }

    /// What a task made at the foot of this group gets.
    pub fn template(&self, heading: &Heading) -> New {
        let mut n = New { priority: 1, ..New::default() };
        n.project = self.project();
        let on = |d: Date| Some(Due::on(tickbox_core::model::At::Day(d)));
        if let Place::Label(l) = &self.place {
            n.labels.push(l.clone());
        }
        if let Place::Filter(id) = &self.place
            && let Some(f) = self.book.shown.filters.get(id)
        {
            let query = if let Heading::Query(q) = heading { q } else { &f.query };
            let g = tickbox_core::look::gives(&self.book.shown, query, &self.context());
            (n.due, n.project, n.labels) = (g.day.and_then(on), g.project, g.labels);
            n.priority = g.priority.map_or(1, |p| 5 - p);
        }
        match heading {
            Heading::Section(s) => n.section = Some(s.clone()),
            Heading::Day(d) if self.place != Place::Completed => n.due = on(*d),
            Heading::NoDate => n.due = None,
            Heading::Deadline(d) => n.deadline = *d,
            Heading::Priority(p) => n.priority = 5 - p,
            Heading::Label(Some(l)) if !n.labels.contains(l) => n.labels.push(l.clone()),
            Heading::Who(w) => n.who = w.clone(),
            Heading::In(p) => n.project = Some(p.clone()),
            _ => {}
        }
        // (What is put together by something else than its day is still
        // for today when it is made in Today.)
        if self.place == Place::Today && n.due.is_none() {
            n.due = on(self.now.date());
        }
        n
    }

    /// The group a new task goes in when no heading was named.
    fn last_heading(&self) -> Heading {
        let all = || self.groups.iter().map(|g| &g.heading);
        let own = all().rfind(|h| matches!(h, Heading::Plain | Heading::Day(_)) && (self.place != Place::Upcoming || **h == Heading::Day(self.now.date())));
        let there = own.or_else(|| all().rfind(|h| !matches!(h, Heading::Overdue | Heading::Unread(..))));
        // (A place that is grouped by something, and empty, has none yet.)
        there.cloned().or_else(|| places::heading_of_new(&self.world, &self.place, &self.template(&Heading::Plain), &self.now)).unwrap_or(Heading::Plain)
    }

    fn adding_at(&self, word: &str) -> Option<Adding> {
        let (kind, id) = word.split_once(':').unwrap_or((word, ""));
        let id: Id = id.into();
        let beside = |id: &Id| self.world.tasks.get(id).cloned();
        Some(match kind {
            "end" => {
                let there = self.groups.iter().map(|g| &g.heading).find(|h| !id.is_empty() && heading_word(h) == *id);
                let h = match (there, id.parse::<Date>()) {
                    (Some(h), _) => h.clone(),
                    (None, Ok(d)) => Heading::Day(d),
                    (None, Err(_)) if self.world.sections.contains_key(&id) => Heading::Section(id),
                    _ => self.last_heading(),
                };
                Adding { into: self.template(&h), at: Spot::End(h) }
            }
            // (A day, or a day with a time and how long: 2026-12-24T10:00+60.)
            "slot" => {
                let (at, long) = id.split_once('+').unwrap_or((&id, "30"));
                let (day, minute) = match at.split_once('T') {
                    Some((d, t)) => {
                        let t: jiff::civil::Time = t.parse().ok()?;
                        (d.parse::<Date>().ok()?, Some((t.hour() as i32 * 60 + t.minute() as i32, long.parse().ok()?)))
                    }
                    None => (at.parse::<Date>().ok()?, None),
                };
                let mut into = self.template(&self.last_heading());
                into.due = Some(Due::on(match minute {
                    Some((m, _)) => tickbox_core::model::At::Local(day.at((m / 60) as i8, (m % 60) as i8, 0, 0)),
                    None => tickbox_core::model::At::Day(day),
                }));
                // (Half an hour is what a task without a duration takes
                // here: it is one that says nothing.)
                into.minutes = minute.map(|m| m.1).filter(|m| *m != 30 && self.book.shown.limits.durations);
                Adding { into, at: Spot::Slot(day, minute) }
            }
            "under" => {
                let t = beside(&id)?;
                Adding { into: New { priority: 1, project: Some(t.project.clone()), section: t.section.clone(), parent: Some(id.clone()), ..New::default() }, at: Spot::Under(id) }
            }
            _ => {
                let t = beside(&id)?;
                let mut into = New { priority: 1, project: Some(t.project.clone()), section: t.section.clone(), parent: t.parent.clone(), ..New::default() };
                // (Beside a row in Today: for that day.)
                if matches!(self.place, Place::Today | Place::Upcoming) {
                    into.due = t.day(self.now.time_zone()).map(|d| Due::on(tickbox_core::model::At::Day(d.max(self.now.date()))));
                    (into.parent, into.section) = (None, None);
                }
                if kind == "before" {
                    into.before = Some(id.clone());
                    Adding { into, at: Spot::Before(id) }
                } else {
                    into.after = Some(id.clone());
                    Adding { into, at: Spot::After(id) }
                }
            }
        })
    }

    /// Another layout may have no place for the line for a new task where it
    /// was. It goes to the nearest one there: a calendar has days, a board
    /// has the ends of its columns, and a list and a table have no hours.
    fn move_entry(&mut self) -> bool {
        let Some(a) = &self.adding else { return false };
        let to = |h: &Heading| format!("end:{}", heading_word(h));
        let word = match &a.at {
            Spot::Slot(..) if self.is_calendar() => return false,
            _ if self.is_calendar() => crate::cal::day_for_new(self),
            Spot::Slot(d, _) => self.groups.iter().map(|g| &g.heading).find(|h| **h == Heading::Day(*d)).map_or_else(|| "end".into(), to),
            Spot::Before(id) | Spot::After(id) | Spot::Under(id) if self.is_board() => {
                self.groups.iter().find(|g| g.rows.iter().any(|r| r.task.id == *id)).map_or_else(|| "end".into(), |g| to(&g.heading))
            }
            _ => return false,
        };
        self.adding = self.adding_at(&word);
        true
    }

    fn adding_word(a: &Adding) -> String {
        match &a.at {
            Spot::End(h) => format!("end:{}", heading_word(h)),
            Spot::Before(id) => format!("before:{id}"),
            Spot::After(id) => format!("after:{id}"),
            Spot::Under(id) => format!("under:{id}"),
            Spot::Slot(d, None) => format!("slot:{d}"),
            Spot::Slot(d, Some((m, long))) => format!("slot:{d}T{:02}:{:02}+{long}", m / 60, m % 60),
        }
    }

    /// Opens the line for a new task.
    pub fn add_at(&mut self, word: &str, cx: &mut Cx<Self>) {
        if self.read_only() {
            return;
        }
        // (In a place that takes no tasks, New Task goes to the Inbox.)
        if !list::takes_tasks(&self.place) {
            self.go(Place::Inbox, cx);
        }
        card::close(self, cx);
        if self.card.is_some() {
            return;
        }
        self.pane.show_rest();
        // (A calendar has days to put it on, and no headings.)
        let day = self.is_calendar().then(|| crate::cal::day_for_new(self)).filter(|_| !word.starts_with("slot:"));
        let Some(a) = self.adding_at(&day.unwrap_or_else(|| word.to_owned())) else { return };
        if let Some(p) = &a.into.project {
            if !self.may_change(p) {
                return;
            }
            if let Some(why) = acts::no_room_for_task(&self.book.shown, p) {
                self.say(&why, cx);
                return;
            }
        }
        self.adding = Some(a);
        self.meant = Meant::default();
        self.read_entry(cx);
        self.rework(cx);
        list::reveal_entry(self);
        self.entry.focus(cx);
    }

    pub fn stop_adding(&mut self, cx: &mut Cx<Self>) {
        self.adding = None;
        self.names = None;
        self.entry.update(cx, |f, cx| f.set_text("", cx));
        self.typed = Quick::default();
        self.focus.focus(cx);
        self.rework(cx);
    }

    fn read_entry(&mut self, cx: &mut Cx<Self>) {
        let line = self.entry.read(cx).text().to_owned();
        let into = self.adding.as_ref().and_then(|a| a.into.project.clone());
        self.typed = quick::read(&line, &self.book.shown, &self.context(), into.as_deref(), &self.meant);
        let cursor = self.entry.read(cx).selection().end;
        self.names = self.adding.as_ref().and_then(|_| crate::quick::suggest(&line, cursor, &self.book.shown, into.as_deref(), &self.typed));
        let colors = self.over.colors(&self.typed.marks);
        self.entry.update(cx, |f, cx| f.set_colors(colors, cx));
    }

    /// The grounds of the words that were understood, for under the line.
    pub fn understood(&self, cx: &WindowCx) -> Option<Element> {
        lit::under(self.entry.read(cx).text(), &self.typed.marks, (crate::marks::plain(), sized().plain()), Some(&self.over))
    }

    /// Puts an offered name in the line.
    pub fn take_name(&mut self, i: usize, cx: &mut Cx<Self>) {
        if let Some(n) = self.names.take() {
            self.meant.picked.extend(crate::quick::put(&self.entry, &n, i, cx));
            self.entry.focus(cx);
            self.read_entry(cx);
            self.rework(cx);
        }
    }

    /// The word the cursor was put in, if it was read as a date or a
    /// name, stays an ordinary word from now on.
    pub fn unread_word(&mut self, cx: &mut Cx<Self>) {
        let (line, caret) = (self.entry.read(cx).text().to_owned(), self.entry.read(cx).selection());
        if let Some(word) = crate::quick::toggled(&line, caret, &self.typed.marks) {
            self.meant.plain.push(word);
            self.read_entry(cx);
            self.rework(cx);
        }
    }

    /// The task the line describes, in the place it stands.
    fn new_task(&self, a: &Adding, q: &Quick) -> New {
        crate::quick::made(q, &a.into, &self.book.shown)
    }

    fn enter(&mut self, cx: &mut Cx<Self>) {
        self.read_entry(cx);
        let line = self.entry.read(cx).text().to_owned();
        let Some(a) = self.adding.clone() else { return };
        if line.trim().is_empty() {
            self.stop_adding(cx);
            return;
        }
        if self.typed.title.is_empty() || self.typed.title.chars().count() > edit::TITLE || self.typed.description.chars().count() > edit::DESCRIPTION {
            return;
        }
        let new = self.new_task(&a, &self.typed);
        // (It may go after one that isn't on the disk yet.)
        let (step, id) = if self.entered.is_empty() {
            edit::add(&self.book.shown, &new)
        } else {
            let mut w = self.book.shown.clone();
            for c in self.entered.iter().flat_map(|e| &e.step.forward) {
                command::apply(&mut w, c, self.now.timestamp().as_second());
            }
            edit::add(&w, &new)
        };
        self.typed_in = Some(id.clone());
        // (The next one goes right after it.)
        if let Some(a) = &mut self.adding
            && matches!(a.at, Spot::Before(_) | Spot::After(_))
        {
            (a.into.before, a.into.after) = (None, Some(id.clone()));
            a.at = Spot::After(id.clone());
        }
        // (The line is free at once: who types on doesn't wait for the disk.)
        self.entered.push(Entered { id: id.clone(), line, meant: std::mem::take(&mut self.meant), at: a, step: step.clone() });
        self.entry.update(cx, |f, cx| f.set_text("", cx));
        self.read_entry(cx);
        self.change(step, After::Added(id), cx);
    }

    /// The disk didn't take a line: it stands in its field again, before
    /// what was typed since.
    fn put_back(&mut self, id: &Id, cx: &mut Cx<Self>) {
        let Some(e) = self.entered.iter().position(|e| e.id == *id).map(|i| self.entered.remove(i)) else { return };
        if self.adding.as_ref().is_none_or(|a| a.at == Spot::After(id.clone())) {
            self.adding = Some(e.at);
        }
        self.meant.plain.extend(e.meant.plain);
        self.meant.picked.extend(e.meant.picked);
        let line = before(e.line, self.entry.read(cx).text());
        self.entry.update(cx, |f, cx| f.set_text(line, cx));
        self.read_entry(cx);
    }

    fn add_lines(&mut self, lines: Vec<String>, cx: &mut Cx<Self>) {
        let Some(a) = self.adding.clone() else { return };
        let mut step = Step::new(edit::Did::Add);
        let mut last = a.into.after.clone();
        for line in &lines {
            let q = quick::read(line, &self.book.shown, &self.context(), a.into.project.as_deref(), &Meant::default());
            let mut new = self.new_task(&a, &q);
            new.after = last.clone();
            let (one, id) = edit::add(&self.book.shown, &new);
            // (In a row after the first: each says its place only to a
            // task Todoist knows.)
            if a.into.after.is_some() {
                last = Some(id);
            }
            step = step.and(one);
        }
        self.change(step, After::Lines, cx);
    }

    /// Pasted into the new-task line: several lines are several tasks,
    /// once the person says so.
    fn paste_into_entry(&mut self, text: String, cx: &mut Cx<Self>) {
        let lines = quick::lines(&text);
        if lines.len() < 2 {
            self.entry.update(cx, |f, cx| f.insert(text.trim(), cx));
            return;
        }
        let ask = say!("Add {} tasks?", lines.len());
        let many = say!("Add {} Tasks", lines.len());
        let (to, one) = (cx.messenger(), lines.join(" "));
        let view = cx.view_ref();
        let buttons = [w("Cancel"), w("Add as One"), many.into()];
        let buttons: Vec<&str> = buttons.iter().map(|b| b.as_ref()).collect();
        open_alert(cx, &w("Paste"), "info", &ask, &buttons, move |c, cx| match c {
            Some(2) => _ = to.send(Msg::AddLines(lines.clone())),
            Some(1) => {
                let one = one.clone();
                view.update(cx, move |v: &mut Main, cx| v.entry.update(cx, |f, cx| f.insert(&one, cx)));
            }
            _ => {}
        });
    }

    /// Says something in an alert with one button.
    pub fn say(&mut self, what: &str, cx: &mut Cx<Self>) {
        open_alert(cx, "Tickbox", "info", what, &[&w("OK")], |_, _| {});
    }

    fn not_made(&mut self, why: &Not, cx: &mut Cx<Self>) {
        let Some(what) = why_not(why) else { return };
        open_alert(cx, "Tickbox", "warning", &what, &[&w("OK")], |_, _| {});
    }

    /// Asks, then deletes.
    pub fn ask_delete(&mut self, ids: Vec<Id>, cx: &mut Cx<Self>) {
        let ids: Vec<Id> = ids.into_iter().filter(|i| self.task(i).is_some_and(|t| self.may_change(&t.project))).collect();
        let Some(first) = ids.first().and_then(|i| self.task(i)) else { return };
        let under = ids.iter().map(|i| self.book.shown.under(i).len()).sum::<usize>();
        let mut what = if ids.len() == 1 { say!("Delete “{}”?", first.name()) } else { say!("Delete {} tasks?", ids.len()) };
        if under > 0 {
            what.push(' ');
            what.push_str(&count(under, "Its subtask goes too.", "Its {n} subtasks go too."));
        }
        what.push(' ');
        what.push_str(&w("This can't be undone."));
        let to = cx.messenger();
        open_alert(cx, &w("Delete"), "warning", &what, &[&w("Cancel"), &w("Delete")], move |c, _| {
            if *c == Some(1) {
                to.send(Msg::Act(ids.clone(), Act::Delete));
            }
        });
    }

    /// Asks before something that can't be undone.
    pub fn ask(&mut self, title: &str, what: &str, verb: &str, step: Step, after: After, cx: &mut Cx<Self>) {
        let to = cx.messenger();
        open_alert(cx, title, "warning", what, &[&w("Cancel"), verb], move |c, _| {
            if *c == Some(1) {
                to.send(Msg::Change(step.clone(), after.clone()));
            }
        });
    }

    fn look_for_service(&mut self, cx: &mut Cx<Self>) {
        if self.alone || !self.settings.background {
            return;
        }
        let to = cx.messenger();
        std::thread::spawn(move || {
            crate::service::keep_running();
            to.send(Msg::Again);
        });
    }

    fn typing(&self, cx: &Cx<Self>) -> bool {
        !self.focus.is_focused(cx)
    }

    /// The command of a letter. What it opens gets the keyboard a moment
    /// later, and longer when the computer is busy.
    pub fn by_letter(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        let before = crate::panel::opened();
        let did = self.command(command, cx);
        if crate::panel::opened() != before {
            self.opening = Some(Instant::now());
        }
        did
    }

    /// A key typed on behind a letter that opened a window, before that
    /// window has the keyboard. It is for that window, and never for the
    /// task: an “e” would complete it.
    pub fn is_ahead(&mut self, e: &KeyDownEvent) -> bool {
        let m = e.keystroke.modifiers;
        if self.opening.is_none() || m.control || m.alt || m.platform {
            return false;
        }
        if self.opening.is_some_and(|at| at.elapsed() > AHEAD) {
            self.opening = None;
            return false;
        }
        match e.keystroke.key.as_str() {
            "escape" => {
                crate::panel::ahead(String::clear);
                self.opening = None;
                if let Some(close) = self.picker.take() {
                    close();
                }
            }
            "backspace" => crate::panel::ahead(|s| _ = s.pop()),
            _ if e.is_held => {}
            _ => {
                if let Some(c) = e.keystroke.key_char.as_ref().filter(|c| !c.chars().any(char::is_control)) {
                    crate::panel::ahead(|s| s.push_str(c));
                }
            }
        }
        true
    }

    /// A key that no field took.
    pub fn key(&mut self, e: &KeyDownEvent, cx: &mut Cx<Self>) -> bool {
        if self.is_ahead(e) {
            return true;
        }
        let (key, m) = (e.keystroke.key.as_str(), e.keystroke.modifiers);
        if key == "escape" {
            return self.escape(cx);
        }
        if m.control && !m.alt && !m.platform && matches!(key, "]" | "[") {
            return self.command(if key == "]" { "indent" } else { "outdent" }, cx);
        }
        if m.modified() && !m.shift || m.control || m.alt || m.platform || self.typing(cx) {
            return false;
        }
        if self.card.is_none() {
            match key {
                "left" | "right" if m.shift && (self.is_calendar() || self.place == Place::Upcoming) => return self.command(if key == "right" { "week:next" } else { "week:back" }, cx),
                "up" | "down" | "left" | "right" if self.is_calendar() => return crate::cal::step(self, key, cx),
                "up" if self.is_board() => return board::step(self, 0, -1, cx),
                "down" if self.is_board() => return board::step(self, 0, 1, cx),
                "left" if self.is_board() => return board::step(self, -1, 0, cx),
                "right" if self.is_board() => return board::step(self, 1, 0, cx),
                "up" | "k" => {
                    return {
                        self.step_focus(-1, cx);
                        true
                    };
                }
                "down" | "j" => {
                    return {
                        self.step_focus(1, cx);
                        true
                    };
                }
                "left" | "right" => {
                    let Some(id) = self.on.clone() else { return false };
                    if self.folded(&id) == Some(key == "right") {
                        self.fold(&id, key == "left", cx);
                    }
                    return true;
                }
                "enter" => {
                    return match self.on.clone() {
                        Some(id) if m.shift => {
                            self.open_window(&id, cx);
                            true
                        }
                        Some(id) => {
                            card::open(self, &id, cx);
                            true
                        }
                        None => false,
                    };
                }
                // (Not with ⇧: on a Mac's keyboard ⌘⌫ comes as ⇧Home and
                // then ⌫, which is to delete this task and not the first.)
                "home" if !m.shift => {
                    return {
                        self.step_focus(isize::MIN / 2, cx);
                        true
                    };
                }
                "end" if !m.shift => {
                    return {
                        self.step_focus(isize::MAX / 2, cx);
                        true
                    };
                }
                "x" => {
                    if let Some(id) = self.on.clone() {
                        self.choose(&id, false, cx);
                    }
                    return true;
                }
                _ => {}
            }
        }
        if self.g.take().is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
            let Some((_, to)) = AFTER_G.iter().find(|(k, _)| *k == key) else { return false };
            return self.by_letter(to, cx);
        }
        if (key, m.shift) == ("g", false) {
            self.g = Some(Instant::now());
            return true;
        }
        let Some((_, _, command)) = SINGLE.iter().find(|(k, shift, _)| *k == key && shift.is_none_or(|s| s == m.shift)) else { return false };
        self.by_letter(command, cx)
    }

    fn escape(&mut self, cx: &mut Cx<Self>) -> bool {
        if self.drag.take().is_some() | self.cal.drag.take().is_some() | self.board.drag.take().is_some() | self.side.drag.take().is_some() {
            cx.invalidate();
        } else if self.renaming.take().is_some() {
            self.focus.focus(cx);
            cx.invalidate();
        } else if self.card.is_some() {
            card::escape(self, cx);
        } else if self.adding.is_some() {
            self.stop_adding(cx);
        } else if !self.chosen.is_empty() {
            self.chosen.clear();
            cx.invalidate();
        } else if matches!(self.place, Place::Search(_)) && !self.back.is_empty() {
            self.command("back", cx);
        } else if self.pane.alone() && !self.pane.showing() {
            return false;
        } else {
            self.on = None;
            cx.invalidate();
        }
        true
    }

    /// Brings the window of this name to the front, if it is open.
    pub fn raised(&self, name: &str) -> bool {
        self.windows.get(name).is_some_and(|raise| raise())
    }

    pub fn keep_window(&mut self, name: &'static str, raise: impl Fn() -> bool + 'static) {
        self.windows.insert(name, Box::new(raise));
    }

    pub fn open_window(&mut self, id: &Id, cx: &mut Cx<Self>) {
        let Some(t) = self.task(id) else { return };
        let (id, name) = (id.clone(), crate::markdown::plain(t.name()));
        if self.card.is_some() && !self.alone {
            card::close(self, cx);
            if self.card.is_some() {
                return;
            }
        }
        window(&id, name);
    }

    /// Starts changing a title in its row.
    fn rename(&mut self, cx: &mut Cx<Self>) {
        if self.card.is_some() {
            card::edit_title(self, cx);
            return;
        }
        let Some(t) = self.on.as_ref().and_then(|id| self.book.shown.tasks.get(id)).cloned() else { return };
        if !self.may_change(&t.project) || self.is_board() || self.is_calendar() {
            return;
        }
        let field = name_field(&t.title, cx);
        field.update(cx, |f, cx| f.select_all_text(cx));
        field.focus(cx);
        self.renaming = Some((t.id.clone(), crate::quick::Title::new(field, &t.title)));
        cx.invalidate();
    }

    pub fn renamed(&mut self, cx: &mut Cx<Self>) {
        let Some((id, title)) = self.renaming.take() else { return };
        self.retitle(&id, title, cx);
        self.focus.focus(cx);
        cx.invalidate();
    }

    /// The title that is typed in, and the task it is of or comes under.
    pub fn titling(&mut self, which: Which) -> Option<(Id, &mut crate::quick::Title)> {
        if let Which::Subtask = which {
            let c = self.card.as_mut()?;
            return Some((c.task().cloned()?, c.subtask.as_mut()?));
        }
        if self.card.as_ref().is_some_and(|c| c.title.is_some()) {
            let c = self.card.as_mut()?;
            return Some((c.task().cloned()?, c.title.as_mut()?));
        }
        self.renaming.as_mut().map(|(id, t)| (id.clone(), t))
    }

    /// Reads what was typed in a title.
    pub fn reread_title(&mut self, which: Which, cx: &mut Cx<Self>) {
        let (book, context) = (self.book.clone(), self.context());
        if let Some((id, title)) = self.titling(which)
            && let Some(t) = book.shown.tasks.get(&book.now(&id))
        {
            title.reread(&book.shown, &context, &t.project, cx);
            cx.invalidate();
        }
    }

    /// A title as it was typed becomes the task's, with what its words say.
    pub fn retitle(&mut self, id: &Id, mut title: crate::quick::Title, cx: &mut Cx<Self>) {
        let (book, context) = (self.book.clone(), self.context());
        let Some(t) = book.shown.tasks.get(&book.now(id)) else { return };
        title.reread(&book.shown, &context, &t.project, cx);
        let said: String = title.said().chars().take(edit::TITLE).collect();
        let step = edit::retitle(&book.shown, t, &said, &title.read);
        if !step.is_empty() {
            self.change(step, After::Step, cx);
        }
    }

    /// Puts an offered name in the title.
    pub fn take_title_name(&mut self, which: Which, i: usize, cx: &mut Cx<Self>) {
        if let Some((_, title)) = self.titling(which) {
            title.take(i, cx);
        }
        self.reread_title(which, cx);
    }

    /// A click on a word of the title that was read makes it an ordinary one.
    pub fn unread_title_word(&mut self, which: Which, cx: &mut Cx<Self>) {
        if self.titling(which).is_some_and(|(_, t)| t.unread_word(cx)) {
            self.reread_title(which, cx);
        }
    }

    /// A key in the title while names are offered under it.
    pub fn title_key(&mut self, which: Which, e: &KeyDownEvent, cx: &mut Cx<Self>) {
        let Some((_, title)) = self.titling(which) else { return };
        let (key, Some(names)) = (e.keystroke.key.as_str(), title.names.as_mut()) else { return };
        match names.key(key) {
            _ if key == "escape" => title.names = None,
            Some(Some(i)) => self.take_title_name(which, i, cx),
            Some(None) => {}
            None => return,
        }
        cx.stop_propagation();
        cx.invalidate();
    }

    pub fn menus(&self) -> Vec<Menu> {
        let about = self.about();
        let tasks: Vec<&Arc<Task>> = about.iter().filter_map(|i| self.book.shown.tasks.get(i)).collect();
        let may = !tasks.is_empty() && tasks.iter().all(|t| self.may_change(&t.project));
        let one = about.len() == 1;
        let done = one && self.book.shown.done.contains_key(&about[0]);
        let signed = self.account.is_some();
        let write = signed && !self.read_only();
        let project = self.project();
        let in_project = matches!(self.place, Place::Project(_));
        let here = project.as_ref().is_some_and(|p| self.may_change(p));
        let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english);
        // (The kit names About after the app's id, and says the app is a
        // part of Olo.)
        let app = Menu::new(w("Tasks")).item(say!("About {}", "Tickbox"), olo_kit::app_menu::ABOUT).english("About Tickbox");
        // (One that was built from source never looks.)
        let app = if crate::update::updates().is_some() {
            let app = add(app.separator(), "Check for Updates…", "check-updates");
            add(app, "Check for Updates Automatically", "updates").checked(self.settings.updates)
        } else {
            app
        };
        let app = app.separator().item(say!("{}…", w("Keyboard Shortcuts")), olo_kit::app_menu::SHORTCUTS).english("Keyboard Shortcuts…");
        let app = add(app, "Single Keys…", "shortcuts").separator();
        let mut out = Vec::new();
        let mut m = add(app, "New Task", "new").key("n").enabled(write);
        m = add(m, "Quick Add…", "quick-add").enabled(write);
        if !self.alone {
            m = add(m, "New Project…", "new-project").shift_key("n").enabled(write);
            m = add(m, "New Section…", "new-section").enabled(here);
            m = add(m, "New Label…", "new-label").enabled(write);
            m = add(m, "New Filter…", "new-filter").enabled(write);
            m = m.separator();
            m = add(m, "Templates…", "templates").enabled(signed);
            m = add(m, "Import from CSV…", "import").enabled(write);
            m = add(m, "Backups…", "backups").enabled(signed && self.book.shown.limits.backups);
            if signed && !self.book.shown.limits.backups {
                m = m.detail(w("Not in your plan"));
            }
            m = add(m, "Print…", "print").key("p").enabled(crate::files::prints(self));
        }
        m = m.separator();
        m = add(m, "Sync Now", "sync").key("r").enabled(signed);
        m = add(m, "Account…", "account");
        out.push(m.separator().close_quit());

        let named = |d: Option<edit::Did>| d.map(|d| acts::name(d).to_string());
        let (u, r) = (named(self.history.undo_name()).filter(|_| write), named(self.history.redo_name()).filter(|_| write));
        let mut m = olo_kit::undo::edit_items_named(Menu::new("Edit"), u.as_deref(), r.as_deref()).separator();
        m = add(m, "Delete…", "delete").key("backspace").enabled(may);
        if !self.alone {
            m = add(m.separator(), "Find…", "search").key("f").enabled(signed);
        }
        out.push(m);
        out.push(self.item_menu(&about, may, one, done));
        if self.alone {
            return out;
        }

        let mut m = add(Menu::new("Go"), "Back", "back").key("[").enabled(!self.back.is_empty());
        m = add(m, "Forward", "forward").key("]").enabled(!self.forward.is_empty()).separator();
        for (n, (english, p)) in
            [("Inbox", Place::Inbox), ("Today", Place::Today), ("Upcoming", Place::Upcoming), ("Filters & Labels", Place::Labels), ("Completed", Place::Completed)].into_iter().enumerate()
        {
            m = add(m, english, &format!("place:{}", place_word(&p))).key(&(n + 1).to_string()).checked(self.place == p).enabled(signed);
        }
        m = add(m.separator(), "Quick Find…", "quick-find").key("k").enabled(signed);
        m = add(m, "Archived Projects", "place:archived").checked(self.place == Place::Archived).enabled(signed).separator();
        m = add(m, "Productivity", "productivity").enabled(signed);
        m = add(m, "Activity", "place:activity").checked(self.place == Place::Activity).enabled(signed);
        out.push(add(m, "Notifications", "place:notifications").checked(self.place == Place::Notices).enabled(signed));

        let looks = self.lays();
        let now = self.place.layout(&self.book.shown);
        let mut m = Menu::new("View");
        for (english, l, key) in [("As List", Layout::List, "l"), ("As Board", Layout::Board, "b"), ("As Calendar", Layout::Calendar, ""), ("As Table", Layout::Table, "")] {
            let has = self.place.allows(l, &self.book.shown);
            m = add(m, english, &format!("layout:{}", l.word())).checked(looks && now == l).enabled(looks && signed && has);
            m = if !key.is_empty() {
                m.key(key)
            } else if looks && !has {
                m.detail(w("Not in your plan"))
            } else {
                m
            };
        }
        m = m.separator();
        m = add(m, "Display…", "display").enabled(looks && signed);
        m = add(m, "Show Completed", "show-completed").checked(self.show_completed()).enabled((looks && signed) || matches!(self.place, Place::Search(_)));
        m = add(m, "Fold All", "fold-all").enabled(if self.folds_here() {
            self.row_ids().iter().any(|id| self.opened.contains(id))
        } else {
            self.groups.iter().any(|g| g.rows.iter().any(|r| r.folds))
        });
        m = add(m, "Edit Project…", "edit-project").enabled(in_project && here);
        m = add(m, "Comments", "project-comments:").enabled(signed && !self.alone && self.project().is_some());
        m = add(m, "Share…", "share").enabled(matches!(self.place, Place::Project(_)) && self.place.project(&self.book.shown) != self.book.shown.inbox()).separator();
        // (The commands and keys that Olo's apps have for it.)
        let (z, small) = (sized(), Menu::new(w("Row Spacing")));
        m = add(m, "Bigger Text", "bigger").key("=").enabled(z.text() < sizes::MOST_TEXT);
        m = add(m, "Smaller Text", "smaller").key("-").enabled(z.text() > sizes::LEAST_TEXT);
        m = add(m, "Default Text Size", "default-size").key("0").enabled(z.text() != sizes::USUAL_TEXT);
        let spacing = [("Compact", Spacing::Compact), ("Standard", Spacing::Standard), ("Roomy", Spacing::Roomy)];
        m = m.submenu(spacing.into_iter().fold(small, |m, (english, s)| add(m, english, &format!("spacing:{}", s.word())).checked(z.spacing == s))).separator();
        m = add(m, "Show Sidebar", "sidebar").key("s").checked(self.pane.showing());
        out.push(add(m, "Counts in the Sidebar", "sidebar-counts").checked(self.settings.sidebar_counts));
        out
    }

    /// The Item menu, which a right click on a task opens too.
    pub fn item_menu(&self, about: &[Id], may: bool, one: bool, done: bool) -> Menu {
        let limits = &self.book.shown.limits;
        let task = about.first().and_then(|i| self.task(i));
        let repeats = about.iter().filter_map(|i| self.task(i)).any(|t| t.recurring());
        let dated = about.iter().filter_map(|i| self.task(i)).any(|t| t.due.is_some());
        let some = !about.is_empty();
        let may_done = done && task.is_some_and(|t| self.may_change(&t.project));
        let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english);
        let lacks = |m: Menu, has: bool| if has { m } else { m.enabled(false).detail(w("Not in your plan")) };
        let mut m = Menu::new("Item");
        m = add(m, if done { "Reopen" } else { "Complete" }, "complete").enabled(may && !task.is_some_and(|t| t.uncompletable()) || may_done);
        m = add(m, "Complete for Good", "complete-for-good").enabled(may && repeats).separator();
        let mut d = Menu::new(w("Date"));
        d = add(d, "Today", "day:today").key("t").enabled(may);
        d = add(d, "Tomorrow", "day:tomorrow").enabled(may);
        d = add(d, "Next Week", "day:next-week").enabled(may);
        d = add(d, "Postpone", "postpone").enabled(may && dated);
        d = add(d, "No Date", "day:none").enabled(may && dated).separator();
        m = m.submenu(add(d, "Other…", "date").enabled(may));
        m = lacks(add(m, "Deadline…", "deadline").enabled(may), limits.deadlines);
        let mut p = Menu::new(w("Priority"));
        for n in 1..=4u8 {
            p = p.item(words::priority(n), format!("priority:{n}")).checked(one && task.is_some_and(|t| t.p() == n)).enabled(may);
        }
        m = m.submenu(p);
        m = add(m, "Labels…", "labels").enabled(may);
        m = add(m, "Move To…", "move").enabled(may);
        if !self.alone {
            let goes = |up| may && one && task.is_some_and(|t| list::beside(self, &t.id, up).is_some());
            m = add(m, "Move Up", "move-up").enabled(goes(true));
            m = add(m, "Move Down", "move-down").enabled(goes(false));
        }
        let shared = task.is_some_and(|t| self.book.shown.projects.get(&t.project).is_some_and(|p| p.assigns()));
        if shared {
            m = add(m, "Assign To…", "assign").enabled(may && about.iter().filter_map(|i| self.task(i)).all(|t| Some(&t.project) == task.map(|t| &t.project)));
        }
        m = add(m, "Reminders…", "reminders").enabled(may && one);
        m = lacks(add(m, "Location…", "location").enabled(may && one), limits.places > 0).separator();
        m = add(m, "New Subtask", "subtask").enabled(may && one);
        if !self.alone && !self.is_calendar() {
            let folded = task.filter(|_| one && self.card.is_none()).and_then(|t| self.folded(&t.id));
            m = add(m, "Show Subtasks", "show-subtasks").checked(folded == Some(false)).enabled(folded.is_some());
        }
        if !self.alone {
            m = add(m, "New Task Above", "above").enabled(may && one && self.card.is_none());
            m = add(m, "New Task Below", "below").enabled(may && one && self.card.is_none());
        }
        m = add(m, "Duplicate", "duplicate").enabled(may).separator();
        m = add(m, "Copy Link", "copy-link").shift_key("c").enabled(some);
        m = add(m, "Copy as Text", "copy-text").enabled(some);
        // (Only for a task that has one: dimmed, it would seem to be about
        // the link that Copy Link copies.)
        let links = task.filter(|_| one).map(|t| crate::markdown::links(t.name(), &t.description)).unwrap_or_default();
        m = match links.len() {
            0 => m,
            1 => add(m, "Open Link", "open-link"),
            _ => m.submenu(links.into_iter().fold(Menu::new(w("Open Link")), |m, (said, to)| m.item(said, format!("open-link:{to}")))),
        };
        if !self.alone {
            m = add(m, "Open in New Window", "open-window").enabled(one);
        }
        m = add(m, "Open in Todoist", "open-web").enabled(one);
        if !self.alone {
            m = add(m, "Activity", "activity").enabled(one);
        }
        m
    }

    /// A right click on a task: its menu, about it, or about those chosen
    /// when it is one of them.
    pub fn task_menu(&mut self, id: &Id, at: olo_kit::Point<olo_kit::Pixels>, cx: &mut Cx<Self>) {
        self.on = Some(id.clone());
        if !self.chosen.contains(id) {
            self.chosen.clear();
        }
        let about = self.about();
        let may = about.iter().filter_map(|i| self.book.shown.tasks.get(i)).all(|t| self.may_change(&t.project)) && about.iter().any(|i| self.book.shown.tasks.contains_key(i));
        let done = about.len() == 1 && self.book.shown.done.contains_key(&about[0]);
        let mut menu = self.item_menu(&about, may, about.len() == 1, done).separator();
        menu = menu.item(w("Delete…"), "delete").english("Delete…").enabled(may);
        menu.keys_from(&self.menus());
        let view = cx.view_ref();
        olo_kit::menu::context_menu(cx, menu, at, move |cmd, cx| {
            let cmd = cmd.to_owned();
            view.update(cx, move |v: &mut Main, cx| _ = v.command(&cmd, cx));
        });
        cx.invalidate();
    }

    fn day(&self, word: &str) -> Option<Date> {
        let today = self.now.date();
        let c = self.context();
        Some(match word {
            "today" => today,
            "tomorrow" => plus(today, 1),
            "next-week" => next_weekday(today, c.next_week),
            "weekend" => next_weekday(today, c.weekend),
            d => d.parse().ok()?,
        })
    }

    pub fn set_view(&mut self, fields: serde_json::Value, cx: &mut Cx<Self>) {
        let world = &self.book.shown;
        let Some((kind, object)) = self.place.view_name(world) else { return };
        let step = edit::view(world, &kind.to_uppercase(), object.as_deref(), fields);
        self.look(step, cx);
    }

    /// Changes how a place is looked at. That goes to Todoist too, except
    /// while Read-Only is on.
    fn look(&mut self, step: Step, cx: &mut Cx<Self>) {
        if self.read_only() {
            hub().look(step.forward);
        } else {
            self.change(step, After::Step, cx);
        }
    }

    /// Whether the place has layouts to choose from.
    pub fn lays(&self) -> bool {
        self.place.view_key(&self.book.shown).is_some()
    }

    fn set_layout(&mut self, layout: Layout, cx: &mut Cx<Self>) -> bool {
        let world = &self.book.shown;
        if !self.lays() || !self.place.allows(layout, world) {
            return false;
        }
        let Some(p) = self.place.project(world).and_then(|p| world.projects.get(p)) else {
            self.set_view(serde_json::json!({ "view_mode": layout.word() }), cx);
            return true;
        };
        if !self.read_only() && !self.may_change(&p.id) {
            return false;
        }
        if p.view != layout.word() {
            let step = edit::set_project(p, "view_style", layout.word().into(), p.view.clone().into());
            self.look(step, cx);
        }
        true
    }

    /// Changes which of the place's tasks are shown.
    fn set_only(&mut self, name: &str, rest: &str, cx: &mut Cx<Self>) -> bool {
        use tickbox_core::look::{Age, Days, Whose};
        let mut o = Only::of(&self.place, &self.book.shown);
        let days = match rest {
            "" => None,
            "overdue" => Some(Days::Overdue),
            "today" => Some(Days::Today),
            "week" => Some(Days::Week),
            "with" => Some(Days::With),
            "without" => Some(Days::Without),
            _ => None,
        };
        fn turn<T: PartialEq>(all: &mut Vec<T>, it: T) {
            match all.iter().position(|x| *x == it) {
                Some(i) => _ = all.remove(i),
                None => all.push(it),
            }
        }
        match name {
            "only-date" => o.date = days,
            "only-deadline" => o.deadline = days,
            "only-added" => o.added = Age::ALL.into_iter().find(|a| a.word() == rest),
            "only-priority" => match rest.parse::<u8>() {
                Ok(p @ 1..=4) => {
                    turn(&mut o.priorities, p);
                    o.priorities.sort();
                }
                _ => o.priorities.clear(),
            },
            "only-label" if rest.is_empty() => o.labels.clear(),
            "only-label" => turn(&mut o.labels, rest.to_lowercase()),
            "only-who" => {
                o.who = match rest {
                    "" => None,
                    "me" => Some(Whose::Me),
                    "me-or-nobody" => Some(Whose::MeOrNobody),
                    "others" => Some(Whose::Others),
                    "nobody" => Some(Whose::Nobody),
                    name => Some(Whose::Person(name.to_lowercase())),
                }
            }
            "only-other" => o.other.clear(),
            _ => return false,
        }
        let (filtered, deadline) = o.queries();
        self.set_view(serde_json::json!({ "filtered_by": filtered, "deadline": deadline }), cx);
        true
    }
}

/// Why an edit wasn't kept, in a sentence. Read-Only needs none: the
/// window says it all the time.
pub fn why_not(why: &Not) -> Option<String> {
    Some(match why {
        Not::ReadOnly => return None,
        Not::SignedOut => w("You are signed out. Sign in to change tasks.").into(),
        Not::Store(Trouble::DiskFull) => w("Couldn't save the change. The disk is full.").into(),
        Not::Store(e) => say!("Couldn't save the change: {}", e),
    })
}

/// A task's own window.
pub fn window(id: &Id, name: String) {
    let id = id.clone();
    open_window(WindowOptions::new(name, 680.0, 480.0).min_size(MIN.0, MIN.1).restore_key(format!("task:{id}")), move |cx| Main::new(cx, Some(id), Saved::default()));
}

/// The main window.
pub fn main(saved: Saved) -> WindowHandle<Main> {
    open_window(WindowOptions::new("Tickbox", 900.0, 560.0).min_size(MIN.0, MIN.1).keep_size("main"), |cx| Main::new(cx, None, saved))
}

/// The windows of the app this one replaced. Returns the main one.
pub fn restore(state: &str) -> Option<WindowHandle<Main>> {
    let kept: Vec<String> = serde_json::from_str(state).unwrap_or_default();
    let mut window = None;
    let mut added = None;
    for k in kept.iter().filter_map(|k| serde_json::from_str(k).ok()) {
        match k {
            Kept::QuickAdd(s) => added = Some(s),
            Kept::Main(s) if s.alone => {
                let Some(id) = s.card.as_ref().map(|c| c.task.clone()) else { continue };
                open_window(WindowOptions::new(s.title.clone(), 680.0, 480.0).min_size(MIN.0, MIN.1).restore_key(format!("task:{id}")), |cx| Main::new(cx, None, *s));
            }
            Kept::Main(s) => window = Some(main(*s)),
        }
    }
    if let Some(s) = added {
        crate::quick::restore(s, window.as_ref().map(WindowHandle::messenger));
    }
    window
}

/// The next day that is this weekday (1 Monday to 7), after today.
pub fn next_weekday(today: Date, day: i8) -> Date {
    let ahead = (day - when::weekday(today)).rem_euclid(7);
    plus(today, if ahead == 0 { 7 } else { ahead as i32 })
}

impl View for Main {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Told(Told::Book(b)) => {
                self.book = b;
                self.now = now();
                if self.loaded {
                    self.begin(cx);
                }
                self.rework(cx);
                if let Some(p) = self.expected.take_if(|p| self.book.shown.projects.contains_key(p)) {
                    self.go(Place::Project(p), cx);
                }
                crate::cheer::follow(self, cx);
            }
            Msg::Told(Told::Sync(s, running)) => {
                let again = s.stuck() != self.sync.stuck();
                (self.sync, self.running) = (s, running);
                if again {
                    self.rework(cx);
                }
            }
            Msg::Told(Told::Face | Told::News) => cx.invalidate(),
            Msg::Newer(said) => {
                let to = cx.messenger();
                crate::update::answer(said, move |c| _ = to.send(Msg::Command(c.into())), cx);
            }
            Msg::Told(Told::Settings) => {
                self.settings = Settings::shared();
                motion::set(self.settings.animations);
                self.refit(cx);
                cx.invalidate();
            }
            Msg::Told(Told::Account(a)) => {
                let new = a.is_some() && self.account.is_none() && self.loaded;
                if self.account != a {
                    (self.recent, self.recent_new) = (Vec::new(), false);
                }
                self.account = a;
                self.loaded = true;
                self.history = if new { History::default() } else { std::mem::take(&mut self.history) };
                if self.alone && self.account.is_none() {
                    cx.close_window();
                }
                self.rework(cx);
            }
            Msg::Made(Ok(step), after) => {
                list::land(self);
                if let After::Added(id) = &after {
                    self.entered.retain(|e| e.id != *id);
                }
                let quiet = matches!(after, After::Quiet);
                if !quiet {
                    self.history.push(step);
                }
                match after {
                    After::Show(id) => {
                        self.on = Some(id.clone());
                        self.rework(cx);
                        self.point_out(&id, cx);
                    }
                    // (In a calendar one task fills its place.)
                    After::Added(_) if matches!(&self.adding, Some(Adding { at: Spot::Slot(..), .. })) => self.stop_adding(cx),
                    After::Added(_) | After::Lines => {
                        self.rework(cx);
                        list::reveal_entry(self);
                    }
                    After::Said(of, text) => card::said(self, &of, &text, cx),
                    After::Place(p) => self.go(p, cx),
                    After::Step | After::Quiet | After::Subtask(..) => {}
                }
                crate::cheer::written(self, cx);
            }
            Msg::Made(Err(why), after) => {
                self.lingering.clear();
                match after {
                    After::Added(id) => self.put_back(&id, cx),
                    After::Subtask(over, line, was) => card::put_back(self, &over, line, was, cx),
                    _ => {}
                }
                self.rework(cx);
                list::land(self);
                self.not_made(&why, cx);
            }
            Msg::Act(ids, act) => self.act(&ids, &act, cx),
            Msg::Change(step, after) => self.change(step, after, cx),
            // (From the open task, to where it is.)
            Msg::Go(p) => {
                let task = self.card.as_ref().and_then(|c| c.task().cloned());
                self.go(p, cx);
                if let Some(id) = task {
                    self.point_out(&id, cx);
                }
            }
            Msg::Open(id) => {
                // (Asked for by its ID: it may have got its real one.)
                let id = self.book.now(&id);
                card::open(self, &id, cx);
            }
            Msg::Command(c) => _ = self.command(&c, cx),
            Msg::Found(c) if cx.is_window_active() => _ = self.command(&c, cx),
            Msg::Found(c) => {
                self.found = Some(c);
                cx.after(Duration::from_millis(500), Msg::FoundLate);
            }
            Msg::FoundLate => {
                if let Some(c) = self.found.take() {
                    self.command(&c, cx);
                }
            }
            Msg::EntryChanged => {
                let offered = |v: &Self| v.names.as_ref().map_or(0.0, |n| n.high());
                let was = (list::entry_height(self), offered(self));
                self.read_entry(cx);
                if self.adding.is_some() && list::entry_height(self) != was.0 {
                    self.rework(cx);
                }
                // (At the foot of the window they would open out of sight.)
                if offered(self) > was.1 {
                    list::reveal_entry(self);
                }
            }
            Msg::EntryEntered => self.enter(cx),
            Msg::AddLines(lines) => self.add_lines(lines, cx),
            Msg::SearchChanged => {
                let t = self.search.read(cx).text().to_owned();
                if matches!(self.place, Place::Search(_)) {
                    self.place = Place::Search(t);
                    self.on = None;
                    self.scroll.set_offset(cx, olo_kit::point(px(0.0), px(0.0)));
                    self.rework(cx);
                }
            }
            Msg::Pasted(text) => self.paste_into_entry(text, cx),
            Msg::Older(run, r) => list::reached(self, run, r, cx),
            Msg::Log(run, r) => crate::log::reached(self, run, r, cx),
            Msg::Files(m) => crate::files::message(self, m, cx),
            Msg::Card(m) => card::message(self, m, cx),
            Msg::Cheer(m) => crate::cheer::message(self, m, cx),
            Msg::Tick => self.tick(cx),
            Msg::Again => {
                self.service = Some(crate::service::running());
            }
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        let about = self.about();
        let first = about.first().cloned();
        let may = !about.is_empty() && about.iter().filter_map(|i| self.task(i)).all(|t| self.may_change(&t.project));
        let (name, rest) = command.split_once(':').unwrap_or((command, ""));
        let rest = rest.to_owned();
        match name {
            "new" if !rest.is_empty() && !self.alone => {
                self.add_at(&rest, cx);
                return self.adding.is_some();
            }
            "new" => {
                if self.alone {
                    crate::quick::open(cx, None);
                } else {
                    let at = match self.on.as_ref().and_then(|i| self.world.tasks.get(i)) {
                        Some(t) if t.section.is_some() && self.project().is_some() => format!("end:{}", t.section.as_ref().unwrap()),
                        _ => "end:".into(),
                    };
                    self.add_at(&at, cx);
                    return self.adding.is_some();
                }
            }
            "add" => {
                self.add_at("end:", cx);
                if self.adding.is_none() {
                    return false;
                }
                self.entry.update(cx, |f, cx| f.set_text(rest, cx));
                self.enter(cx);
            }
            "quick-add" => {
                if self.read_only() {
                    return false;
                }
                crate::quick::open(cx, self.project());
            }
            "new-project" => crate::forms::project(self, None, crate::forms::In::default(), cx),
            "new-section" => {
                let Some(p) = self.project().filter(|p| self.may_change(p)) else { return false };
                crate::forms::section(self, &p, None, false, cx);
            }
            "new-label" => crate::forms::label(self, None, cx),
            "new-filter" => crate::forms::filter(self, None, (!rest.is_empty()).then(|| rest.as_str().into()), cx),
            "edit-filter" => {
                let Place::Filter(id) = self.place.clone() else { return false };
                crate::forms::filter(self, Some(id), None, cx);
            }
            "edit-project" => {
                let Place::Project(id) = self.place.clone() else { return false };
                crate::forms::project(self, Some(id), crate::forms::In::default(), cx);
            }
            "sync" => hub().sync_now(),
            "stop-sync" => hub().stop(),
            "account" => crate::account::open(self, cx),
            "check-updates" => {
                let to = cx.messenger();
                crate::update::ask(move |said| _ = to.send(Msg::Newer(said)));
            }
            "install-update" => crate::update::install(cx),
            "stop-update" => crate::update::stop(),
            "later-update" => crate::update::later(),
            "update-page" => crate::update::page(),
            "undo" => {
                if self.card.is_some() && card::undo_typing(self, false, cx) {
                    return true;
                }
                self.undo(cx);
            }
            "redo" => {
                if self.card.is_some() && card::undo_typing(self, true, cx) {
                    return true;
                }
                self.redo(cx);
            }
            "delete" if may => self.ask_delete(about, cx),
            "delete-now" if may => self.act(&about, &Act::Delete, cx),
            "search" => {
                let text = if rest.is_empty() { String::new() } else { rest };
                if matches!(self.place, Place::Search(_)) {
                    self.search.update(cx, |f, cx| if text.is_empty() { f.select_all_text(cx) } else { f.set_text(text.clone(), cx) });
                    self.search.focus(cx);
                    if !text.is_empty() {
                        cx.send(Msg::SearchChanged);
                    }
                } else {
                    self.go(Place::Search(text), cx);
                }
            }
            "search-completed" if !rest.is_empty() => {
                self.go(Place::Search(rest), cx);
                if self.place_is_search() && !self.found_done {
                    return self.command("show-completed", cx);
                }
            }
            "complete" => {
                let Some(first) = first else { return false };
                if about.len() == 1 {
                    if self.task(&first).is_none_or(|t| t.uncompletable() || !self.may_change(&t.project)) {
                        return false;
                    }
                    self.check(&first, cx);
                } else {
                    self.act(&about, &Act::Complete, cx);
                    self.chosen.clear();
                }
                if self.card.is_some() {
                    card::done(self, cx);
                }
            }
            "complete-for-good" if may => {
                self.act(&about, &Act::ForGood, cx);
                card::done(self, cx);
            }
            "day" if may && rest == "none" => self.act(&about, &Act::Due(None), cx),
            "day" if may => {
                let Some(d) = self.day(&rest) else { return false };
                self.act(&about, &Act::Day(d), cx);
            }
            "postpone" if may => self.act(&about, &Act::Postpone, cx),
            "reschedule" => {
                let late = self.overdue();
                if late.is_empty() || self.read_only() {
                    return false;
                }
                crate::date::open(self, late, crate::date::What::Reschedule, cx);
            }
            "date" if may => {
                if rest.is_empty() {
                    crate::date::open(self, about, crate::date::What::Date, cx);
                } else {
                    let Some(f) = when::read(&rest, &self.context()) else { return false };
                    self.act(&about, &Act::Due(f.due()), cx);
                }
            }
            "deadline" if may && self.book.shown.limits.deadlines => match rest.as_str() {
                "" => crate::date::open(self, about, crate::date::What::Deadline, cx),
                "none" => self.act(&about, &Act::Deadline(None), cx),
                d => {
                    let Some(d) = self.day(d) else { return false };
                    self.act(&about, &Act::Deadline(Some(d)), cx);
                }
            },
            "duration" if may && self.book.shown.limits.durations => {
                let Ok(minutes) = rest.parse::<i64>() else { return false };
                self.act(&about, &Act::Duration((minutes > 0).then_some(minutes)), cx);
            }
            "priority" if may => match rest.parse::<u8>() {
                Ok(p @ 1..=4) => self.act(&about, &Act::Priority(p), cx),
                _ => self.priority_menu(cx),
            },
            "labels" if may => crate::pick::labels(self, about, cx),
            "label" if may && !rest.is_empty() => {
                let on = !about.iter().filter_map(|i| self.task(i)).all(|t| t.labels.contains(&rest));
                self.act(&about, &Act::Label(rest, on), cx);
            }
            "move" if may => crate::pick::move_to(self, about, cx),
            "move-to" if may => {
                let to = if self.book.shown.sections.contains_key(rest.as_str()) {
                    edit::To::Section(rest.into())
                } else if self.book.shown.projects.contains_key(rest.as_str()) {
                    edit::To::Project(rest.into())
                } else {
                    return false;
                };
                self.act(&about, &Act::Move(to), cx);
            }
            "reminders" if may => {
                let Some(first) = first else { return false };
                crate::remind::open(self, first, cx);
            }
            "sidebar-counts" => {
                self.settings.sidebar_counts = !self.settings.sidebar_counts;
                self.save();
            }
            "plan" => {
                self.settings.plan = !self.settings.plan;
                self.save();
                self.rework(cx);
            }
            "productivity" => crate::goals::open(self, cx),
            "status" => crate::status::open(self, cx),
            "templates" => crate::templates::open(self, cx),
            "import" => crate::files::import(self, None, &rest, cx),
            "export" => {
                let Some(p) = self.project() else { return false };
                crate::files::export(self, p, &rest, cx);
            }
            "backups" => crate::files::backups(self, cx),
            "print" => crate::files::print(self, &rest, cx),
            "location" if may => {
                let Some(first) = first else { return false };
                crate::spot::open(self, first, cx);
            }
            "activity" => {
                let Some(first) = first.filter(|_| !self.alone) else { return false };
                return self.command(&format!("activity-task:{first}"), cx);
            }
            "share" => {
                let Some(p) = self.project() else { return false };
                crate::share::open(self, p, cx);
            }
            "remind" if may => {
                let Some((r, _)) = quick::reminder(&rest, &self.context()) else { return false };
                self.act(&about, &Act::Remind(r), cx);
            }
            "show-subtasks" => {
                let task = if rest.is_empty() { first } else { Some(rest.into()) };
                let Some((id, folded)) = task.and_then(|id| Some((id.clone(), self.folded(&id)?))) else { return false };
                self.fold(&id, !folded, cx);
            }
            "subtask" if may => {
                let Some(first) = first else { return false };
                if self.card.is_some() || self.is_board() || self.is_calendar() || self.project().is_none() {
                    card::open(self, &first, cx);
                    card::new_subtask(self, cx);
                } else {
                    if self.folds_here() || self.folded(&first) == Some(true) {
                        self.fold(&first, false, cx);
                    }
                    self.add_at(&format!("under:{first}"), cx);
                }
            }
            "above" | "below" if may => {
                let Some(first) = first else { return false };
                self.add_at(&format!("{}:{first}", if name == "above" { "before" } else { "after" }), cx);
            }
            "duplicate" if may => match first.as_ref().filter(|_| about.len() == 1).and_then(|i| self.book.shown.tasks.get(i)) {
                Some(t) => {
                    let (step, id) = edit::duplicate(&self.book.shown, t);
                    self.change(step, After::Show(id), cx);
                }
                None => self.act(&about, &Act::Duplicate, cx),
            },
            "move-up" | "move-down" if may => {
                let Some(first) = first.filter(|_| about.len() == 1) else { return false };
                let Some(to) = list::beside(self, &first, name == "move-up") else { return false };
                list::drop_on(self, &[first], to, cx);
            }
            "indent" | "outdent" => {
                let Some(t) = first.as_ref().and_then(|i| self.book.shown.tasks.get(i)).filter(|t| self.may_change(&t.project)) else { return false };
                let step = if name == "indent" { edit::indent(&self.book.shown, t) } else { edit::outdent(&self.book.shown, t) };
                let Some(step) = step else { return false };
                self.change(step, After::Step, cx);
            }
            "copy-link" if first.is_some() => {
                let links: Vec<String> = about.iter().map(|i| acts::address("task", i)).collect();
                crate::view::copy(links.join("\n"));
            }
            "copy-text" if first.is_some() => crate::view::copy(acts::as_text(&self.book.shown, &about, &self.now)),
            "open-window" => {
                let Some(first) = first else { return false };
                self.open_window(&first, cx);
            }
            "open-link" => {
                // (By its address: a sync may have changed the text while
                // the menu was open.)
                let Some(t) = first.as_ref().filter(|_| about.len() == 1).and_then(|i| self.task(i)) else { return false };
                let links = crate::markdown::links(t.name(), &t.description);
                let Some((_, to)) = links.iter().find(|(_, to)| rest.is_empty() || *to == rest) else { return false };
                olo_kit::links::open_with_policy(to, olo_kit::links::Policy::WebOnly);
            }
            "open-web" => {
                let Some(first) = first else { return false };
                olo_kit::links::open_with_policy(&acts::address("task", &first), olo_kit::links::Policy::WebOnly);
            }
            "rename" => self.rename(cx),
            // On the task that has the keyboard, else on the project.
            "comment" => {
                match (first, self.project()) {
                    (Some(id), _) => card::open(self, &id, cx),
                    (None, _) if self.card.is_some() => {}
                    (None, Some(p)) if card::comments(self, &p, cx) => {}
                    _ => return false,
                }
                card::comment(self, &rest, cx);
            }
            "send-comment" => card::send(self, cx),
            "back" => {
                if self.card.is_some() && !self.alone {
                    card::close(self, cx);
                    return true;
                }
                let Some(p) = self.back.pop() else { return false };
                self.forward.push(std::mem::replace(&mut self.place, p));
                self.arrive(cx);
            }
            "forward" => {
                let Some(p) = self.forward.pop() else { return false };
                self.back.push(std::mem::replace(&mut self.place, p));
                self.arrive(cx);
            }
            "place" => {
                let Some(p) = place_of(&rest, &self.book.shown) else { return false };
                self.go(p, cx);
            }
            "quick-find" => {
                if !crate::find::open(self, &rest, cx) {
                    return false;
                }
                // (⌘K too: an “e” typed on behind it is for the field.)
                self.opening = Some(Instant::now());
            }
            "layout" => {
                let to = match Layout::ALL.into_iter().find(|l| l.word() == rest) {
                    Some(l) => l,
                    // (The next one the plan has.)
                    None => {
                        let all: Vec<Layout> = Layout::ALL.into_iter().filter(|l| self.place.allows(*l, &self.book.shown)).collect();
                        let at = all.iter().position(|l| *l == self.place.layout(&self.book.shown)).unwrap_or(0);
                        all[(at + 1) % all.len()]
                    }
                };
                return self.set_layout(to, cx);
            }
            "group" => {
                let by = tickbox_core::look::By::at(&self.place, &self.book.shown).into_iter().find(|b| b.word() == rest);
                if by.is_none() && !rest.is_empty() {
                    return false;
                }
                self.set_view(serde_json::json!({ "grouped_by": by.map(|b| b.word()) }), cx);
            }
            n if n.starts_with("only-") => return self.set_only(n, &rest, cx),
            "view-for-all" if !self.read_only() => {
                let world = &self.book.shown;
                let Some(p) = self.place.project(world).and_then(|p| world.projects.get(p)).filter(|p| p.assigns()) else { return false };
                let step = edit::view_for_all(world, &p.id, &p.view, &self.place.view(world));
                self.change(step, After::Step, cx);
            }
            "display" => crate::display::open(self, cx),
            "show-completed" => {
                if matches!(self.place, Place::Search(_)) {
                    self.found_done = !self.found_done;
                    self.rework(cx);
                    if self.found_done {
                        list::reach(self, cx);
                    }
                } else {
                    let on = !self.show_completed();
                    self.set_view(serde_json::json!({ "show_completed_tasks": on }), cx);
                    if on {
                        self.fetch_shown();
                    }
                }
            }
            "sort" => {
                let (rest, way) = rest.split_once(':').unwrap_or((&rest, ""));
                let Some(by) = By::ALL.into_iter().find(|b| b.word() == rest) else { return false };
                let down = way == "desc" || way.is_empty() && by.descends();
                // (Todoist's own way has no name in its API.)
                let by = (by != By::Smart).then(|| by.word());
                self.set_view(serde_json::json!({ "sorted_by": by, "sort_order": if down { "desc" } else { "asc" } }), cx);
            }
            "column" => return crate::table::toggle(self, &rest, cx),
            "descending" => self.set_view(serde_json::json!({ "sort_order": if rest == "true" { "desc" } else { "asc" } }), cx),
            "calendar-days" | "calendar-colour" => {
                let mut c = self.place.view(&self.book.shown).calendar;
                if name == "calendar-days" {
                    match rest.parse::<u8>() {
                        Ok(0) => c.month = true,
                        Ok(n @ (1 | 3 | 7)) => (c.month, c.days) = (false, n),
                        _ => return false,
                    }
                } else {
                    let Some(t) = Tint::ALL.into_iter().find(|t| t.word() == rest) else { return false };
                    c.color = t;
                }
                self.set_view(serde_json::json!({ "calendar_settings": c.json() }), cx);
            }
            "reset-display" => {
                let world = &self.book.shown;
                let Some((kind, object)) = self.place.view_name(world) else { return false };
                let step = edit::reset_view(world, &kind.to_uppercase(), object.as_deref());
                self.look(step, cx);
            }
            "assign" if may => {
                let mine = self.book.shown.user.id.clone();
                let who: Option<Id> = match rest.as_str() {
                    "" => {
                        crate::pick::assign(self, about, cx);
                        return true;
                    }
                    "nobody" => None,
                    "me" => Some(mine),
                    p => Some(p.into()),
                };
                self.act(&about, &Act::Assign(who), cx);
            }
            "read-only" => {
                let on = rest != "off";
                hub().with(
                    move |s| s.set_meta("read_only", if on { "1" } else { "0" }),
                    |_| {
                        hub().refresh();
                        hub().soon();
                    },
                );
            }
            // notify:comments:off, or background:off for all of it.
            "background" | "notify" => {
                let (word, on) = rest.rsplit_once(':').unwrap_or(("", &rest));
                let on = on != "off";
                if name == "background" {
                    self.settings.background = on;
                } else if !self.settings.tell(word, on) {
                    return false;
                }
                self.save();
                if self.settings.background {
                    // (Once the file says so.)
                    olo_kit::store::flush();
                    self.look_for_service(cx);
                } else {
                    crate::service::forget();
                }
            }
            // From Quick Add.
            "added" => self.point_out(&rest.as_str().into(), cx),
            // From another program: a task's ID, a place, or the comments on
            // a project.
            "show" => {
                let id = self.book.now(&rest);
                if self.starting.is_some() {
                    cx.after(Duration::from_millis(50), Msg::Command(command.to_owned()));
                } else if self.task(&id).is_some() {
                    card::open(self, &id, cx);
                    if let Some(c) = self.card.as_mut().filter(|c| c.task() == Some(&id)) {
                        c.from_outside = true;
                    }
                } else if let Some(p) = rest.strip_prefix("comments:") {
                    return card::comments(self, &p.into(), cx);
                } else if let Some(p) = place_of(&rest, &self.book.shown) {
                    self.go(p, cx);
                } else {
                    return false;
                }
            }
            "shortcuts" => crate::panel::shortcuts(&mut self.picker),
            "fold-all" => {
                let ids: Vec<Id> = self.groups.iter().flat_map(|g| g.rows.iter()).filter(|r| r.folds && !r.folded).map(|r| r.task.id.clone()).collect();
                if self.folds_here() {
                    let here = self.row_ids();
                    self.opened.retain(|id| !here.contains(id));
                    self.here.now();
                    self.rework(cx);
                } else if self.read_only() {
                    self.folds.extend(ids.into_iter().map(|i| (i, true)));
                    self.rework(cx);
                } else {
                    let step = Step::all(edit::Did::Fold, ids.iter().filter_map(|i| self.world.tasks.get(i)).map(|t| edit::fold(t, true)));
                    self.change(step, After::Quiet, cx);
                }
            }
            "bigger" | "smaller" | "default-size" | "text-size" => {
                let z = sized();
                let text = match name {
                    "bigger" => z.text() + 1,
                    "smaller" => z.text() - 1,
                    "text-size" => match rest.parse() {
                        Ok(n) => n,
                        Err(_) => return false,
                    },
                    _ => sizes::USUAL_TEXT,
                };
                self.resize(Sizes::new(text, z.spacing), cx);
            }
            "spacing" => {
                let Some(to) = Spacing::of(&rest) else { return false };
                self.resize(Sizes::new(sized().text(), to), cx);
            }
            "animations" => {
                self.settings.animations = rest != "off";
                motion::set(self.settings.animations);
                self.save();
            }
            "updates" => {
                self.settings.updates = if rest.is_empty() { !self.settings.updates } else { rest != "off" };
                self.save();
                hub().look_for_news(self.settings.updates);
            }
            "sidebar" => {
                if self.pane.alone() {
                    self.pane.toggle();
                } else {
                    self.settings.sidebar = !self.settings.sidebar;
                    self.save();
                }
                cx.invalidate();
            }
            "select" => {
                self.on = Some(self.book.now(&rest)).filter(|i| self.task(i).is_some());
                if let Some(id) = self.on.clone() {
                    self.reveal(&id);
                }
                cx.invalidate();
            }
            "choose" => {
                let id = self.book.now(&rest);
                self.choose(&id, false, cx);
            }
            "let-go" => {
                self.chosen.clear();
                cx.invalidate();
            }
            "open" => {
                let id = if rest.is_empty() { first } else { Some(self.book.now(&rest)) };
                let Some(id) = id.filter(|i| self.task(i).is_some()) else { return false };
                card::open(self, &id, cx);
            }
            "close-card" => card::close(self, cx),
            "previous" | "next" => card::beside(self, if name == "next" { 1 } else { -1 }, cx),
            "paste" => {
                if self.adding.is_some() && self.entry.is_focused(cx) {
                    let to = cx.messenger();
                    olo_kit::clipboard::paste_item(move |item| {
                        if let Some(text) = item.and_then(|i| i.text()) {
                            to.send(Msg::Pasted(text));
                        }
                    });
                } else if self.card.is_some() {
                    card::paste(self, cx);
                } else {
                    return false;
                }
            }
            "retry" | "discard" => {
                let Ok(seq) = rest.parse::<i64>() else { return false };
                let retry = name == "retry";
                hub().with(move |s| if retry { s.retry(seq) } else { s.discard(seq) }, move |_| hub().soon());
            }
            "ask-discard" => {
                let Ok(seq) = rest.parse::<i64>() else { return false };
                list::ask_discard(seq, cx);
            }
            "forget" => {
                let Some((kind, id)) = rest.split_once(':') else { return false };
                let (kind, id) = (kind.to_owned(), Id::from(id));
                if !self.book.lost.iter().any(|l| l.kind == kind && *l.id == *id) {
                    return false;
                }
                hub().with(move |s| s.forget(&kind, &id), |_| hub().refresh());
            }
            "start-service" => {
                self.service = None;
                self.look_for_service(cx);
            }
            "sign-in" => crate::account::sign_in(self, cx),
            "close" => cx.close_window(),
            "quit" => {
                card::keep_last(self, cx);
                crate::find::keep(self);
                olo_kit::quit();
            }
            _ => return crate::side::command(self, name, &rest, cx),
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> olo_kit::Element {
        crate::view::body(self, cx)
    }

    fn window_activated(&mut self, active: bool, cx: &mut Cx<Self>) {
        self.opening = None;
        if self.active != active {
            self.active = active;
            hub().front(active);
        }
        if active {
            hub().look_for_news(self.settings.updates);
            self.tick(cx);
            if let Some(c) = self.found.take() {
                self.command(&c, cx);
            }
        } else {
            card::keep_behind(self, cx);
            crate::find::keep(self);
        }
    }

    fn window_closing(&mut self, cx: &mut Cx<Self>) {
        card::keep_last(self, cx);
        crate::find::keep(self);
        if std::mem::take(&mut self.active) {
            hub().front(false);
        }
    }

    fn save_state(&mut self, cx: &mut Cx<Self>) -> Option<String> {
        let ids = |l: &[Id]| l.iter().map(|i| i.to_string()).collect();
        let task = self.card.as_ref().filter(|_| self.alone).and_then(|c| self.task(c.task()?));
        serde_json::to_string(&Kept::Main(Box::new(Saved {
            place: place_word(&self.place),
            on: self.on.as_ref().map(|i| i.to_string()),
            chosen: ids(&self.chosen),
            entry: self.entry.read(cx).text().to_owned(),
            meant: self.meant.clone(),
            adding: self.adding.as_ref().map(Self::adding_word),
            card: card::saved(self, cx),
            alone: self.alone,
            title: task.map(|t| crate::markdown::plain(t.name())).unwrap_or_default(),
            from: self.from.or(self.cal.from).map(|d| d.to_string()),
            history: self.history.save(),
            opened: self.opened.iter().map(|i| i.to_string()).collect(),
        })))
        .ok()
    }
}

impl Main {
    /// The tasks shown that were due before today, however they are put
    /// together: grouped by priority they have no heading of their own.
    pub fn overdue(&self) -> Vec<Id> {
        let (today, tz) = (self.now.date(), self.now.time_zone());
        let mut seen = HashSet::new();
        let late = self.groups.iter().flat_map(|g| g.own()).map(|r| &r.task).filter(|t| !t.checked && !self.lingering.contains_key(&t.id) && t.day(tz).is_some_and(|d| d < today));
        late.filter(|t| seen.insert(t.id.clone())).map(|t| t.id.clone()).collect()
    }

    /// Whether a click on the date of a task in the list changes it.
    pub fn date_opens(&self, t: &Task) -> bool {
        !t.checked && !t.closing && !self.lingering.contains_key(&t.id) && self.may_change(&t.project)
    }

    /// Where a panel about these tasks hangs: at what was pressed for it,
    /// else at that field of the task that is open, else at the task that
    /// has the keyboard, in whatever way the place shows it.
    pub fn place_for_panel(&self, ids: &[Id], about: crate::panel::About) -> Option<Bounds<Pixels>> {
        if self.pressed_at.is_some() {
            return self.pressed_at;
        }
        if let Some(c) = &self.card {
            // (For more than the task that is open there is no such field.)
            return c.at[about as usize].get().filter(|_| ids.len() == 1);
        }
        let (id, date) = (self.on.as_ref()?, about == crate::panel::About::Date);
        if self.is_calendar() {
            crate::cal::place_of(self, id)
        } else if self.is_board() {
            board::part_of(self, id, date)
        } else {
            list::part_of(self, id, date)
        }
    }

    /// The priorities as a menu, by the row they are for.
    fn priority_menu(&mut self, cx: &mut Cx<Self>) {
        let m = self.priority_items();
        let at = self.on.clone().and_then(|id| list::place_of(self, &id)).unwrap_or_else(|| cx.mouse_position());
        let view = cx.view_ref();
        olo_kit::menu::context_menu(cx, m, at, move |cmd, cx| {
            let cmd = cmd.to_owned();
            view.update(cx, move |v: &mut Main, cx| _ = v.command(&cmd, cx));
        });
    }

    /// How the place is sorted, said when a drag can't move a row there.
    pub fn sorted_by(&self) -> String {
        crate::display::sort_name(Sort::of(&self.place, &self.book.shown).by).to_lowercase()
    }

    /// The changes Todoist refused, by the task they are about.
    pub fn refused(&self) -> HashSet<Id> {
        self.book.undecided().filter_map(|q| q.command.about()).collect()
    }

    /// The tasks with a change that can't be on its way now.
    pub fn stuck(&self) -> HashSet<Id> {
        if !self.sync.stuck() {
            return HashSet::new();
        }
        self.book.queue.iter().filter(|q| q.unsent()).flat_map(|q| about_of(&q.command)).collect()
    }
}

/// What a command is about: the task itself, or the one a comment or a
/// reminder hangs on.
pub fn about_of(c: &Command) -> Vec<Id> {
    c.about().into_iter().chain(c.args.get("item_id").and_then(serde_json::Value::as_str).map(Into::into)).collect()
}
