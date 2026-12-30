//! What the small windows share: how they open, their buttons, and the
//! list with a field over it that finds a project, a section or a label.

use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use olo_kit::{
    Bounds, Child, ClickEvent, Corner, Cx, Element, FocusHandle, InteractiveElement as _, IntoElement as _, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Painter, ParentElement as _,
    Pixels, Point, ScrollHandle, SharedString, Styled as _, TextInput as _, View, WindowCx, WindowHandle, WindowKind, WindowOptions, WindowSpec, agent, canvas, div, metrics as m, open_window, point,
    px, size, style, theme,
    widgets::{Button, ScrollView, StringView, TextControl, TextField, TextFieldEvent, button_width, open_alert, text_field},
};
use olo_sync::Mutex;
use tickbox_core::when::fold;

use crate::{
    marks::{self, Mark},
    words::w,
};

/// Closes the small window a view has open.
pub type Closer = Box<dyn Fn()>;

thread_local! {
    /// How many windows this thread's window has opened that take the
    /// keyboard.
    static OPENED: Cell<u64> = const { Cell::new(0) };
}

/// What was typed for a window that hadn't the keyboard yet.
static AHEAD: Mutex<String> = Mutex::new(String::new());

/// A window opens, and will have the keyboard.
pub fn opens() {
    OPENED.set(OPENED.get() + 1);
    AHEAD.lock().unwrap().clear();
}

pub fn opened() -> u64 {
    OPENED.get()
}

/// Changes what is typed for a window that has no keyboard yet.
pub fn ahead(change: impl FnOnce(&mut String)) {
    change(&mut AHEAD.lock().unwrap());
}

/// A window has the keyboard now: what was typed for it goes into its field.
pub fn catch_up<V: View>(field: &Child<TextField>, cx: &mut Cx<V>) {
    let typed = std::mem::take(&mut *AHEAD.lock().unwrap());
    if !typed.is_empty() {
        field.update(cx, |f, cx| f.insert_text(&typed, cx));
    }
}

type Open = Box<dyn Fn() -> bool + Send>;

/// The small windows that keep nothing of what is typed in them.
static FORMS: Mutex<Vec<Open>> = Mutex::new(Vec::new());

/// Counts a window among the forms while it is open.
pub fn form_opened<V: View>(window: &WindowHandle<V>) {
    let window = window.clone();
    FORMS.lock().unwrap().push(Box::new(move || window.is_open()));
}

/// What a panel that hangs has while it is there. It shares its looper with
/// the window it hangs in, and a handle's `is_open` asks for the looper.
struct Here;

impl Here {
    /// Counts what holds it among the forms.
    fn new() -> Arc<Here> {
        let here = Arc::new(Here);
        let there = Arc::downgrade(&here);
        FORMS.lock().unwrap().push(Box::new(move || there.strong_count() > 0));
        here
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        olo_kit::upgrade_may_be_free();
    }
}

/// Whether someone is filling in a form: the app becomes a newer one
/// once they are done.
pub fn form_open() -> bool {
    let mut forms = FORMS.lock().unwrap();
    forms.retain(|open| open());
    !forms.is_empty()
}

/// Opens a small window for some tasks. One that was open for others
/// closes.
pub fn open<V: View>(kept: &mut Option<Closer>, title: impl Into<SharedString>, wide: f32, build: impl FnOnce(&mut Cx<V>) -> V + Send + 'static) {
    if let Some(close) = kept.take() {
        close();
    }
    opens();
    let window = open_window(small(title, wide).child(), build);
    form_opened(&window);
    *kept = Some(Box::new(move || window.with(|cx| cx.close_window())));
}

/// From what a panel hangs from to the panel.
const GAP: f32 = 4.0;
/// How far from a date's left a panel beside it begins: the title over the
/// date can be read, and on a board it is about where the card ends.
const TITLE: f32 = 200.0;
/// How long a panel waits, unseen, for the height of what it shows.
const WAIT: Duration = Duration::from_millis(300);

/// Closes a panel that hangs. False: it had gone already.
type Shut = Box<dyn Fn(&mut WindowCx) -> bool>;

/// The panel that hangs in a window, for the presses in that window.
#[derive(Default)]
struct Hanging {
    open: Option<Shut>,
    /// The last press put it away.
    shut: bool,
}

