//! Who is signed in, and where things are. The token is in the login
//! keyring and nowhere else.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    model::{Id, id_of, text},
    net::{Api, Fault, Guard, TODOIST, Token},
    store::{Store, Trouble},
    sync,
};

pub const APP_ID: &str = "io.github.florisvlasveld.Tickbox";

/// Where a person finds their token.
pub const TOKEN_PAGE: &str = "https://app.todoist.com/app/settings/integrations/developer";

/// Who is signed in on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// It isn't a token, or Todoist doesn't know it.
    Token,
    Net(Fault),
    /// The keyring is locked and stayed locked.
    Locked,
    Keyring(String),
    Store(Trouble),
    /// The token is for someone else than who is signed in here: their
    /// address.
    Another(String),
    Stopped,
}

/// Another address for Todoist: a test's stand-in, on this computer.
pub fn server() -> String {
    std::env::var("TICKBOX_SERVER").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| TODOIST.into())
}

/// The folder a test keeps its tokens in. A program with a stand-in's
/// address and no such folder doesn't start: a real token never goes to
/// a test's server, and a test never opens the real keyring.
pub fn secrets() -> Result<Option<PathBuf>, String> {
    let folder = std::env::var_os("TICKBOX_SECRETS").map(PathBuf::from);
    match (server() == TODOIST, folder) {
        (true, None) => Ok(None),
        (false, Some(f)) => Ok(Some(f)),
        (false, None) => Err("TICKBOX_SERVER names a stand-in, so TICKBOX_SECRETS has to name a folder for its tokens".into()),
        (true, Some(_)) => Err("TICKBOX_SECRETS is for a stand-in: set TICKBOX_SERVER too".into()),
    }
}

pub fn data() -> PathBuf {
    olo_xdg::user_data_home().unwrap_or_else(|| PathBuf::from("/nonexistent")).join("tickbox")
}

fn listed() -> PathBuf {
    data().join("account.json")
}

/// The account that is signed in.
pub fn current() -> Option<Account> {
    serde_json::from_slice(&std::fs::read(listed()).ok()?).ok()
}

/// The file that says who is signed in: the service watches it.
pub fn watched() -> PathBuf {
    listed()
}

impl Account {
    pub fn folder(&self) -> PathBuf {
        // (An ID is letters and digits. Anything else never becomes a path.)
        let id: String = self.id.chars().filter(char::is_ascii_alphanumeric).collect();
        data().join(id)
    }

    pub fn store(&self) -> Result<Store, Trouble> {
        Store::open(&self.folder())
    }

    fn attributes(&self) -> [(&str, &str); 2] {
        [("application", APP_ID), ("account", &self.id)]
    }

    /// The token, from the keyring. Asks for it: never on a window's own
    /// thread.
    pub fn token(&self) -> Result<Token, Refusal> {
        if let Some(folder) = secrets().map_err(Refusal::Keyring)? {
            let t = std::fs::read_to_string(folder.join(&self.id)).map_err(|e| Refusal::Keyring(e.to_string()))?;
            return Token::new(&t).ok_or(Refusal::Token);
        }
        let found = olo_system::secrets::lookup(&self.attributes()).map_err(|e| Refusal::Keyring(e.to_string()))?;
        match found {
            Some(bytes) => String::from_utf8(bytes).ok().and_then(|t| Token::new(&t)).ok_or(Refusal::Token),
            None if olo_system::secrets::locked() => Err(Refusal::Locked),
            None => Err(Refusal::Token),
        }
    }

    fn keep_token(&self, token: &Token) -> Result<(), Refusal> {
        use std::os::unix::fs::OpenOptionsExt as _;
        if let Some(folder) = secrets().map_err(Refusal::Keyring)? {
            let write = || -> std::io::Result<()> {
                use std::io::Write as _;
                std::fs::create_dir_all(&folder)?;
                std::fs::File::options().create(true).truncate(true).write(true).mode(0o600).open(folder.join(&self.id))?.write_all(token.reveal().as_bytes())
            };
            return write().map_err(|e| Refusal::Keyring(e.to_string()));
        }
        if olo_system::secrets::locked() && !olo_system::secrets::unlock().unwrap_or(false) {
            return Err(Refusal::Locked);
        }
        olo_system::secrets::store("Tickbox: Todoist", &self.attributes(), token.reveal().as_bytes()).map_err(|e| Refusal::Keyring(e.to_string()))
    }

