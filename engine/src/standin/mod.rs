//! A stand-in for Todoist, for tests and pictures: one invented account,
//! kept in memory, on a port of this computer. It answers the parts of
//! `/api/v1` that Tickbox uses as Todoist's documentation describes them,
//! can be told to go wrong, and keeps a list of what it was asked.
//!
//! Where the documentation says nothing, what it does is our assumption;
//! `docs/HACKING.md` lists those.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
};

use jiff::{Timestamp, ToSpan as _, Zoned, civil::Date};
use olo_sync::Mutex;
use serde_json::{Value, json};

use crate::{
    key,
    model::{id_of, number, text, yes},
    when::{self, Context, What, plus},
};

mod more;

/// A request it got.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub method: String,
    pub path: String,
    /// The commands in it, by their types.
    pub commands: Vec<Value>,
    pub sync_token: Option<String>,
    /// The token stood in the header, and nowhere else.
    pub signed: bool,
}

/// What goes wrong next. Each is used up by the request it spoils.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// The commands are carried out and the answer never arrives.
    DropAnswer,
    /// The answer stops halfway.
    CutAnswer,
    /// This status and nothing else; 429 with 30 seconds to wait.
    Status(u16),
    /// The next command of this type is refused with these words.
    Refuse(String, String),
    /// The next command of this type fails at Todoist's side.
    Stumble(String),
    /// The next full answer leaves this object out.
    LeaveOut(String),
    /// No answer until the server is stopped or this is let go.
    Hang,
}

#[derive(Default)]
struct State {
    token: String,
    /// By kind and ID: the object and the change that made it so.
    objects: BTreeMap<(String, String), (Value, u64)>,
    singles: BTreeMap<String, (Value, u64)>,
    change: u64,
    next_id: u64,
    seen: HashSet<String>,
    temp: HashMap<String, String>,
    faults: Vec<Fault>,
    asked: Vec<Asked>,
    files: HashMap<String, (String, Vec<u8>)>,
    /// The activity log, oldest first.
    events: Vec<Value>,
    /// Turns of repeating tasks that were completed: the project, and when.
    turns: Vec<(String, Timestamp)>,
    goals: serde_json::Map<String, Value>,
    templates: Vec<Value>,
    emails: BTreeMap<String, String>,
    /// Sync tokens from before this change are no longer known.
    floor: u64,
    now: Option<Zoned>,
}

/// The server: gone when dropped.
pub struct Standin {
    pub port: u16,
    state: Arc<Mutex<State>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

/// The token its account is signed in with. It is no one's.
pub const TOKEN: &str = "0123456789abcdef0123456789abcdef01234567";

impl Standin {
    /// Started with an account of this name: "empty", "ordinary",
    /// "dutch", "full", "huge", "free", "over" or "shared".
    pub fn start(account: &str) -> Standin {
        Standin::at(account, 0)
    }

    pub fn at(account: &str, port: u16) -> Standin {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("a port of this computer");
        let port = listener.local_addr().unwrap().port();
        let mut state = State { token: TOKEN.into(), next_id: 1, ..State::default() };
        accounts::fill(&mut state, account);
        state.serve_samples(port);
        let state = Arc::new(Mutex::new(state));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (s, st) = (state.clone(), stop.clone());
        std::thread::Builder::new()
            .name("todoist-standin".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if st.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(stream) = stream {
                        let (s, st) = (s.clone(), st.clone());
                        let _ = std::thread::Builder::new().name("todoist-standin-conn".into()).spawn(move || serve(stream, port, &s, &st));
                    }
                }
            })
            .expect("thread");
        Standin { port, state, stop }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn fault(&self, f: Fault) {
        self.state.lock().unwrap().faults.push(f);
    }

    pub fn clear_faults(&self) {
        self.state.lock().unwrap().faults.clear();
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.state.lock().unwrap().asked.clone()
    }

    /// The types of all commands it got, in order.
    pub fn commands(&self) -> Vec<String> {
        self.asked().iter().flat_map(|a| a.commands.iter().map(|c| text(c, "type").to_owned())).collect()
    }

    /// An object as it has it now.
    pub fn object(&self, kind: &str, id: &str) -> Option<Value> {
        self.state.lock().unwrap().objects.get(&(kind.into(), id.into())).map(|o| o.0.clone())
    }

    /// Objects of a kind that aren't deleted.
    pub fn all(&self, kind: &str) -> Vec<Value> {
        self.state.lock().unwrap().objects.iter().filter(|((k, _), (v, _))| k == kind && !yes(v, "is_deleted")).map(|(_, (v, _))| v.clone()).collect()
    }

    /// The one task with this name.
    pub fn task(&self, title: &str) -> Option<Value> {
        self.all("items").into_iter().find(|t| text(t, "content") == title)
    }

    /// Another device makes a change: a command, carried out at once.
    pub fn elsewhere(&self, kind: &str, args: Value) -> Result<Option<String>, Value> {
        self.state.lock().unwrap().run(kind, &args)
    }

    /// Todoist forgets the sync tokens it gave: the next answer is a full
    /// one.
    pub fn forget_tokens(&self) {
        self.state.lock().unwrap().forget();
    }

    /// Something is gone without a word: 404 from now on.
    pub fn vanish(&self, kind: &str, id: &str) {
        self.state.lock().unwrap().objects.remove(&(kind.into(), id.into()));
    }

    pub fn set_token(&self, token: &str) {
        self.state.lock().unwrap().token = token.into();
    }
}

impl Drop for Standin {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.clear_faults();
        // (Its loop waits for a connection: here is one.)
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn unescape(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                out.push(u8::from_str_radix(s.get(i + 1..i + 3).unwrap_or("3F"), 16).unwrap_or(b'?'));
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn fields(s: &str) -> HashMap<String, String> {
    s.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (unescape(k), unescape(v))).collect()
}

fn serve(stream: TcpStream, port: u16, state: &Mutex<State>, stop: &std::sync::atomic::AtomicBool) {
    let Ok(write) = stream.try_clone() else { return };
    let mut write = write;
    let mut read = BufReader::new(stream);
    let mut line = String::new();
    if read.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or("").to_owned(), parts.next().unwrap_or("").to_owned());
    let (mut length, mut auth) = (0usize, String::new());
    loop {
        let mut h = String::new();
        if read.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            match k.to_ascii_lowercase().as_str() {
                "content-length" => length = v.trim().parse().unwrap_or(0),
                "authorization" => auth = v.trim().to_owned(),
                _ => {}
            }
        }
    }
    let mut body = vec![0; length];
    if read.read_exact(&mut body).is_err() {
        return;
    }
    let mut say = |status: u16, extra: &str, kind: &str, body: &[u8], cut: bool| {
        let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n", body.len());
        let _ = write.write_all(head.as_bytes());
        let _ = write.write_all(if cut { &body[..body.len() / 2] } else { body });
        let _ = write.flush();
    };
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let form = if path.ends_with("/sync") { fields(&String::from_utf8_lossy(&body)) } else { fields(query) };
    let commands: Vec<Value> = form.get("commands").and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default();
    let mut s = state.lock().unwrap();
    if path == "/standin" {
        let v: Value = serde_json::from_slice(&body).unwrap_or_default();
        let answer = s.told(&v);
        say(200, "", "application/json", answer.to_string().as_bytes(), false);
        return;
    }
    let signed = auth == format!("Bearer {}", s.token);
    let clean = !target.contains(&s.token) && !String::from_utf8_lossy(&body).contains(&s.token);
    s.asked.push(Asked { method: method.clone(), path: path.into(), commands: commands.clone(), sync_token: form.get("sync_token").cloned(), signed: signed && clean });
    if let Some(name) = path.strip_prefix("/files/") {
        match s.files.get(name).cloned() {
            Some((kind, bytes)) => say(200, "", &kind, &bytes, false),
            None => say(404, "", "text/plain", b"", false),
        }
        return;
    }
    // (Photon's search for places, which gets no token at all.)
    if path == "/api/" {
        let bare = auth.is_empty() && clean;
        s.asked.last_mut().unwrap().signed = !bare;
        say(if bare { 200 } else { 400 }, "", "application/json", more::photon(form.get("q").map_or("", |q| q)).to_string().as_bytes(), false);
        return;
    }
    // (Pictures of people, which are public: no token either.)
    if path.starts_with("/faces/") {
        let bare = auth.is_empty();
        s.asked.last_mut().unwrap().signed = !bare;
        let there = bare && path == "/faces/mona_medium.jpg";
        say(if there { 200 } else { 404 }, "", "image/jpeg", if there { include_bytes!("face.jpg") } else { b"" }, false);
        return;
    }
    if !signed {
        say(401, "", "application/json", br#"{"error":"Unauthorized","error_code":401,"http_code":401}"#, false);
        return;
    }
    let mut fault = None;
    if let Some(i) = s.faults.iter().position(|f| matches!(f, Fault::DropAnswer | Fault::CutAnswer | Fault::Status(_) | Fault::Hang)) {
        fault = Some(if s.faults[i] == Fault::Hang { Fault::Hang } else { s.faults.remove(i) });
    }
    if let Some(Fault::Status(n)) = fault {
        say(n, if n == 429 { "Retry-After: 30\r\n" } else { "" }, "application/json", json!({ "error": "The server is told to say this", "http_code": n }).to_string().as_bytes(), false);
        return;
    }
    if fault == Some(Fault::Hang) {
        drop(s);
        while !stop.load(std::sync::atomic::Ordering::Relaxed) && state.lock().unwrap().faults.contains(&Fault::Hang) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        return;
    }
    let (status, answer) = s.answer(&method, path.trim_start_matches("/api/v1/"), &form, &commands, &body, port);
    drop(s);
    if fault == Some(Fault::DropAnswer) {
        return;
    }
    say(status, "", "application/json", answer.to_string().as_bytes(), fault == Some(Fault::CutAnswer));
}