/// Opens a small window as a menu opens: under the part `at` of the window
/// `cx` is, or over it where there is no room below. Where there may be
/// room for neither (`high` is about how high it gets), it is beside it. It
/// has no tab, and a press beside it puts it away. When nothing says where,
/// or the window isn't the one in use (a program asked, and the keyboard is
/// somebody else's), it is a dialog.
pub fn hang<V: View>(
    kept: &mut Option<Closer>,
    title: impl Into<SharedString>,
    (wide, high): (f32, f32),
    at: Option<Bounds<Pixels>>,
    cx: &mut WindowCx,
    build: impl FnOnce(&mut Cx<V>) -> V + Send + 'static,
) {
    let Some(from) = at.filter(|_| cx.is_window_active()) else { return open(kept, title, wide, build) };
    if let Some(close) = kept.take() {
        close();
    }
    // (At once: a menu can't open beside another that is still there.)
    if let Some(close) = cx.window_state::<Hanging>().open.take() {
        close(cx);
    }
    let window = cx.viewport_size();
    let (anchor, corner) = if clear(from, window.height, px(high + GAP), px(olo_kit::screen_room())) {
        // (One that would reach past the window's right edge has its own
        // right edge under that of what it hangs from.)
        let left = if from.left() + px(wide) > window.width - px(m::WINDOW_INSET) { (from.right() - px(wide)).max(px(0.0)) } else { from.left() };
        (Bounds { origin: point(left, from.top() - px(GAP)), size: size(px(wide), from.size.height + px(2.0 * GAP)) }, Corner::BottomLeft)
    } else {
        let right = (from.left() + px(TITLE)).min(window.width).max(from.right());
        (Bounds { origin: point(from.left() - px(GAP), from.top()), size: size(right - from.left() + px(2.0 * GAP), from.size.height) }, Corner::TopRight)
    };
    let kind = WindowKind::Popup { parent: cx.window_id(), anchor, corner, offset: Point::default() };
    let spec = WindowSpec { kind, ..WindowSpec::new(title, wide, 400.0) };
    opens();
    let Some(window) = cx.open_window_here(spec, move |cx| Hung::new(cx, wide, build)) else { return };
    cx.window_state::<Hanging>().open = Some(Box::new(move |cx| window.with(cx, |cx| cx.close_window()).is_some()));
    let handle = window.handle(cx);
    *kept = Some(Box::new(move || handle.with(|cx| cx.close_window())));
}

/// Whether something so `high` surely has room under or over `from`, in a
/// window or on a screen that high. A window isn't told where on the screen
/// it is, nor where a popup went. Without room on either side Olo slides one
/// until it fits, over what it hangs from.
fn clear(from: Bounds<Pixels>, window: Pixels, high: Pixels, screen: Pixels) -> bool {
    let in_window = high <= window - from.bottom() || high <= from.top();
    in_window || from.size.height + high * 2.0 <= screen
}

/// A press in a window: a panel that hangs in it goes.
pub fn press_in(cx: &mut WindowCx) {
    let open = cx.window_state::<Hanging>().open.take();
    let shut = open.is_some_and(|close| close(cx));
    cx.window_state::<Hanging>().shut = shut;
    if shut {
        cx.stop_propagation();
    }
}

/// The last thing in a window with panels, over all of it: a press that
/// put one away does nothing to what is under it. (The frontmost thing has
/// a press also when it was stopped, and a click is told apart from its
/// press. So both end here.)
pub fn guard() -> Element {
    div()
        .absolute()
        .inset_0()
        .on_any_mouse_down(|_, _| {})
        .on_click(|_, cx| {
            if cx.window_state::<Hanging>().shut {
                cx.stop_propagation();
            }
        })
        .into_element()
}

/// What of a task a panel is about: it hangs at that field of an open one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Date,
    Deadline,
    Project,
    Person,
    Labels,
    Reminders,
}

impl About {
    pub const ALL: usize = About::Reminders as usize + 1;
}

/// Where something in the window is, as last drawn.
pub type Seen = Rc<Cell<Option<Bounds<Pixels>>>>;

/// `child`, and where it is: for a key that opens a panel under it.
pub fn seen(at: Seen, child: impl olo_kit::IntoElement) -> Element {
    div().relative().child(canvas(move |_, b| at.set(Some(b))).absolute().inset_0()).child(child).into_element()
}