    fn drop_token(&self) -> Result<(), Refusal> {
        if let Some(folder) = secrets().map_err(Refusal::Keyring)? {
            return match std::fs::remove_file(folder.join(&self.id)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Refusal::Keyring(e.to_string())),
                _ => Ok(()),
            };
        }
        olo_system::secrets::delete(&self.attributes()).map(|_| ()).map_err(|e| Refusal::Keyring(e.to_string()))
    }

    /// Requests for this account, under what its settings allow.
    pub fn api(&self, store: &Store) -> Result<Api, Refusal> {
        Ok(Api::new(&server(), self.token()?, guard(store)))
    }
}

/// The one project a trial build may change, said when it is built.
pub fn only_project() -> Option<&'static str> {
    option_env!("TICKBOX_ONLY_PROJECT").filter(|p| !p.is_empty())
}

/// What may be sent: nothing while Read-Only is on. A build made with
/// TICKBOX_ONLY_PROJECT lets out changes to that one project and nothing
/// else, whatever the setting.
pub fn guard(store: &Store) -> Guard {
    let read_only = store.meta("read_only").map_or(true, |v| v.as_deref() == Some("1"));
    match (read_only, option_env!("TICKBOX_ONLY_PROJECT")) {
        (true, _) => Guard::ReadOnly,
        (false, Some(p)) => Guard::OneProject(p.into()),
        (false, None) => Guard::Everything,
    }
}

/// Asks Todoist whose token this is, then keeps it and makes the
/// account's copy. Nothing is kept of a token Todoist refuses, or once
/// `stop` says so. With `read_only`, nothing is sent from the start.
pub fn sign_in(typed: &str, read_only: bool, stop: &dyn Fn() -> bool) -> Result<Account, Refusal> {
    secrets().map_err(Refusal::Keyring)?;
    let token = Token::new(typed).ok_or(Refusal::Token)?;
    let api = Api::new(&server(), token.clone(), Guard::ReadOnly);
    let user: Value = match sync::who(&api) {
        Ok(u) => u,
        Err(Fault::Token) => return Err(Refusal::Token),
        Err(e) => return Err(Refusal::Net(e)),
    };
    let id: Id = id_of(&user, "id").unwrap_or_default();
    let account = Account { id: id.to_string(), name: text(&user, "full_name").into(), email: text(&user, "email").into() };
    // (Someone else's copy may hold changes that weren't sent.)
    if let Some(now) = current().filter(|a| a.id != account.id) {
        return Err(Refusal::Another(now.email));
    }
    if stop() {
        return Err(Refusal::Stopped);
    }
    account.keep_token(&token)?;
    let store = account.store().map_err(Refusal::Store)?;
    let set = |key: &str, value: &str| store.set_meta(key, value).map_err(Refusal::Store);
    set("read_only", if read_only { "1" } else { "0" })?;
    // (Reminders from before this moment don't ring here.)
    if store.meta("signed_in").map_err(Refusal::Store)?.is_none() {
        set("signed_in", &sync::now().to_string())?;
    }
    let said = serde_json::to_vec_pretty(&account).unwrap_or_default();
    olo_xdg::replace_file(&listed(), &said).map_err(|e| Refusal::Store(e.into()))?;
    Ok(account)
}

/// The token goes first, then the copy. What was still waiting goes with
/// it: the window asks before it comes here.
pub fn sign_out(account: &Account) -> Result<(), Refusal> {
    account.drop_token()?;
    let gone = |r: std::io::Result<()>| match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Refusal::Store(e.into())),
        _ => Ok(()),
    };
    gone(std::fs::remove_file(listed()))?;
    gone(std::fs::remove_dir_all(account.folder()))
}