/// The lists `/sync` answers with.
const LISTS: &[&str] = &[
    "items",
    "projects",
    "sections",
    "labels",
    "notes",
    "project_notes",
    "reminders",
    "filters",
    "view_options",
    "user_item_orders",
    "collaborators",
    "collaborator_states",
    "live_notifications",
    "workspaces",
    "folders",
    "workspace_users",
    "workspace_filters",
    "locations",
    "project_view_options_defaults",
];

fn refusal(tag: &str, code: i64, http: i64, error: &str) -> Value {
    json!({ "error_tag": tag, "error_code": code, "error": error, "http_code": http, "error_extra": {} })
}

impl State {
    fn forget(&mut self) {
        self.change += 1;
        self.floor = self.change;
    }

    /// What a script tells the server: `{"fault": …}` with a fault's name
    /// and its values, `{"clear": true}`, `{"elsewhere": {"type", "args"}}`
    /// for an edit made in Todoist's own app, `{"asked": true}` for the
    /// commands it was sent and `{"all": "items"}` for what it has.
    /// `{"notice": {"type", "from", "with"}}` is a notification of what
    /// somebody else did. `{"vanish": {"kind", "id"}}` has something gone without a word, and
    /// after `{"forget": true}` every sync token is an old one.
    fn told(&mut self, v: &Value) -> Value {
        if let Some(f) = v["fault"].as_array() {
            let word = |i: usize| f.get(i).and_then(Value::as_str).unwrap_or("").to_owned();
            let fault = match word(0).as_str() {
                "drop" => Fault::DropAnswer,
                "cut" => Fault::CutAnswer,
                "status" => Fault::Status(f.get(1).and_then(Value::as_u64).unwrap_or(500) as u16),
                "refuse" => Fault::Refuse(word(1), word(2)),
                "stumble" => Fault::Stumble(word(1)),
                "leave-out" => Fault::LeaveOut(word(1)),
                "hang" => Fault::Hang,
                w => return json!({ "error": format!("no fault is called {w}") }),
            };
            self.faults.push(fault);
        }
        if yes(v, "clear") {
            self.faults.clear();
        }
        if yes(v, "forget") {
            self.forget();
        }
        if let Some(gone) = v.get("vanish") {
            self.objects.remove(&(text(gone, "kind").into(), text(gone, "id").into()));
        }
        if let Some(n) = v.get("notice") {
            self.notice(text(n, "type"), text(n, "from"), n["with"].clone());
        }
        if let Some(e) = v.get("elsewhere") {
            return match self.run(text(e, "type"), &e["args"]) {
                Ok(id) => json!({ "id": id }),
                Err(e) => json!({ "error": e }),
            };
        }
        if yes(v, "asked") {
            return self.asked.iter().map(|a| json!({ "method": a.method, "path": a.path, "commands": a.commands, "signed": a.signed })).collect();
        }
        if let Some(kind) = v["all"].as_str() {
            return self.objects.iter().filter(|((k, _), _)| k == kind).map(|(_, (v, _))| v.clone()).collect();
        }
        json!({ "ok": true })
    }

    fn now(&self) -> Zoned {
        self.now.clone().unwrap_or_else(crate::sync::clock)
    }

    fn stamp(&self) -> String {
        self.now().timestamp().strftime("%Y-%m-%dT%H:%M:%S.000000Z").to_string()
    }

    fn put(&mut self, kind: &str, id: &str, v: Value) {
        self.change += 1;
        self.objects.insert((kind.into(), id.into()), (v, self.change));
    }

    fn single(&mut self, kind: &str, v: Value) {
        self.change += 1;
        self.singles.insert(kind.into(), (v, self.change));
    }

    fn get(&self, kind: &str, id: &str) -> Option<&Value> {
        self.objects.get(&(kind.into(), id.into())).map(|o| &o.0)
    }

    fn change(&mut self, kind: &str, id: &str, change: impl FnOnce(&mut Value)) -> Result<(), Value> {
        let mut v = self.get(kind, id).filter(|v| !yes(v, "is_deleted")).cloned().ok_or_else(|| {
            let tag = kind.trim_end_matches('s').to_uppercase();
            refusal(&format!("{tag}_NOT_FOUND"), 22, 404, &format!("{} not found", if kind == "items" { "Task".into() } else { capital(kind.trim_end_matches('s')) }))
        })?;
        change(&mut v);
        self.put(kind, id, v);
        Ok(())
    }

    fn new_id(&mut self) -> String {
        self.next_id += 1;
        format!("6x{:06}Vw", self.next_id)
    }

    /// The IDs of a kind for which this holds.
    fn which(&self, kind: &str, holds: impl Fn(&Value) -> bool) -> Vec<String> {
        self.objects.iter().filter(|((k, _), (v, _))| k == kind && !yes(v, "is_deleted") && holds(v)).map(|((_, id), _)| id.clone()).collect()
    }