/// The frame of a panel that hangs. It is as tall as what it shows, and
/// scrolls when the screen has less room than that.
struct Hung<V: View> {
    inside: Child<V>,
    wide: f32,
    /// How high what it shows is.
    need: f32,
    /// The height it asked for.
    asked: Option<f32>,
    scroll: ScrollHandle,
    _here: Arc<Here>,
}

enum Fit {
    Need(f32),
    Sized,
}

impl<V: View> Hung<V> {
    fn new(cx: &mut Cx<Self>, wide: f32, build: impl FnOnce(&mut Cx<V>) -> V) -> Hung<V> {
        let inside = cx.new_view(build);
        cx.set_main_view(&inside);
        // (It isn't seen in a height that it doesn't keep.)
        cx.hold_commit(WAIT);
        Hung { inside, wide, need: 0.0, asked: None, scroll: ScrollHandle::new(), _here: Here::new() }
    }
}

impl<V: View> View for Hung<V> {
    type Message = Fit;

    fn message(&mut self, fit: Fit, cx: &mut Cx<Self>) {
        if let Fit::Need(high) = fit {
            self.need = high.ceil();
        }
        if self.need <= 0.0 {
            return;
        }
        let high = self.need.min(olo_kit::screen_room());
        if (f32::from(cx.viewport_size().height) - high).abs() <= 0.5 {
            self.asked = None;
            cx.release_commit();
        } else if self.asked != Some(high) {
            self.asked = Some(high);
            cx.hold_commit(WAIT);
            cx.resize_window(size(px(self.wide), px(high)));
        }
        cx.invalidate();
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let inside = div().w_full().flex_shrink_0().on_bounds_changed(cx.msg_with(|b: &Bounds<Pixels>| Fit::Need(f32::from(b.size.height)))).child(self.inside.element());
        let rim = canvas(|g, b| style::frame_rect(g, style::snap(g, b), style::c(theme::palette().frame_focused[0]))).paint_key(0).absolute().inset_0();
        let shown = if self.need > olo_kit::screen_room() { ScrollView::new(&self.scroll).border(false).auto_hide(true).child(inside).into_element() } else { inside.into_element() };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(style::c(p.panel_background))
            .font_family(style::UI_FONT)
            .text_size(px(style::PLAIN_SIZE))
            .line_height(olo_kit::relative(style::LINE_HEIGHT))
            .text_color(style::c(p.panel_text))
            .on_bounds_changed(cx.msg_with(|_: &Bounds<Pixels>| Fit::Sized))
            // (A press puts a menu of one of its fields away, and does
            // nothing else.)
            .on_window_mouse_down(|_, cx| {
                let open = olo_kit::menu::shown(cx).is_some();
                cx.window_state::<Hanging>().shut = open;
                if open {
                    olo_kit::menu::put_away(cx);
                    cx.stop_propagation();
                }
            })
            .on_key_down(|e: &KeyDownEvent, cx| {
                if e.keystroke.key == "w" && crate::win::with_command(&e.keystroke.modifiers) {
                    cx.close_window();
                    cx.stop_propagation();
                }
            })
            .child(shown)
            .child(rim)
            .child(guard())
            .into_element()
    }
}

/// Cancel and the verb, at the foot of a form.
pub fn buttons<V: View>(verb: SharedString, enabled: bool, cx: &mut Cx<V>, cancel: impl Fn(&mut V, &mut Cx<V>) + 'static, done: impl Fn(&mut V, &mut Cx<V>) + 'static) -> Element {
    let least = button_width(&verb, false).max(button_width(&w("Cancel"), false));
    div()
        .mt(px(m::SPACING))
        .flex()
        .justify_end()
        .gap(px(m::SPACING))
        .child(Button::new(w("Cancel")).id("cancel").min_width(least).on_click(cx.listener(move |v: &mut V, _: &ClickEvent, cx| cancel(v, cx))))
        .child(Button::new(verb).id("done").default(true).enabled(enabled).min_width(least).on_click(cx.listener(move |v: &mut V, _: &ClickEvent, cx| done(v, cx))))
        .into_element()
}

/// A small window as tall as what it shows, which grows and shrinks with
/// it.
pub fn small(title: impl Into<SharedString>, wide: f32) -> WindowOptions {
    WindowOptions { fixed: true, ..WindowOptions::new(title, wide, 60.0).dialog() }
}

