//! The only code that talks to Todoist. Every request goes through
//! [`Api::ask`], and every change it would make through the write guard
//! ([`Guard`]) right before it is sent, whatever the window allowed.

use std::{path::Path, time::Duration};

use serde_json::{Value, json};

use crate::{
    command::KNOWN,
    model::{Id, text},
};

/// Todoist's own address.
pub const TODOIST: &str = "https://api.todoist.com";

/// What signs a person in. It prints as "(token)", so that no message can
/// hold it.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// From what was typed or pasted. Spaces and line ends around it are
    /// dropped. None when it can't be one: what goes in a header has no
    /// spaces and no letters beyond ASCII.
    pub fn new(typed: &str) -> Option<Token> {
        let t = typed.trim();
        (!t.is_empty() && t.len() <= 256 && t.bytes().all(|b| b.is_ascii_graphic())).then(|| Token(t.into()))
    }

    /// The token itself, for the keyring and the request's header.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("(token)")
    }
}

/// What may be sent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Guard {
    /// Reads only. No command and no file leaves.
    #[default]
    ReadOnly,
    /// Reads, and changes to the tasks, sections, comments and view of
    /// this one project: for trying the app on a real account.
    OneProject(Id),
    Everything,
}

impl Guard {
    /// Whether this request may leave. `within` tells whether a command is
    /// about something in the project.
    fn lets(&self, commands: &[Value], within: &dyn Fn(&Value, &str) -> bool) -> Result<(), String> {
        for c in commands {
            let kind = text(c, "type");
            if !KNOWN.contains(&kind) {
                return Err(format!("{kind} is not a change Tickbox makes"));
            }
            match self {
                Guard::ReadOnly => return Err("read-only".into()),
                Guard::OneProject(p) => {
                    let about = kind.starts_with("item_")
                        || kind.starts_with("section_")
                        || kind.starts_with("note_")
                        || kind.starts_with("reminder_")
                        || kind.starts_with("view_options_")
                        || kind == "project_update";
                    if !about || !within(c, p) {
                        return Err(format!("{kind} is outside the project that was named"));
                    }
                }
                Guard::Everything => {}
            }
        }
        Ok(())
    }
}

/// Why a request brought nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// No connection, no answer in time, or one that can't be read.
    Unreachable(String),
    /// 5xx: a fault of Todoist's, likely to pass.
    Server(u16),
    /// Asked too often: nothing more before so many seconds.
    Wait(i64),
    /// Todoist doesn't know the token.
    Token,
    /// 404.
    Unknown,
    /// Any other 4xx, with Todoist's words.
    Refused(u16, String),
    /// The guard kept it here.
    Guarded(String),
    Stopped,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::Unreachable(e) => write!(f, "Todoist can't be reached: {e}"),
            Fault::Server(n) => write!(f, "Todoist has a fault of its own ({n})"),
            Fault::Wait(s) => write!(f, "Todoist asked to wait {s} seconds"),
            Fault::Token => f.write_str("Todoist doesn't know the token"),
            Fault::Unknown => f.write_str("Todoist doesn't have it"),
            Fault::Refused(n, e) => write!(f, "Todoist refused it ({n}): {e}"),
            Fault::Guarded(e) => write!(f, "kept here: {e}"),
            Fault::Stopped => f.write_str("stopped"),
        }
    }
}

pub struct Api {
    agent: olo_net::PerNetwork<ureq::Agent>,
    /// For files, which may take minutes on a slow line.
    files: olo_net::PerNetwork<ureq::Agent>,
    base: String,
    token: Token,
    pub guard: Guard,
}

fn agent(patience: Duration) -> ureq::Agent {
    // TLS by rustls with the system's certificates, as Olo's own clients.
    // A redirect isn't followed: the token goes to the address it is for.
    olo_pqc::tls::install_default();
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(patience)).http_status_as_error(false).max_redirects(0).build().into()
}

/// Letters and digits stay; everything else as %XX.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

struct Answer {
    status: u16,
    retry_after: Option<i64>,
    body: Vec<u8>,
}

impl Api {
    /// `base` is Todoist's address, or a stand-in's on this computer. The
    /// token goes nowhere else.
    pub fn new(base: &str, token: Token, guard: Guard) -> Api {
        Api {
            agent: olo_net::PerNetwork::new(|| agent(Duration::from_secs(60))),
            files: olo_net::PerNetwork::new(|| agent(Duration::from_secs(1800))),
            base: base.trim_end_matches('/').to_owned(),
            token,
            guard,
        }
    }