    fn answer(&mut self, method: &str, path: &str, form: &HashMap<String, String>, commands: &[Value], body: &[u8], port: u16) -> (u16, Value) {
        // (An ID that isn't one of Todoist's gets 400.)
        let ours = |id: &str| id.starts_with("6x") && id.ends_with("Vw");
        let known = |id: &str, v: Option<&Value>| match v {
            Some(v) => (200, v.clone()),
            None if ours(id) => (404, refusal("NOT_FOUND", 478, 404, "Not found")),
            None => (400, refusal("INVALID_ARGUMENT_VALUE", 20, 400, "Invalid argument value")),
        };
        match (method, path) {
            ("POST", "sync") => return self.sync(form, commands),
            ("POST", "uploads") => {
                let text = String::from_utf8_lossy(&body[..body.len().min(1000)]).into_owned();
                let between = |a: &str, b: &str| text.split_once(a).and_then(|(_, r)| r.split_once(b)).map_or(String::new(), |(x, _)| x.to_owned());
                let (name, kind) = (between("filename=\"", "\""), between("Content-Type: ", "\r\n"));
                let start = body.windows(4).position(|w| w == b"\r\n\r\n").map_or(0, |i| i + 4);
                let end = body.windows(4).rposition(|w| w == b"\r\n--").unwrap_or(body.len());
                let id = self.new_id();
                let bytes = body[start..end.max(start)].to_vec();
                let v = json!({ "file_name": name, "file_size": bytes.len(), "file_type": kind, "file_url": format!("http://127.0.0.1:{port}/files/{id}"), "upload_state": "completed", "resource_type": "file" });
                self.files.insert(id, (kind, bytes));
                return (200, v);
            }
            ("GET", "projects/archived") => {
                let found: Vec<Value> = self.which("projects", |p| yes(p, "is_archived")).iter().filter_map(|id| self.get("projects", id).cloned()).collect();
                return (200, json!({ "results": found, "next_cursor": null }));
            }
            ("GET", "tasks/completed/by_completion_date") => {
                let at = |k: &str| form.get(k).and_then(|s| s.parse::<Timestamp>().ok()).unwrap_or_default();
                let (since, until) = (at("since"), at("until"));
                let mut found: Vec<Value> = self.objects.iter().filter(|((k, _), (v, _))| k == "items" && yes(v, "checked") && !yes(v, "is_deleted")).map(|(_, (v, _))| v.clone()).collect();
                for (asked, field) in [("project_id", "project_id"), ("parent_id", "parent_id")] {
                    if let Some(id) = form.get(asked) {
                        found.retain(|v| text(v, field) == id);
                    }
                }
                found.retain(|v| text(v, "completed_at").parse::<Timestamp>().is_ok_and(|t| t >= since && t <= until));
                found.sort_by(|a, b| text(b, "completed_at").cmp(text(a, "completed_at")));
                let limit = form.get("limit").and_then(|l| l.parse().ok()).unwrap_or(50usize);
                let from = form.get("cursor").and_then(|c| c.parse().ok()).unwrap_or(0usize);
                let more = found.len() > from + limit;
                let page: Vec<Value> = found.into_iter().skip(from).take(limit).collect();
                return (200, if more { json!({ "items": page, "next_cursor": (from + limit).to_string() }) } else { json!({ "items": page }) });
            }
            _ => {}
        }
        if let Some(a) = self.answer_more(method, path, form, body, port) {
            return a;
        }
        match (method, path) {
            ("GET", p) => match p.split_once('/') {
                // (One that was deleted isn't known any more.)
                Some(("tasks", id)) => known(id, self.get("items", id).filter(|t| !yes(t, "is_deleted"))),
                Some(("comments", id)) => known(id, self.get("notes", id).or_else(|| self.get("project_notes", id))),
                Some((kind @ ("projects" | "sections" | "labels" | "reminders" | "filters" | "folders" | "workspaces"), id)) => known(id, self.get(kind, id)),
                _ => (404, refusal("NOT_FOUND", 478, 404, "Not found")),
            },
            _ => (404, refusal("NOT_FOUND", 478, 404, "Not found")),
        }
    }

    fn sync(&mut self, form: &HashMap<String, String>, commands: &[Value]) -> (u16, Value) {
        if commands.len() > 100 || commands.iter().any(|c| text(c, "uuid").is_empty()) {
            return (400, refusal("INVALID_ARGUMENT_VALUE", 20, 400, "Invalid argument value"));
        }
        let kinds: Vec<String> = form.get("resource_types").and_then(|k| serde_json::from_str(k).ok()).unwrap_or_default();
        let since = form.get("sync_token").map(String::as_str).unwrap_or("*");
        let since = if since == "*" {
            None
        } else {
            match since.strip_prefix("standin-").and_then(|n| n.parse::<u64>().ok()) {
                Some(n) => Some(n).filter(|n| *n >= self.floor),
                // (Todoist answers a token it never gave with everything.)
                None => None,
            }
        };
        let (mut status, mut mapping) = (serde_json::Map::new(), serde_json::Map::new());
        for c in commands {
            let (uuid, kind) = (text(c, "uuid").to_owned(), text(c, "type").to_owned());
            let temp = c.get("temp_id").and_then(Value::as_str).map(str::to_owned);
            if self.seen.contains(&uuid) {
                status.insert(uuid, json!("ok"));
                if let Some((t, real)) = temp.and_then(|t| self.temp.get(&t).cloned().map(|r| (t, r))) {
                    mapping.insert(t, json!(real));
                }
                continue;
            }
            let trip = self.faults.iter().position(|f| matches!(f, Fault::Refuse(k, _) | Fault::Stumble(k) if *k == kind));
            let done = match trip.map(|i| self.faults.remove(i)) {
                Some(Fault::Refuse(_, why)) => Err(refusal("INVALID_ARGUMENT_VALUE", 20, 400, &why)),
                Some(_) => Err(refusal("INTERNAL", 500, 500, "Internal server error")),
                None => {
                    let mut args = c["args"].clone();
                    self.resolve(&mut args);
                    self.run(&kind, &args)
                }
            };
            match done {
                Ok(made) => {
                    self.seen.insert(uuid.clone());
                    status.insert(uuid, json!("ok"));
                    if let (Some(t), Some(real)) = (temp, made) {
                        self.temp.insert(t.clone(), real.clone());
                        mapping.insert(t, json!(real));
                    }
                }
                Err(e) => _ = status.insert(uuid, e),
            }
        }
        let full = since.is_none();
        let left_out: Vec<String> = if full {
            let out = self.faults.iter().filter_map(|f| if let Fault::LeaveOut(id) = f { Some(id.clone()) } else { None }).collect();
            self.faults.retain(|f| !matches!(f, Fault::LeaveOut(_)));
            out
        } else {
            Vec::new()
        };
        let mut a = json!({ "sync_token": format!("standin-{}", self.change), "full_sync": full, "temp_id_mapping": mapping });
        if !commands.is_empty() {
            a["sync_status"] = Value::Object(status);
        }
        let wants = |kind: &str| kinds.iter().any(|k| k == "all" || k == kind);
        for kind in LISTS.iter().filter(|k| wants(k)) {
            let found: Vec<&Value> = self
                .objects
                .iter()
                .filter(|((k, id), (v, at))| {
                    k == kind
                        && match since {
                            // A full answer has what is open and in use.
                            None => !yes(v, "is_deleted") && !yes(v, "checked") && !yes(v, "is_archived") && !left_out.contains(id),
                            Some(s) => *at > s,
                        }
                })
                .map(|(_, (v, _))| v)
                .collect();
            a[*kind] = json!(found);
        }
        if wants("completed_info") {
            let mut n: BTreeMap<&str, usize> = BTreeMap::new();
            let mut fresh: HashSet<&str> = HashSet::new();
            for (v, at) in self.objects.iter().filter(|((k, _), _)| k == "items").map(|(_, o)| o).filter(|(v, _)| !text(v, "parent_id").is_empty()) {
                if since.is_none_or(|s| *at > s) {
                    fresh.insert(text(v, "parent_id"));
                }
                *n.entry(text(v, "parent_id")).or_default() += (yes(v, "checked") && !yes(v, "is_deleted")) as usize;
            }
            // (Those with something completed, and later the ones that changed.)
            n.retain(|id, n| if since.is_none() { *n > 0 } else { fresh.contains(id) });
            a["completed_info"] = n.iter().map(|(id, n)| json!({ "item_id": id, "completed_items": n })).collect();
        }
        for (kind, (v, at)) in self.singles.iter().filter(|(k, _)| wants(k)) {
            if since.is_none_or(|s| *at > s) {
                a[kind.as_str()] = v.clone();
            }
        }
        (200, a)
    }