/// How wide a column of labels is: `least`, or what the widest needs.
pub fn labels(least: f32, all: &[SharedString]) -> f32 {
    let font = style::ui_font(olo_kit::FontWeight::NORMAL);
    (all.iter().map(|l| style::text_width_app(l, style::PLAIN_SIZE, &font)).fold(0.0, f32::max).ceil() + m::LABEL_GAP).max(least)
}

/// What has the keyboard in a form while nothing in it does.
#[derive(Default)]
struct Frame(FocusHandle);

/// The frame of a form: its inset, its gaps, and Escape. It has the
/// keyboard itself while no field does: without it Escape goes nowhere.
pub fn form<V: View>(cx: &mut Cx<V>) -> olo_kit::Element {
    let frame = cx.window_state::<Frame>().0.clone();
    frame.focus_if_none(cx);
    div()
        .w_full()
        .p(px(m::WINDOW_INSET))
        .flex()
        .flex_col()
        .gap(px(m::STACK))
        .on_key_down(cx.listener(|_: &mut V, e: &KeyDownEvent, cx| {
            if e.keystroke.key == "escape" {
                cx.stop_propagation();
                cx.close_window();
            }
        }))
        .track_focus(&frame)
}

/// A quiet line that says something under a field.
pub fn note(said: impl Into<SharedString>, trouble: bool) -> Element {
    let p = theme::palette();
    let text = StringView::new(said).small(true).wrap(true);
    let text = if trouble { text.color(style::c(p.hue_text(olo_theme::Hue::Red))) } else { text.dim(true) };
    div().min_h(px(16.0)).child(text).into_element()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sign {
    None,
    Label(String),
    Icon(&'static str),
    /// Its picture, if it has one, and its colour.
    Project(Option<String>, String),
    Funnel(String),
    Person(String),
    /// A task's circle, in the colour of its priority.
    Task(u8),
    /// A drawing in the ink of its row.
    Mark(Mark),
    /// A command that is on.
    Checked,
    /// None, for a name in line with those that have one.
    Blank,
}

impl Sign {
    pub fn of(p: &tickbox_core::model::Project) -> Sign {
        if p.inbox { Sign::Icon("folder") } else { Sign::Project(p.icon.clone(), p.color.clone()) }
    }

    /// In a square of 16 round `(x + 8, cy)`, on this ground.
    pub fn paint(&self, g: &mut Painter, x: Pixels, cy: Pixels, ground: olo_theme::Rgba) {
        let middle = point(x + px(8.0), cy);
        let r = style::snap_centred(g, middle, 16.0, 16.0);
        match self {
            Sign::None => {}
            Sign::Label(c) => marks::tag(g, x + px(1.0), cy, 14.0, marks::colour(c, ground), ground),
            Sign::Project(None, c) => marks::dot(g, middle, marks::colour(c, ground)),
            Sign::Project(Some(i), c) => {
                if !crate::signs::paint(g, r, i, style::c(marks::colour(c, ground)), ground) {
                    marks::dot(g, middle, marks::colour(c, ground));
                }
            }
            Sign::Icon(name) => _ = olo_kit::icons::paint(g, r, name),
            Sign::Funnel(c) => crate::signs::funnel(g, r, style::c(marks::colour(c, ground))),
            Sign::Person(name) => marks::person(g, middle, 16.0, name, name, ground),
            Sign::Task(p) => marks::check(g, middle, 14.0, *p, false, ground, &theme::palette()),
            // (These need the ink of the row: see `Pick::paint`.)
            Sign::Mark(_) | Sign::Checked | Sign::Blank => {}
        }
    }
}

/// A row of a list to pick from.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub key: String,
    pub name: String,
    pub depth: usize,
    pub sign: Sign,
    /// Where it is, dim at the right.
    pub more: String,
    /// A check mark, in a list to choose several from.
    pub on: Option<bool>,
    pub heading: bool,
}

impl Item {
    pub fn new(key: impl Into<String>, name: impl Into<String>, sign: Sign) -> Item {
        Item { key: key.into(), name: name.into(), depth: 0, sign, more: String::new(), on: None, heading: false }
    }
}

const ROW: f32 = 24.0;
const MOST: usize = 12;
/// The rows of a list that finds more than names.
const FOUND: usize = 14;
/// The key of the row that makes a new one of what was typed.
pub const NEW: &str = "+";

type Done = Box<dyn Fn(&str, bool)>;
/// Makes the rows for what is typed.
type Find = Box<dyn Fn(&str) -> Vec<Item> + Send>;

pub struct Pick {
    field: Child<TextField>,
    all: Vec<Item>,
    shown: Vec<Item>,
    at: usize,
    hover: Option<usize>,
    scroll: ScrollHandle,
    empty: SharedString,
    /// Several can be chosen: the window stays.
    several: bool,
    /// What the row says that makes a new one, "New Label “{}”".
    new: Option<&'static str>,
    /// How many rows it has room for, whatever is typed.
    rows: usize,
    /// In place of `all`: what there is depends on what is typed.
    find: Option<Find>,
    done: Done,
}

pub struct List {
    pub name: SharedString,
    pub items: Vec<Item>,
    pub empty: SharedString,
    pub several: bool,
    pub new: Option<&'static str>,
}

impl List {
    fn rows(&self) -> usize {
        self.items.len().clamp(3, MOST)
    }
}

/// Opens a list to pick from at the part `at` of the window, as [`hang`]
/// does. What `done` hears is what [`Pick::new`] says.
pub fn pick(kept: &mut Option<Closer>, title: impl Into<SharedString>, wide: f32, list: List, at: Option<Bounds<Pixels>>, cx: &mut WindowCx, done: impl Fn(&str, bool) + Send + 'static) {
    let high = 2.0 * m::SPACING + m::CONTROL_HEIGHT + m::STACK + room(list.rows());
    hang(kept, title, (wide, high), at, cx, move |cx| Pick::new(cx, list, done));
}

/// The height of so many rows in their frame.
fn room(rows: usize) -> f32 {
    rows as f32 * ROW + 4.0
}

/// Opens a list whose rows `find` makes of what is typed, in the middle of
/// the window and a little above that. What `done` hears is what
/// [`Pick::new`] says.
pub fn find(
    kept: &mut Option<Closer>,
    name: SharedString,
    hint: SharedString,
    typed: String,
    cx: &mut WindowCx,
    find: impl Fn(&str) -> Vec<Item> + Send + 'static,
    done: impl Fn(&str, bool) + Send + 'static,
) {
    let window = cx.viewport_size();
    let (width, height) = (f32::from(window.width), f32::from(window.height));
    let wide = (width - 2.0 * m::WINDOW_INSET).clamp(300.0, 520.0);
    // (On a low screen the list has fewer rows. It scrolls, and what is
    // around it doesn't.)
    let around = 2.0 * m::SPACING + m::CONTROL_HEIGHT + m::STACK + room(0);
    let rows = (((olo_kit::screen_room() - around) / ROW) as usize).clamp(3, FOUND);
    let high = around + rows as f32 * ROW;
    let top = ((height - high) / 3.0).max(0.0).floor();
    let at = Bounds { origin: point(px(((width - wide) / 2.0).max(0.0).floor()), px(top)), size: size(px(wide), px(0.0)) };
    hang(kept, name.clone(), (wide, high), Some(at), cx, move |cx| Pick::finding(cx, (name, hint), &typed, rows, Box::new(find), done));
}

impl Pick {
    /// `done` hears the key of what was picked, and in a list of several
    /// whether it is on now. For a new one it hears `+` and the name.
    pub fn new(cx: &mut Cx<Pick>, l: List, done: impl Fn(&str, bool) + 'static) -> Pick {
        let field = text_field(cx, |f| f.name(l.name.clone()).hint(w("Find")).no_controls().pass_empty_up_down());
        cx.subscribe(&field, |v: &mut Pick, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Entered => v.take(cx),
            TextFieldEvent::Changed => {
                v.at = 0;
                v.find(cx);
                v.scroll.reveal_span(px(0.0), px(ROW));
            }
            _ => {}
        });
        field.focus(cx);
        let rows = l.rows();
        let mut v =
            Pick { field, rows, all: l.items, shown: Vec::new(), at: 0, hover: None, scroll: ScrollHandle::new(), empty: l.empty, several: l.several, new: l.new, find: None, done: Box::new(done) };
        v.find(cx);
        v
    }

    /// One whose rows `find` makes of what is typed, `typed` to begin with.
    fn finding(cx: &mut Cx<Pick>, (name, hint): (SharedString, SharedString), typed: &str, rows: usize, find: Find, done: impl Fn(&str, bool) + 'static) -> Pick {
        let mut v = Pick::new(cx, List { name, items: Vec::new(), empty: SharedString::default(), several: false, new: None }, done);
        (v.rows, v.find) = (rows, Some(find));
        v.field.update(cx, |f, cx| {
            f.set_hint(hint, cx);
            f.set_text(typed, cx);
        });
        v.find(cx);
        v
    }

    fn find(&mut self, cx: &mut Cx<Self>) {
        let typed = self.field.read(cx).text().trim().to_owned();
        let sought = fold(&typed);
        if let Some(find) = &self.find {
            self.shown = find(&typed);
        } else if sought.is_empty() {
            self.shown = self.all.clone();
        } else {
            // (Those that begin with it first, then a word in them, then
            // anywhere.)
            let mut found: Vec<(u8, Item)> = self
                .all
                .iter()
                .filter(|i| !i.heading)
                .filter_map(|i| {
                    let name = fold(&i.name);
                    let rank = if name.starts_with(&sought) {
                        0
                    } else if name.split_whitespace().any(|w| w.starts_with(&sought)) {
                        1
                    } else if name.contains(&sought) {
                        2
                    } else {
                        return None;
                    };
                    Some((rank, Item { depth: 0, ..i.clone() }))
                })
                .collect();
            found.sort_by_key(|f| f.0);
            self.shown = found.into_iter().map(|f| f.1).collect();
            if let Some(new) = self.new
                && !self.all.iter().any(|i| fold(&i.name) == sought)
            {
                self.shown.push(Item::new(format!("{NEW}{typed}"), crate::words::fill(w(new), &[&typed]), Sign::None));
            }
        }
        self.at = self.at.min(self.shown.len().saturating_sub(1));
        if self.shown.get(self.at).is_some_and(|i| i.heading) {
            self.at += 1;
        }
        cx.invalidate();
    }

    fn take(&mut self, cx: &mut Cx<Self>) {
        let Some(i) = self.shown.get(self.at).filter(|i| !i.heading).cloned() else { return };
        let on = !i.on.unwrap_or(false);
        (self.done)(&i.key, on);
        if !self.several {
            cx.close_window();
            return;
        }
        if let Some(name) = i.key.strip_prefix(NEW) {
            let mut made = Item::new(name, name, Sign::Label("charcoal".into()));
            made.on = Some(true);
            self.all.insert(0, made);
        } else {
            for x in self.all.iter_mut().filter(|x| x.key == i.key) {
                x.on = Some(on);
            }
        }
        if self.field.read(cx).text().is_empty() {
            self.find(cx);
        } else {
            self.field.update(cx, |f, cx| f.set_text("", cx));
            self.find(cx);
        }
    }

    fn step(&mut self, by: isize, cx: &mut Cx<Self>) {
        let mut i = self.at;
        while let Some(n) = i.checked_add_signed(by).filter(|n| *n < self.shown.len()) {
            i = n;
            if !self.shown[i].heading {
                self.at = i;
                // (With its heading, when it is the first under one.)
                let top = i - (i > 0 && self.shown[i - 1].heading) as usize;
                self.scroll.reveal_span(px(top as f32 * ROW), px((i + 1) as f32 * ROW));
                break;
            }
        }
        cx.invalidate();
    }

    fn paint(&self, g: &mut Painter, b: Bounds<Pixels>) {
        olo_kit::review::own_grid(g, b);
        let p = theme::palette();
        for (i, item) in self.shown.iter().enumerate() {
            let r = Bounds { origin: point(b.left(), b.top() + px(ROW * i as f32)), size: size(b.size.width, px(ROW)) };
            let cy = r.center().y;
            if item.heading {
                style::label_fit(g, r.left() + px(8.0), cy, style::Align::Left, item.name.clone(), style::DETAIL_SIZE, marks::bold(), style::secondary_text(&p), r.size.width - px(16.0));
                g.agent(agent::Node { role: "Heading", name: Some(item.name.clone().into()), bounds: r, enabled: true, ..Default::default() });
                continue;
            }
            let on = i == self.at;
            let mut ground = p.document_background;
            if on {
                ground = style::selection_ground(&p, ground, true);
            } else if self.hover == Some(i) {
                ground = style::hovered_ground(&p, ground);
            }
            if on || self.hover == Some(i) {
                style::fill_rect(g, style::snap(g, r), style::c(ground));
            }
            let ink = if on { style::selection_text(&p, p.document_text, true) } else { p.document_text };
            let mut x = r.left() + px(8.0 + 14.0 * item.depth as f32);
            if let Some(checked) = item.on {
                if checked {
                    style::check_mark(g, Bounds { origin: point(x + px(2.0), cy - px(4.0)), size: size(px(9.0), px(8.0)) }, style::c(ink));
                }
                x += px(20.0);
            }
            match &item.sign {
                Sign::None if item.key.starts_with(NEW) => {
                    marks::mark(g, Mark::Plus, x + px(3.0), cy, style::c(ink));
                    x += px(22.0);
                }
                // (In line with the names that have a dot, when under one.)
                Sign::None if item.depth > 0 => x += px(22.0),
                Sign::None => {}
                Sign::Mark(k) => {
                    marks::mark(g, *k, x + px(3.0), cy, style::c(ink));
                    x += px(22.0);
                }
                Sign::Checked => {
                    style::check_mark(g, Bounds { origin: point(x + px(4.0), cy - px(4.0)), size: size(px(9.0), px(8.0)) }, style::c(ink));
                    x += px(22.0);
                }
                sign => {
                    sign.paint(g, x, cy, ground);
                    x += px(22.0);
                }
            }
            // (In the whole list its place says where it is.)
            let more_w = if item.more.is_empty() || item.depth > 0 { 0.0 } else { style::text_width_app(&item.more, style::DETAIL_SIZE, &marks::plain()).ceil().min(f32::from(r.size.width) * 0.4) };
            let end = r.right() - px(8.0);
            if more_w > 0.0 {
                let quiet = if on { style::c(ink) } else { style::secondary_text(&p) };
                style::label_fit(g, end - px(more_w), cy, style::Align::Left, item.more.clone(), style::DETAIL_SIZE, marks::plain(), quiet, px(more_w));
            }
            style::label_fit(g, x, cy, style::Align::Left, item.name.clone(), style::PLAIN_SIZE, marks::plain(), style::c(ink), end - px(more_w + if more_w > 0.0 { 10.0 } else { 0.0 }) - x);
            g.agent(agent::Node {
                role: "ListItem",
                name: Some(item.name.clone().into()),
                value: (!item.more.is_empty()).then(|| item.more.clone().into()),
                bounds: r,
                enabled: true,
                clickable: true,
                selected: Some(on),
                checked: item.on.or((item.sign == Sign::Checked).then_some(true)),
                ..Default::default()
            });
        }
    }
}