    fn ask(&self, agent: ureq::Agent, method: &str, path: &str, kind: Option<&str>, body: &[u8]) -> Result<Answer, Fault> {
        use std::io::Read as _;
        let lost = |e: &dyn std::fmt::Display| Fault::Unreachable(e.to_string());
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}/api/v1/{path}", self.base))
            .header("Authorization", format!("Bearer {}", self.token.reveal()))
            .header("User-Agent", concat!("Tickbox/", env!("CARGO_PKG_VERSION")));
        if let Some(kind) = kind {
            request = request.header("Content-Type", kind);
        }
        let request = request.body(body).map_err(|e| lost(&e))?;
        let mut answer = agent.run(request).map_err(|e| lost(&e))?;
        let retry_after = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
        let mut read = Vec::new();
        // (300 projects of 300 tasks are about 90 MB of JSON.)
        answer.body_mut().as_reader().take(512 << 20).read_to_end(&mut read).map_err(|e| lost(&e))?;
        Ok(Answer { status: answer.status().as_u16(), retry_after, body: read })
    }

    fn json(&self, agent: ureq::Agent, method: &str, path: &str, kind: Option<&str>, body: &[u8]) -> Result<Value, Fault> {
        let a = self.ask(agent, method, path, kind, body)?;
        let said: Result<Value, _> = serde_json::from_slice(&a.body);
        match a.status {
            200..=299 => said.map_err(|e| Fault::Unreachable(format!("an answer that can't be read ({e})"))),
            401 => Err(Fault::Token),
            404 => Err(Fault::Unknown),
            429 => {
                let within = said.as_ref().ok().and_then(|v| v.pointer("/error_extra/retry_after")).and_then(Value::as_i64);
                Err(Fault::Wait(a.retry_after.or(within).unwrap_or(60).clamp(1, 3600)))
            }
            500.. => Err(Fault::Server(a.status)),
            n => {
                let said = said.unwrap_or_default();
                Err(Fault::Refused(n, said.pointer("/error_extra/explanation").or_else(|| said.get("error")).and_then(Value::as_str).unwrap_or("").to_owned()))
            }
        }
    }

    pub fn get(&self, path: &str) -> Result<Value, Fault> {
        self.json(self.agent.get(), "GET", path, None, &[])
    }

    /// What the guard says of these commands.
    pub fn lets(&self, commands: &[Value], within: &dyn Fn(&Value, &str) -> bool) -> Result<(), String> {
        self.guard.lets(commands, within)
    }

    /// One request to `/sync`: the commands, and what changed since
    /// `token` ("*" for everything).
    pub fn sync(&self, token: &str, kinds: &[&str], commands: &[Value], within: &dyn Fn(&Value, &str) -> bool) -> Result<Value, Fault> {
        self.guard.lets(commands, within).map_err(Fault::Guarded)?;
        let mut body = format!("sync_token={}&resource_types={}", escape(token), escape(&json!(kinds).to_string()));
        if !commands.is_empty() {
            body.push_str("&commands=");
            body.push_str(&escape(&Value::Array(commands.to_vec()).to_string()));
        }
        self.json(self.agent.get(), "POST", "sync", Some("application/x-www-form-urlencoded"), body.as_bytes())
    }

    /// A change outside `/sync`, about the project it names. In the
    /// guard's narrow mode only that one project's may leave; one that
    /// makes a project, or is about the account, names none.
    fn may(&self, about: Option<&str>) -> Result<(), Fault> {
        match &self.guard {
            Guard::ReadOnly => Err(Fault::Guarded("read-only".into())),
            Guard::OneProject(p) if about != Some(&**p) => Err(Fault::Guarded("outside the project that was named".into())),
            _ => Ok(()),
        }
    }

    /// Makes, changes or removes something that `/sync` has no command
    /// for.
    pub fn change(&self, method: &str, path: &str, body: Option<&Value>, about: Option<&str>) -> Result<Value, Fault> {
        self.may(about)?;
        let body = body.map(Value::to_string).unwrap_or_default();
        self.json(self.files.get(), method, path, (!body.is_empty()).then_some("application/json"), body.as_bytes())
    }

    /// The same with a file.
    pub fn change_by_file(&self, path: &str, fields: &[(&str, &str)], name: &str, kind: &str, bytes: &[u8], about: Option<&str>) -> Result<Value, Fault> {
        self.may(about)?;
        self.form(path, fields, name, kind, bytes)
    }

    fn form(&self, path: &str, fields: &[(&str, &str)], name: &str, kind: &str, bytes: &[u8]) -> Result<Value, Fault> {
        let line = format!("tickbox-{}", crate::command::new_id());
        // (A quote or a line end in a name would end the header early.)
        let plain = |s: &str| s.replace(['"', '\r', '\n'], "_");
        let mut body = Vec::new();
        for (k, v) in fields {
            body.extend_from_slice(format!("--{line}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
        }
        body.extend_from_slice(format!("--{line}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", plain(name), plain(kind)).as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{line}--\r\n").as_bytes());
        self.json(self.files.get(), "POST", path, Some(&format!("multipart/form-data; boundary={line}")), &body)
    }

    /// Sends a file that a comment will carry. What comes back goes into
    /// the comment as it is.
    pub fn upload(&self, file: &Path, name: &str, kind: &str) -> Result<Value, Fault> {
        if self.guard == Guard::ReadOnly {
            return Err(Fault::Guarded("read-only".into()));
        }
        let bytes = std::fs::read(file).map_err(|e| Fault::Refused(0, format!("{name} can't be read: {e}")))?;
        self.form("uploads", &[], name, kind, &bytes)
    }

    /// Something that comes as text, such as a project's CSV.
    pub fn text(&self, path: &str) -> Result<String, Fault> {
        let a = self.ask(self.files.get(), "GET", path, None, &[])?;
        match a.status {
            200..=299 => {
                let said = String::from_utf8(a.body).map_err(|e| Fault::Unreachable(e.to_string()))?;
                // (It is documented as text, and an address that answers
                // text may as well put it in quotes as JSON does.)
                Ok(serde_json::from_str::<String>(&said).unwrap_or(said))
            }
            401 => Err(Fault::Token),
            404 => Err(Fault::Unknown),
            429 => Err(Fault::Wait(a.retry_after.unwrap_or(60).clamp(1, 3600))),
            500.. => Err(Fault::Server(a.status)),
            n => Err(Fault::Refused(n, String::new())),
        }
    }

    /// The whole address of one of Todoist's paths, for a download.
    pub fn address(&self, path: &str) -> String {
        format!("{}/api/v1/{path}", self.base)
    }

    /// A comment's file, to `into`. The token goes along only to Todoist's
    /// own hosts; other addresses are asked without it.
    pub fn download(&self, url: &str, into: &Path, progress: &dyn Fn(u64, Option<u64>) -> bool) -> Result<(), Fault> {
        use std::io::{Read as _, Write as _};
        let lost = |e: &dyn std::fmt::Display| Fault::Unreachable(e.to_string());
        let mut request = ureq::http::Request::builder().uri(url).header("User-Agent", concat!("Tickbox/", env!("CARGO_PKG_VERSION")));
        if url.starts_with("https://files.todoist.com/") || url.starts_with(&format!("{}/", self.base)) {
            request = request.header("Authorization", format!("Bearer {}", self.token.reveal()));
        }
        let mut answer = self.files.get().run(request.body(()).map_err(|e| lost(&e))?).map_err(|e| lost(&e))?;
        // (A file's address may send on to where it is stored: that one is
        // asked once, without the token.)
        if answer.status().is_redirection()
            && let Some(to) = answer.headers().get("location").and_then(|v| v.to_str().ok()).filter(|to| to.starts_with("https://"))
        {
            let again = ureq::http::Request::builder().uri(to).body(()).map_err(|e| lost(&e))?;
            answer = self.files.get().run(again).map_err(|e| lost(&e))?;
        }
        match answer.status().as_u16() {
            200 => {}
            404 | 410 => return Err(Fault::Unknown),
            n => return Err(Fault::Refused(n, String::new())),
        }
        let size = answer.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        let part = into.with_extension("part");
        let mut out = std::fs::File::create(&part).map_err(|e| lost(&e))?;
        let (mut read, mut done) = (answer.body_mut().as_reader(), 0);
        let mut buffer = vec![0; 64 << 10];
        loop {
            if !progress(done, size) {
                drop(out);
                let _ = std::fs::remove_file(&part);
                return Err(Fault::Stopped);
            }
            let n = read.read(&mut buffer).map_err(|e| lost(&e))?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n]).map_err(|e| lost(&e))?;
            done += n as u64;
        }
        std::fs::rename(&part, into).map_err(|e| lost(&e))
    }
}