    /// The file one of the invented comments carries.
    fn serve_samples(&mut self, port: u16) {
        let url = format!("http://127.0.0.1:{port}/files/samples");
        for id in self.which("notes", |n| text(&n["file_attachment"], "file_url") == "FILE") {
            let _ = self.change("notes", &id, |n| n["file_attachment"]["file_url"] = json!(url));
        }
        self.files.insert("samples".into(), ("text/plain".into(), b"Oak 412 euro\nStone 655 euro\n".to_vec()));
    }

    fn resolve(&self, v: &mut Value) {
        match v {
            Value::String(s) => {
                if let Some(real) = self.temp.get(s.as_str()) {
                    *s = real.clone();
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|v| self.resolve(v)),
            Value::Object(m) => m.values_mut().for_each(|v| self.resolve(v)),
            _ => {}
        }
    }

    /// The key after the last of a kind for which this holds.
    fn last_key(&self, kind: &str, holds: impl Fn(&Value) -> bool) -> String {
        let last = self.which(kind, holds).iter().filter_map(|id| self.get(kind, id)).map(|v| text(v, "order_key").to_owned()).max();
        key::between(last.as_deref().filter(|k| !k.is_empty()), None).unwrap_or_else(|| "a0".into())
    }

    /// A date as Todoist answers it: worked out from its words when it
    /// comes without one.
    fn due(&self, given: &Value) -> Result<Value, Value> {
        if given.is_null() {
            return Ok(Value::Null);
        }
        let lang = given.get("lang").and_then(Value::as_str).unwrap_or("en");
        let words = text(given, "string");
        let day = text(given, "date");
        let wrong = || refusal("INVALID_DATE", 21, 400, "Date is invalid");
        let context = Context { now: self.now(), lang: lang.into(), next_week: 1, weekend: 6, week_start: 1, month_first: false, desk: "en" };
        let read = when::read(words, &context).map(|f| f.what);
        let zone = given.get("timezone").cloned().unwrap_or(Value::Null);
        let as_said = |date: &str, repeats: bool| {
            // (A time comes back with its microseconds.)
            let date = if date.len() == 19 { format!("{date}.000000") } else { date.to_owned() };
            json!({ "date": date, "timezone": zone, "string": if words.is_empty() { day } else { words }, "lang": lang, "is_recurring": repeats })
        };
        if !day.is_empty() {
            crate::model::At::read(day, None).ok_or_else(wrong)?;
            return Ok(as_said(day, matches!(read, Some(What::Repeat(..)))));
        }
        match read {
            Some(What::Repeat(_, _, r)) => {
                let from = r.start.unwrap_or(self.now().date());
                let first = r.first(from).unwrap_or(from);
                Ok(as_said(&timed(first, r.time), true))
            }
            Some(What::Once(at)) => Ok(as_said(&at.date(), false)),
            _ => Err(wrong()),
        }
    }

    fn under(&self, id: &str) -> Vec<String> {
        let mut all = vec![id.to_owned()];
        let mut at = 0;
        while at < all.len() {
            let of = all[at].clone();
            all.extend(self.which("items", |t| text(t, "parent_id") == of));
            at += 1;
        }
        all.split_off(1)
    }

    /// Deletes a thing with what belongs to it.
    fn delete(&mut self, kind: &str, id: &str) -> Result<(), Value> {
        let with: &[(&str, &str)] = match kind {
            "items" => &[("reminders", "item_id"), ("notes", "item_id")],
            "sections" => &[("items", "section_id")],
            "projects" => &[("items", "project_id"), ("sections", "project_id"), ("project_notes", "project_id")],
            _ => &[],
        };
        for (of, by) in with {
            for it in self.which(of, |v| text(v, by) == id) {
                if kind == "items" {
                    // (Todoist says nothing of these.)
                    self.objects.remove(&((*of).to_owned(), it));
                } else {
                    self.delete(of, &it)?;
                }
            }
        }
        self.change(kind, id, |v| v["is_deleted"] = json!(true))
    }

    /// A project and all under it.
    fn projects_under(&self, id: &str) -> Vec<String> {
        let mut all = vec![id.to_owned()];
        let mut at = 0;
        while at < all.len() {
            let of = all[at].clone();
            all.extend(self.which("projects", |p| text(p, "parent_id") == of));
            at += 1;
        }
        all
    }

    fn complete(&mut self, id: &str) -> Result<(), Value> {
        let at = self.stamp();
        for id in self.under(id).into_iter().chain([id.to_owned()]) {
            self.change("items", &id, |t| {
                t["checked"] = json!(true);
                t["completed_at"] = json!(at);
            })?;
        }
        Ok(())
    }

    fn set(&mut self, kind: &str, args: &Value, allowed: &[&str]) -> Result<Option<String>, Value> {
        let id = text(args, "id").to_owned();
        let due = args.get("due").map(|d| self.due(d)).transpose()?;
        if text(args, "content").chars().count() > 500 && kind == "items" {
            return Err(refusal("INVALID_ARGUMENT_VALUE", 20, 400, "content is too long"));
        }
        let at = self.stamp();
        self.change(kind, &id, |v| {
            for k in allowed {
                if let Some(new) = args.get(*k) {
                    v[*k] = new.clone();
                }
            }
            if let Some(d) = due {
                v["due"] = d;
            }
            v["updated_at"] = json!(at);
        })?;
        Ok(None)
    }

    /// One command. What it makes is returned.
    fn run(&mut self, kind: &str, args: &Value) -> Result<Option<String>, Value> {
        let of = if kind.starts_with("project_") { "projects" } else { "items" };
        let before = self.get(of, text(args, "id")).cloned();
        let done = match self.run_more(kind, args) {
            Some(done) => done,
            None => self.run_basic(kind, args),
        };
        if let Ok(made) = &done {
            self.logged(kind, args, made.as_deref(), before.as_ref());
        }
        done
    }

    fn run_basic(&mut self, kind: &str, args: &Value) -> Result<Option<String>, Value> {
        let id = text(args, "id").to_owned();
        let at = self.stamp();
        let me = self.singles.get("user").map(|u| text(&u.0, "id").to_owned()).unwrap_or_default();
        let given = |k: &str| args.get(k).cloned();
        match kind {
            "item_add" => {
                let parent = given("parent_id").filter(|p| !p.is_null());
                let above = parent.as_ref().and_then(Value::as_str).and_then(|p| self.get("items", p)).cloned();
                if parent.is_some() && above.is_none() {
                    return Err(refusal("ITEM_NOT_FOUND", 22, 404, "Task not found"));
                }
                let inbox = self.singles.get("user").map(|u| u.0["inbox_project_id"].clone()).unwrap_or(Value::Null);
                let project = above.as_ref().map(|a| a["project_id"].clone()).or(given("project_id")).unwrap_or(inbox);
                if self.get("projects", project.as_str().unwrap_or("")).is_none_or(|p| yes(p, "is_deleted")) {
                    return Err(refusal("PROJECT_NOT_FOUND", 23, 404, "Project not found"));
                }
                let section = above.as_ref().map(|a| a["section_id"].clone()).or(given("section_id")).unwrap_or(Value::Null);
                let due = self.due(&given("due").unwrap_or(Value::Null))?;
                let new = self.new_id();
                let (p, s, q) = (project.clone(), section.clone(), parent.clone().unwrap_or(Value::Null));
                let key = given("order_key").unwrap_or_else(|| json!(self.last_key("items", |t| t["project_id"] == p && t["section_id"] == s && t["parent_id"] == q)));
                let mut v = accounts::task(&new, &me, project.as_str().unwrap_or(""), section, parent.unwrap_or(Value::Null), text(args, "content"), key, &at);
                v["due"] = due;
                for k in ["responsible_uid", "labels", "deadline", "duration", "priority", "description"] {
                    if let Some(given) = given(k) {
                        v[k] = given;
                    }
                }
                let timed = text(&v["due"], "date").len() > 10;
                self.put("items", &new, v);
                if yes(args, "auto_reminder") && timed {
                    let before = self.singles.get("user").and_then(|u| number(&u.0, "auto_reminder")).unwrap_or(0);
                    self.run("reminder_add", &json!({ "item_id": new, "type": "relative", "minute_offset": before }))?;
                }
                Ok(Some(new))
            }
            "item_update" => self.set("items", args, &["content", "description", "priority", "labels", "deadline", "duration", "is_collapsed", "order_key", "responsible_uid", "day_order"]),
            "item_move" => {
                let (project, section, parent) = if let Some(p) = id_of(args, "parent_id") {
                    let above = self.get("items", &p).ok_or_else(|| refusal("ITEM_NOT_FOUND", 22, 404, "Task not found"))?;
                    (above["project_id"].clone(), above["section_id"].clone(), json!(&*p))
                } else if let Some(s) = id_of(args, "section_id") {
                    let to = self.get("sections", &s).ok_or_else(|| refusal("SECTION_NOT_FOUND", 23, 404, "Section not found"))?;
                    (to["project_id"].clone(), json!(&*s), Value::Null)
                } else {
                    (given("project_id").unwrap_or(Value::Null), Value::Null, Value::Null)
                };
                let key = self.last_key("items", |t| t["project_id"] == project && t["section_id"] == section && t["parent_id"] == parent);
                self.change("items", &id, |t| {
                    (t["project_id"], t["section_id"], t["parent_id"], t["order_key"]) = (project.clone(), section.clone(), parent, json!(key));
                })?;
                for u in self.under(&id) {
                    self.change("items", &u, |t| (t["project_id"], t["section_id"]) = (project.clone(), section.clone()))?;
                }
                Ok(None)
            }
            "item_reorder" | "project_reorder" | "section_reorder" => {
                let (list, field, of) = match kind {
                    "item_reorder" => ("items", "child_order", "items"),
                    "project_reorder" => ("projects", "child_order", "projects"),
                    _ => ("sections", "section_order", "sections"),
                };
                let mut all = args[list].as_array().cloned().unwrap_or_default();
                all.sort_by_key(|v| number(v, field));
                for (v, key) in all.iter().zip(crate::key::spread(all.len())) {
                    self.change(of, text(v, "id"), |t| (t[field], t["order_key"]) = (v[field].clone(), json!(key)))?;
                }
                Ok(None)
            }
            "item_delete" => {
                for id in self.under(&id).into_iter().chain([id]) {
                    self.delete("items", &id)?;
                }
                Ok(None)
            }
            "item_complete" => self.complete(&id).map(|_| None),
            "item_close" | "item_update_date_complete" => {
                let t = self.get("items", &id).cloned().ok_or_else(|| refusal("ITEM_NOT_FOUND", 22, 404, "Task not found"))?;
                let turn = (text(&t, "project_id").to_owned(), self.now().timestamp());
                if let Some(d) = given("due").filter(|d| !d.is_null()) {
                    let due = self.due(&d)?;
                    // (An undo sends the date from before.)
                    if number(args, "is_forward") == Some(0) {
                        if let Some(n) = self.turns.iter().rposition(|t| t.0 == turn.0) {
                            self.turns.remove(n);
                        }
                    } else {
                        self.turns.push(turn);
                    }
                    self.change("items", &id, |t| t["due"] = due)?;
                    return Ok(None);
                }
                if !yes(&t["due"], "is_recurring") {
                    return self.complete(&id).map(|_| None);
                }
                let c = Context { now: self.now(), lang: text(&t["due"], "lang").into(), next_week: 1, weekend: 6, week_start: 1, month_first: false, desk: "en" };
                let Some(What::Repeat(_, _, r)) = when::read(text(&t["due"], "string"), &c).map(|f| f.what) else { return Err(refusal("INVALID_DATE", 21, 400, "Date is invalid")) };
                let today = self.now().date();
                let was = text(&t["due"], "date").get(..10).and_then(|d| d.parse::<Date>().ok()).unwrap_or(today);
                let mut next = r.next(if r.from_completion { today } else { was });
                while let Some(n) = next.filter(|n| *n <= today) {
                    next = r.next(n);
                }
                match next {
                    Some(n) => {
                        let time = text(&t["due"], "date").get(10..).unwrap_or("").to_owned();
                        self.change("items", &id, |t| t["due"]["date"] = json!(format!("{n}{time}")))?;
                        self.turns.push(turn);
                    }
                    None => self.complete(&id)?,
                }
                if yes(args, "reset_subtasks") {
                    for u in self.under(&id) {
                        self.change("items", &u, |t| (t["checked"], t["completed_at"]) = (json!(false), Value::Null))?;
                    }
                }
                Ok(None)
            }
            "item_uncomplete" => {
                // (It comes back at the end, as at Todoist.)
                let t = self.get("items", &id).cloned().unwrap_or_default();
                let beside = |v: &Value| ["project_id", "section_id", "parent_id"].iter().all(|k| v[*k] == t[*k]) && v["id"] != t["id"] && !yes(v, "checked");
                let last = self.which("items", beside).iter().filter_map(|i| self.get("items", i)?["order_key"].as_str().map(str::to_owned)).max();
                if let Some(key) = last.and_then(|k| crate::key::between(Some(&k), None)) {
                    self.change("items", &id, |t| t["order_key"] = json!(key))?;
                }
                let mut next = Some(id);
                while let Some(id) = next.take() {
                    self.change("items", &id, |t| (t["checked"], t["completed_at"]) = (json!(false), Value::Null))?;
                    next = self.get("items", &id).and_then(|t| t["parent_id"].as_str().map(str::to_owned));
                }
                Ok(None)
            }
            "user_item_order_update" => {
                let item = text(args, "item_id").to_owned();
                let key = given("order_key").unwrap_or(Value::Null);
                self.put("user_item_orders", &item, json!({ "item_id": item, "scope": "day", "scope_id": 0, "order_key": key, "is_deleted": key.is_null() }));
                Ok(None)
            }
            "project_add" => {
                let most = self.singles.get("user_plan_limits").and_then(|l| number(&l.0["current"], "max_projects")).unwrap_or(300);
                if self.which("projects", |p| !yes(p, "is_archived") && !yes(p, "inbox_project")).len() as i64 >= most {
                    return Err(refusal("MAX_PROJECTS_REACHED", 49, 403, "Maximum number of projects reached"));
                }
                let new = self.new_id();
                let parent = given("parent_id").unwrap_or(Value::Null);
                let key = given("order_key").unwrap_or_else(|| json!(self.last_key("projects", |p| p["parent_id"] == parent)));
                self.put("projects", &new, accounts::project(&new, &me, text(args, "name"), args.get("color").and_then(Value::as_str).unwrap_or("charcoal"), parent, key, &at));
                let args = with_id(args, &new);
                self.set("projects", &args, &["description", "view_style", "is_favorite", "icon", "workspace_id", "folder_id"])?;
                Ok(Some(new))
            }
            "project_update" => self.set("projects", args, &["name", "color", "icon", "is_collapsed", "is_favorite", "view_style", "order_key", "description"]),
            "project_move" => {
                let parent = given("parent_id").unwrap_or(Value::Null);
                let key = self.last_key("projects", |p| p["parent_id"] == parent);
                self.change("projects", &id, |p| (p["parent_id"], p["order_key"]) = (parent, json!(key)))?;
                Ok(None)
            }
            "project_archive" => {
                for p in self.projects_under(&id) {
                    self.change("projects", &p, |p| p["is_archived"] = json!(true))?;
                }
                Ok(None)
            }
            "project_unarchive" => {
                // (Alone, without its parent and after all others.)
                let key = self.last_key("projects", |p| p["parent_id"].is_null() && !yes(p, "is_archived"));
                self.change("projects", &id, |p| (p["is_archived"], p["parent_id"], p["order_key"]) = (json!(false), Value::Null, json!(key)))?;
                Ok(None)
            }
            "project_delete" => {
                for p in self.projects_under(&id) {
                    self.delete("projects", &p)?;
                }
                Ok(None)
            }
            "section_add" => {
                let new = self.new_id();
                let project = given("project_id").unwrap_or(Value::Null);
                let key = given("order_key").unwrap_or_else(|| json!(self.last_key("sections", |s| s["project_id"] == project)));
                self.put(
                    "sections",
                    &new,
                    json!({ "id": new, "user_id": me, "project_id": project, "added_at": at, "updated_at": at, "archived_at": null, "name": text(args, "name"), "description": given("description"), "section_order": 1, "order_key": key, "is_collapsed": false, "is_archived": false, "is_deleted": false }),
                );
                Ok(Some(new))
            }
            "section_update" => self.set("sections", args, &["name", "description", "order_key", "is_collapsed"]),
            "section_move" => {
                let project = given("project_id").unwrap_or(Value::Null);
                self.change("sections", &id, |s| s["project_id"] = project.clone())?;
                for t in self.which("items", |t| text(t, "section_id") == id) {
                    self.change("items", &t, |t| t["project_id"] = project.clone())?;
                }
                Ok(None)
            }
            "section_archive" | "section_unarchive" => {
                let on = kind == "section_archive";
                self.change("sections", &id, |s| s["is_archived"] = json!(on))?;
                if on {
                    for t in self.which("items", |t| text(t, "section_id") == id && !yes(t, "checked")) {
                        self.complete(&t)?;
                    }
                }
                Ok(None)
            }
            "section_delete" => {
                self.delete("sections", &id)?;
                Ok(None)
            }
            "label_add" => {
                let name = text(args, "name").to_owned();
                if !self.which("labels", |l| text(l, "name") == name).is_empty() {
                    return Err(refusal("LABEL_ALREADY_EXISTS", 45, 400, "Label already exists"));
                }
                let new = self.new_id();
                let key = given("order_key").unwrap_or_else(|| json!(self.last_key("labels", |_| true)));
                self.put("labels", &new, json!({ "id": new, "name": name, "color": given("color").unwrap_or(json!("charcoal")), "item_order": 1, "order_key": key, "is_favorite": yes(args, "is_favorite"), "is_deleted": false }));
                Ok(Some(new))
            }
            "label_update" => {
                let old = self.get("labels", &id).map(|l| text(l, "name").to_owned());
                self.set("labels", args, &["name", "color", "order_key", "is_favorite"])?;
                if let (Some(old), Some(new)) = (old, args.get("name").and_then(Value::as_str)) {
                    for t in self.which("items", |t| t["labels"].as_array().is_some_and(|l| l.contains(&json!(old)))) {
                        self.change("items", &t, |t| t["labels"].as_array_mut().unwrap().iter_mut().filter(|l| **l == json!(old)).for_each(|l| *l = json!(new)))?;
                    }
                }
                Ok(None)
            }
            "label_update_orders" => {
                for (id, n) in args["id_order_mapping"].as_object().cloned().unwrap_or_default() {
                    self.change("labels", &id, |l| l["item_order"] = n)?;
                }
                Ok(None)
            }
            "label_delete" => {
                let old = self.get("labels", &id).map(|l| l["name"].clone()).unwrap_or(Value::Null);
                self.change("labels", &id, |l| l["is_deleted"] = json!(true))?;
                for t in self.which("items", |t| t["labels"].as_array().is_some_and(|l| l.contains(&old))) {
                    self.change("items", &t, |t| t["labels"].as_array_mut().unwrap().retain(|l| *l != old))?;
                }
                Ok(None)
            }
            "note_add" => {
                let new = self.new_id();
                let on = if args.get("project_id").is_some() { "project_id" } else { "item_id" };
                let of = text(args, on).to_owned();
                if self.get(if on == "item_id" { "items" } else { "projects" }, &of).is_none() {
                    return Err(refusal("ITEM_NOT_FOUND", 22, 404, "Task not found"));
                }
                let mut v = json!({ "id": new, "posted_uid": me, "content": text(args, "content"), "file_attachment": given("file_attachment"), "uids_to_notify": given("uids_to_notify"), "is_deleted": false, "posted_at": at, "reactions": null, "attribution": null });
                v[on] = json!(of);
                self.put(if on == "item_id" { "notes" } else { "project_notes" }, &new, v);
                if on == "item_id" {
                    self.change("items", &of, |t| t["note_count"] = json!(number(t, "note_count").unwrap_or(0) + 1))?;
                }
                Ok(Some(new))
            }
            "note_update" | "note_delete" => {
                let of = if self.get("notes", &id).is_some() { "notes" } else { "project_notes" };
                if kind == "note_update" {
                    return self.set(of, args, &["content", "file_attachment"]);
                }
                self.change(of, &id, |n| n["is_deleted"] = json!(true))?;
                Ok(None)
            }
            "reminder_add" => {
                let limits = self.singles.get("user_plan_limits").map(|l| l.0["current"].clone()).unwrap_or(Value::Null);
                let at_due = text(args, "type") == "relative" && number(args, "minute_offset") == Some(0);
                if limits["reminders"] == json!(false) && !(at_due && limits["reminders_at_due"] != json!(false)) {
                    return Err(refusal("PREMIUM_ONLY", 32, 403, "Reminders are not in your plan"));
                }
                let due = self.due(&given("due").unwrap_or(Value::Null))?;
                let new = self.new_id();
                let mut v = json!({ "id": new, "notify_uid": me, "item_id": text(args, "item_id"), "type": text(args, "type"), "is_deleted": false, "is_urgent": false });
                if text(args, "type") == "location" {
                    for k in ["name", "loc_lat", "loc_long", "loc_trigger", "radius"] {
                        v[k] = given(k).unwrap_or(Value::Null);
                    }
                    let place = json!([v["name"], v["loc_lat"], v["loc_long"]]);
                    let id = [text(&v, "name"), text(&v, "loc_lat"), text(&v, "loc_long")].join("|");
                    self.put("locations", &id, place);
                } else if due.is_null() {
                    v["minute_offset"] = given("minute_offset").unwrap_or(json!(0))
                } else {
                    v["due"] = due
                }
                self.put("reminders", &new, v);
                Ok(Some(new))
            }
            "reminder_update" => self.set("reminders", args, &["minute_offset", "name", "loc_lat", "loc_long", "loc_trigger", "radius"]),
            "reminder_delete" => {
                self.change("reminders", &id, |r| r["is_deleted"] = json!(true))?;
                Ok(None)
            }
            "view_options_set" => {
                capitals(args)?;
                let name = crate::model::ViewOption::name(text(args, "view_type"), args.get("object_id").and_then(Value::as_str));
                // (One that was deleted comes back as it was.)
                let mut v = self.get("view_options", &name).cloned().unwrap_or_else(|| json!({}));
                v["is_deleted"] = json!(false);
                for (k, new) in args.as_object().into_iter().flatten() {
                    // (The columns' are the one field that is patched.)
                    if k == "property_settings" { patch(&mut v[k], new) } else { v[k] = new.clone() }
                }
                self.put("view_options", &name, v);
                Ok(None)
            }
            "user_update" | "user_settings_update" => {
                let of = if kind == "user_update" { "user" } else { "user_settings" };
                let mut v = self.singles.get(of).map(|u| u.0.clone()).unwrap_or_else(|| json!({}));
                for (k, new) in args.as_object().into_iter().flatten() {
                    v[k] = new.clone();
                }
                self.single(of, v);
                Ok(None)
            }
            _ => Err(refusal("UNKNOWN_COMMAND", 19, 400, "Unknown command")),
        }
    }
}

/// Todoist takes the words of a view in capitals alone.
fn capitals(args: &Value) -> Result<(), Value> {
    let of = |key: &str| -> &[&str] {
        match key {
            "view_type" => &["TODAY", "UPCOMING", "ASSIGNED_TO_ME", "PROJECT", "LABEL", "FILTER", "WORKSPACE_FILTER"],
            "view_mode" => &["LIST", "BOARD", "CALENDAR", "TABLE"],
            "grouped_by" => &["ASSIGNEE", "ADDED_DATE", "DUE_DATE", "DEADLINE", "LABEL", "PRIORITY", "PROJECT", "WORKSPACE"],
            "sorted_by" => &["ALPHABETICALLY", "ASSIGNEE", "ADDED_DATE", "DUE_DATE", "DEADLINE", "LABEL", "PRIORITY", "PROJECT", "WORKSPACE", "MANUAL"],
            _ => &["ASC", "DESC"],
        }
    };
    let good = ["view_type", "view_mode", "grouped_by", "sorted_by", "sort_order"].iter().all(|k| args.get(*k).and_then(Value::as_str).is_none_or(|v| of(k).contains(&v)));
    if good { Ok(()) } else { Err(refusal("INVALID_ARGUMENT_VALUE", 20, 400, "Invalid argument value")) }
}

/// A JSON merge patch: null takes a key away.
fn patch(v: &mut Value, with: &Value) {
    let Some(with) = with.as_object() else {
        *v = with.clone();
        return;
    };
    if !v.is_object() {
        *v = json!({});
    }
    for (k, new) in with {
        if new.is_null() {
            v.as_object_mut().and_then(|v| v.remove(k));
        } else {
            patch(&mut v[k], new);
        }
    }
}

fn with_id(args: &Value, id: &str) -> Value {
    let mut a = args.clone();
    a["id"] = json!(id);
    a
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn timed(d: Date, t: Option<jiff::civil::Time>) -> String {
    t.map_or_else(|| d.to_string(), |t| format!("{d}T{:02}:{:02}:00.000000", t.hour(), t.minute()))
}

/// The invented accounts.
mod accounts {
    use super::*;

    pub fn project(id: &str, me: &str, name: &str, color: &str, parent: Value, key: Value, at: &str) -> Value {
        json!({
            "id": id, "can_assign_tasks": false, "can_comment": true, "child_order": 1, "order_key": key, "is_collapsed": false, "color": color, "icon": null, "creator_uid": me,
            "created_at": at, "is_archived": false, "is_deleted": false, "is_favorite": false, "is_frozen": false, "name": name, "is_shared": false, "updated_at": at,
            "view_style": "list", "default_order": 0, "default_order_key": null, "description": "", "public_key": "", "access": null, "role": null, "parent_id": parent, "inbox_project": false
        })
    }

    fn user(s: &mut State, name: &str, lang: &str) {
        let user = json!({
            "id": "4711", "email": "sam@example.org", "full_name": name, "has_password": true, "verification_status": "verified", "mfa_enabled": false, "token": s.token, "is_premium": true,
            "has_started_a_trial": false, "date_format": 0, "time_format": 0, "sort_order": 0, "theme_id": "0", "theme_appearance": "system", "start_day": 1, "weekend_start_day": 6,
            "next_week": 1, "auto_reminder": 0, "start_page": "today", "lang": lang, "inbox_project_id": "6inbox0001", "tz_info": { "timezone": "Europe/Amsterdam" }, "karma": 1200.0,
            "daily_goal": 5, "weekly_goal": 25, "days_off": [6, 7], "is_celebrations_enabled": true, "share_limit": 5, "features": {}, "feature_identifier": "x", "joinable_workspace": null,
            "onboarding_completed": true, "onboarding_initiated": true, "onboarding_started": true, "activated_user": true, "has_magic_number": false, "capture_sessions_usage": null,
            "websocket_url": "ws://127.0.0.1:1/?token=standin-push"
        });
        s.single("user", user);
        s.single("user_settings", json!({ "reminder_push": true, "reminder_desktop": true, "reminder_email": false, "completed_sound_desktop": true, "reset_recurring_subtasks": false }));
        let at = s.stamp();
        let mut inbox = project("6inbox0001", "4711", "Inbox", "grey", Value::Null, json!("a0"), &at);
        inbox["inbox_project"] = json!(true);
        s.put("projects", "6inbox0001", inbox);
    }

    fn plan(s: &mut State, free: bool) {
        let v = if free {
            json!({ "plan_name": "free", "max_projects": 5, "max_sections": 20, "max_tasks": 300, "max_labels": 500, "max_filters": 3, "reminders": false, "reminders_at_due": true, "deadlines": false, "durations": false, "comments": true, "uploads": true, "upload_limit_mb": 5, "completed_tasks": true, "activity_log": true, "activity_log_limit": 7, "calendar_layout": false, "table_layout": false, "project_icons": false, "filters": true, "templates": true, "automatic_backups": false, "email_forwarding": true, "max_reminders_location": 0, "weekly_trends": false, "max_collaborators": 5 })
        } else {
            json!({ "plan_name": "pro", "max_projects": 300, "max_sections": 20, "max_tasks": 300, "max_labels": 500, "max_filters": 150, "reminders": true, "reminders_at_due": true, "deadlines": true, "durations": true, "comments": true, "uploads": true, "upload_limit_mb": 100, "completed_tasks": true, "activity_log": true, "activity_log_limit": -1, "calendar_layout": true, "table_layout": true, "project_icons": true, "filters": true, "templates": true, "automatic_backups": true, "email_forwarding": true, "max_reminders_location": 300, "weekly_trends": true, "max_collaborators": 25 })
        };
        s.single("user_plan_limits", json!({ "current": v, "next": null }));
    }

    fn run(s: &mut State, kind: &str, args: Value) -> String {
        s.run(kind, &args).unwrap_or_else(|e| panic!("{kind} {args}: {e}")).unwrap_or_default()
    }

    fn named(s: &mut State, name: &str, color: &str, parent: Option<&str>) -> String {
        run(s, "project_add", json!({ "name": name, "color": color, "parent_id": parent }))
    }

    pub fn fill(s: &mut State, account: &str) {
        user(s, "Sam Example", if account == "dutch" { "nl" } else { "en" });
        plan(s, false);
        s.templates = super::more::library();
        match account {
            "empty" => {}
            "full" => full(s, false),
            "huge" => full(s, true),
            _ => ordinary(s, account),
        }
        // (Last, so that an account can hold more than its plan lets in.)
        plan(s, matches!(account, "free" | "over"));
    }

    fn ordinary(s: &mut State, account: &str) {
        let today = s.now().date();
        let day = |n: i32| json!({ "date": plus(today, n).to_string() });
        let hour = |n: i32, h: i8, m: i8| json!({ "date": timed(plus(today, n), jiff::civil::Time::new(h, m, 0, 0).ok()) });
        let paid = !matches!(account, "free" | "over");
        let labels = [("phone", "blue"), ("shop", "lime_green"), ("waiting", "orange"), ("garden", "green")];
        for (l, c) in labels {
            run(s, "label_add", json!({ "name": l, "color": c, "is_favorite": l == "waiting" }));
        }
        let kitchen = named(s, "Kitchen", "red", None);
        let garden = named(s, "Garden", "green", None);
        let beds = named(s, "Raised beds", "olive_green", Some(&garden));
        let trip = named(s, "Trip to Texel", "sky_blue", None);
        let work = named(s, "Work", "grape", None);
        run(s, "project_update", json!({ "id": kitchen, "is_favorite": true, "description": "New cabinets, water and light. Ready before the summer." }));
        if account == "over" {
            // (Two more than the plan has: Todoist shows them and lets
            // nothing in them change.)
            for (n, c) in [("Books to read", "teal"), ("Band", "magenta")] {
                let id = named(s, n, c, None);
                run(s, "item_add", json!({ "project_id": id, "content": format!("First thing in {n}") }));
                s.change("projects", &id, |p| p["is_frozen"] = json!(true)).unwrap();
            }
        }
        let water = run(s, "section_add", json!({ "project_id": kitchen, "name": "Water and power" }));
        let cabinets = run(s, "section_add", json!({ "project_id": kitchen, "name": "Cabinets", "description": "The fitter comes in week 3" }));
        let add = |s: &mut State, args: Value| run(s, "item_add", args);
        let tiles = add(s, json!({ "project_id": kitchen, "content": "Order the tiles", "priority": 4, "due": day(-2), "labels": ["shop"], "description": "24 of the grey ones and 6 white" }));
        let worktop = add(
            s,
            json!({ "project_id": kitchen, "content": "Choose the worktop", "priority": 3, "due": hour(0, 23, 0), "auto_reminder": true, "description": "Oak or stone. **Oak** needs oil twice a year.\nSee [the samples](https://example.org/samples)." }),
        );
        let first = add(s, json!({ "project_id": kitchen, "parent_id": worktop, "content": "Measure the corner" }));
        add(s, json!({ "project_id": kitchen, "parent_id": worktop, "content": "Ask two suppliers for a price", "due": day(1), "labels": ["phone"] }));
        add(s, json!({ "project_id": kitchen, "parent_id": worktop, "content": "Collect the samples" }));
        run(s, "item_complete", json!({ "id": first }));
        let plumber =
            add(s, json!({ "project_id": kitchen, "section_id": water, "content": "Call the plumber about the tap", "priority": 4, "due": hour(1, 9, 0), "labels": ["phone"], "auto_reminder": true }));
        if paid {
            run(s, "item_update", json!({ "id": plumber, "duration": { "amount": 30, "unit": "minute" }, "deadline": day(4) }));
            run(s, "item_update", json!({ "id": tiles, "deadline": day(6) }));
        }
        add(s, json!({ "project_id": kitchen, "section_id": water, "content": "Move the socket behind the fridge", "due": day(3), "labels": ["waiting"] }));
        add(s, json!({ "project_id": kitchen, "section_id": water, "content": "* Fuse box: group 4 is the oven" }));
        add(s, json!({ "project_id": kitchen, "section_id": cabinets, "content": "Pick the handles", "priority": 2, "due": day(5) }));
        add(s, json!({ "project_id": kitchen, "section_id": cabinets, "content": "Check the drawing of the tall cabinet against the height of the ceiling before it is ordered", "due": day(12) }));
        add(s, json!({ "project_id": garden, "content": "Water the tomatoes", "due": { "string": "every day at 19:00", "lang": "en" }, "labels": ["garden"] }));
        add(s, json!({ "project_id": garden, "content": "Mow the lawn", "due": { "string": "every sat", "lang": "en" }, "labels": ["garden"] }));
        add(s, json!({ "project_id": beds, "content": "Sow the radishes", "priority": 2, "due": day(2) }));
        let ferry = add(s, json!({ "project_id": trip, "content": "Book the ferry", "priority": 3, "due": day(0) }));
        let tent = add(s, json!({ "project_id": trip, "content": "Ask Mona for the tent", "labels": ["phone", "waiting"] }));
        add(s, json!({ "project_id": work, "content": "Send the minutes", "due": day(-1) }));
        add(s, json!({ "project_id": work, "content": "Prepare the interview", "priority": 3, "due": hour(1, 14, 30) }));
        add(s, json!({ "content": "Renew the passport", "priority": 2, "due": day(9) }));
        add(s, json!({ "content": "Idea: a shelf above the stairs" }));
        add(s, json!({ "content": "Return the drill to Joost", "due": day(0) }));
        run(s, "note_add", json!({ "item_id": worktop, "content": "The stone one is 3 cm, the oak 4. The tap needs a longer thread for oak." }));
        let file = json!({ "file_name": "samples.txt", "file_size": 28, "file_type": "text/plain", "file_url": "FILE", "upload_state": "completed", "resource_type": "file" });
        run(s, "note_add", json!({ "item_id": worktop, "content": "Prices from the first supplier", "file_attachment": file }));
        // Completed over the last days.
        for (n, name, project) in [(0, "Pay the deposit", &kitchen), (1, "Draw the floor plan", &kitchen), (1, "Prune the apple tree", &garden), (6, "Choose the paint", &kitchen)] {
            let id = add(s, json!({ "project_id": project, "content": name }));
            let at = s.now().checked_sub(((n * 24) as i64).hours()).unwrap().timestamp().strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
            s.change("items", &id, |t| (t["checked"], t["completed_at"]) = (json!(true), json!(at))).unwrap();
        }
        let old = named(s, "Bathroom", "teal", None);
        run(s, "project_archive", json!({ "id": old }));
        for (name, query, color, favorite) in [
            ("Urgent", "p1 | overdue", "red", true),
            ("This week", "7 days & !no date", "sky_blue", false),
            ("Calls and waiting", "@phone, @waiting", "orange", false),
            ("Garden without a date", "##Garden & no date", "green", false),
        ] {
            run(s, "filter_add", json!({ "name": name, "query": query, "color": color, "is_favorite": favorite }));
        }
        if account == "shared" {
            super::more::share(s, &trip, &worktop, &ferry, &tent);
        }
    }

    /// Projects up to Todoist's limit, with long names and every colour.
    /// Two of them are filled up ("huge": all of them, which is as much as
    /// an account can hold).
    fn full(s: &mut State, all: bool) {
        let colors = [
            "berry_red",
            "red",
            "orange",
            "yellow",
            "olive_green",
            "lime_green",
            "green",
            "mint_green",
            "teal",
            "sky_blue",
            "light_blue",
            "blue",
            "grape",
            "violet",
            "lavender",
            "magenta",
            "salmon",
            "charcoal",
            "grey",
            "taupe",
        ];
        let today = s.now().date();
        let at = s.stamp();
        let keys = key::spread(300);
        for n in 0..300 {
            let name = match n % 7 {
                0 => format!("Project {n} with a name that goes on for longer than any sidebar is wide"),
                1 => format!("Проект {n}"),
                2 => format!("企画 {n}"),
                _ => format!("Project {n}"),
            };
            let p = s.new_id();
            s.put("projects", &p, project(&p, "4711", &name, colors[n % colors.len()], Value::Null, json!(keys[n]), &at));
            for (t, key) in keys.iter().enumerate().take(if n < 2 || all { 300 } else { 12 }) {
                let id = s.new_id();
                let due = (t % 3 == 0).then(|| json!({ "date": plus(today, (t % 40) as i32 - 5).to_string(), "timezone": null, "string": "", "lang": "en", "is_recurring": false }));
                let v = task(&id, "4711", &p, Value::Null, Value::Null, &format!("Task {t} of project {n}"), json!(key), &at);
                s.put("items", &id, with(v, &[("priority", json!(t % 4 + 1)), ("due", json!(due))]));
            }
        }
    }

    fn with(mut v: Value, fields: &[(&str, Value)]) -> Value {
        for (k, new) in fields {
            v[*k] = new.clone();
        }
        v
    }

    #[allow(clippy::too_many_arguments)]
    pub fn task(id: &str, me: &str, project: &str, section: Value, parent: Value, content: &str, key: Value, at: &str) -> Value {
        json!({
            "id": id, "user_id": me, "project_id": project, "section_id": section, "parent_id": parent, "added_by_uid": me, "assigned_by_uid": null, "responsible_uid": null, "labels": [],
            "deadline": null, "duration": null, "is_collapsed": false, "checked": false, "is_deleted": false, "added_at": at, "completed_at": null, "completed_by_uid": null, "updated_at": at,
            "due": null, "priority": 1, "child_order": 1, "order_key": key, "content": content, "description": "", "note_count": 0, "day_order": -1, "completed_count": 0, "postponed_count": 0,
            "attribution": null
        })
    }
}