impl View for Pick {
    type Message = ();

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "close" => cx.close_window(),
            _ => return false,
        }
        true
    }

    fn window_activated(&mut self, active: bool, cx: &mut Cx<Self>) {
        if active {
            catch_up(&self.field, cx);
        }
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let n = self.shown.len();
        // (It keeps its height while something is typed: a panel that hangs
        // over its field would come loose from it.)
        let high = room(self.rows);
        let rows = div().relative().w_full().h(px(n as f32 * ROW)).child(
            olo_kit::view_canvas::<Pick>(|v, g, b| v.paint(g, b))
                .key_by::<Pick>(|v| {
                    let rows: Vec<_> = v.shown.iter().map(|i| (&i.key, &i.name, i.on, i.depth, &i.more)).collect();
                    style::key((rows, v.at, v.hover))
                })
                .absolute()
                .inset_0(),
        );
        let area = self.scroll.clone();
        let row_at = move |y: Pixels| usize::try_from((f32::from(y - area.bounds().top() - area.offset().y) / ROW).floor() as i32).ok();
        let row_over = row_at.clone();
        let list: Element = if n == 0 {
            div().size_full().flex().items_center().justify_center().child(StringView::new(self.empty.clone()).dim(true)).into_element()
        } else {
            ScrollView::new(&self.scroll).auto_hide(true).background(p.document_background).child(rows).into_element()
        };
        div()
            .w_full()
            .p(px(m::SPACING))
            .flex()
            .flex_col()
            .gap(px(m::STACK))
            .capture_key_down(cx.listener(|v: &mut Pick, e: &KeyDownEvent, cx| {
                match e.keystroke.key.as_str() {
                    "up" => v.step(-1, cx),
                    "down" => v.step(1, cx),
                    "escape" => cx.close_window(),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(TextControl::new(cx, &self.field))
            .child(
                div()
                    .w_full()
                    .h(px(high))
                    .on_mouse_move(cx.listener(move |v: &mut Pick, e: &MouseMoveEvent, cx| {
                        let over = row_over(e.position.y).filter(|i| v.shown.get(*i).is_some_and(|x| !x.heading));
                        if v.hover != over {
                            v.hover = over;
                            cx.invalidate();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v: &mut Pick, e: &MouseDownEvent, cx| {
                            if let Some(i) = row_at(e.position.y).filter(|i| v.shown.get(*i).is_some_and(|x| !x.heading)) {
                                v.at = i;
                                v.take(cx);
                            }
                        }),
                    )
                    .child(list),
            )
            .into_element()
    }
}

/// The single letters, which no menu shows.
pub const LETTERS: [(&str, &str); 32] = [
    ("Q", "Quick Add"),
    ("A", "New Task"),
    ("/, F", "Quick Find"),
    ("E", "Complete"),
    ("X", "Choose the task, for several at once"),
    ("T", "Date"),
    ("⇧T", "No Date"),
    ("D", "Deadline"),
    ("Y", "Priority"),
    ("1, 2, 3, 4", "Set the priority"),
    ("L", "Labels"),
    ("V", "Move To"),
    ("⇧R", "Assign To"),
    ("C", "Comment"),
    ("S", "New Section"),
    ("M", "Show or hide the sidebar"),
    ("⇧V", "Next layout"),
    ("⇧→", "The Week After"),
    ("⇧←", "The Week Before"),
    ("K, J", "Up, down"),
    ("Space", "Complete"),
    ("⇧Return", "Open in New Window"),
    ("⌃], ⌃[", "Make it a subtask, or stop it being one"),
    ("G I", "Inbox"),
    ("G T", "Today"),
    ("G U", "Upcoming"),
    ("G V", "Filters & Labels"),
    ("G A", "Activity"),
    ("G N", "Notifications"),
    ("G P", "Find a project"),
    ("G L", "Find a label"),
    ("G /", "Find a section"),
];

pub struct Letters;

/// A key as it is on the keyboard. (Olo's catalogs read an E alone as
/// East.)
fn key_name(key: &'static str) -> SharedString {
    if key == "Space" { w("Space") } else { SharedString::from(key.to_owned()) }
}

impl View for Letters {
    type Message = ();

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        if command == "close" {
            cx.close_window();
        }
        command == "close"
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let half = |some: &[(&'static str, &'static str)]| {
            div().flex_1().min_w_0().flex().flex_col().gap(px(4.0)).children(some.iter().map(|(key, what)| {
                div()
                    .flex()
                    .flex_row()
                    .child(div().w(px(72.0)).flex_shrink_0().child(StringView::new(key_name(key)).bold(true).wrap(true)))
                    .child(div().flex_1().min_w_0().child(StringView::new(w(what)).wrap(true)))
            }))
        };
        let (a, b) = LETTERS.split_at(LETTERS.len() / 2);
        form(cx)
            .child(StringView::new(w("These keys work while you aren't typing.")).wrap(true))
            .child(div().mt(px(m::TIGHT)).flex().flex_row().gap(px(m::WINDOW_INSET)).child(half(a)).child(half(b)))
            .child(div().mt(px(m::SPACING)).flex().justify_end().child(Button::new(w("Done")).id("done").default(true).on_click(cx.listener(|_: &mut Letters, _: &ClickEvent, cx| cx.close_window()))))
            .into_element()
    }
}

/// About Tickbox, over the window that asked.
pub fn about(cx: &mut olo_kit::WindowCx) {
    let said = format!("Tickbox {}\n\n{}", crate::version(), w("This app is not created by, affiliated with, or supported by Todoist."));
    open_alert(cx, &crate::say!("About {}", "Tickbox"), crate::APP_ID, &said, &[&w("OK")], |_, _| {});
}

pub fn shortcuts(kept: &mut Option<Closer>) {
    open(kept, w("Single Keys"), 560.0, |_| Letters);
}
