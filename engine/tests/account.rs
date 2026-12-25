//! Signing in and out, as the app does it: the address, the folder for
//! the tokens and the home come from the environment, so each test runs
//! this program again with its own.

use std::{path::Path, process::Command};

use serde_json::json;
use tickbox_core::{
    account::{self, Refusal},
    edit::{self, New},
    standin::{Standin, TOKEN},
    sync,
};

/// Runs one of the parts below with a stand-in and a home of its own.
fn apart(part: &str, server: &Standin) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", part, "--nocapture"])
        .env("TICKBOX_SERVER", server.url())
        .env("TICKBOX_SECRETS", home.path().join("secrets"))
        .env("XDG_DATA_HOME", home.path().join("data"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
    assert!(!said.contains(TOKEN), "the token was written out");
    home
}

/// Every file below a folder, as one text.
fn all_in(dir: &Path) -> String {
    let mut out = String::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            out += &all_in(&e.path());
        } else {
            out += &String::from_utf8_lossy(&std::fs::read(e.path()).unwrap());
        }
    }
    out
}

const NEVER: &dyn Fn() -> bool = &|| false;

#[test]
fn read_only_from_the_first_moment() {
    let server = Standin::start("ordinary");
    let home = apart("signs_in_read_only", &server);
    assert_eq!(server.commands(), Vec::<String>::new());
    assert!(!all_in(&home.path().join("data")).contains(TOKEN), "the copy holds no token");
}

#[test]
#[ignore = "read_only_from_the_first_moment runs it"]
fn signs_in_read_only() {
    let who = account::sign_in(TOKEN, true, NEVER).unwrap();
    assert_eq!(account::current().map(|a| a.id), Some(who.id.clone()));
    let store = who.store().unwrap();
    let api = who.api(&store).unwrap();
    sync::round(&store, &api, 1, NEVER).unwrap();
    let world = tickbox_core::Book::open(&store).unwrap().shown;
    assert!(!world.tasks.is_empty());
    // (A program that asks all the same is refused before the network.)
    let step = edit::add(&world, &New { title: "Not to be sent".into(), ..New::default() }).0;
    _ = store.enqueue(&step.forward, 2);
    _ = sync::round(&store, &api, 3, NEVER);
}

#[test]
fn a_wrong_token_or_a_stop_leaves_nothing() {
    let server = Standin::start("ordinary");
    let home = apart("signs_in_wrongly", &server);
    let left = home.path().join("data");
    assert!(!left.exists() || all_in(&left).is_empty(), "a refused sign-in keeps nothing");
    assert!(!home.path().join("secrets").exists() || all_in(&home.path().join("secrets")).is_empty());
}

#[test]
#[ignore = "a_wrong_token_or_a_stop_leaves_nothing runs it"]
fn signs_in_wrongly() {
    assert!(matches!(account::sign_in("two words", false, NEVER), Err(Refusal::Token)));
    assert!(matches!(account::sign_in("fedcba9876543210fedcba9876543210fedcba98", false, NEVER), Err(Refusal::Token)));
    assert!(matches!(account::sign_in(TOKEN, false, &|| true), Err(Refusal::Stopped)));
    assert!(account::current().is_none());
}

/// The copy may hold changes nobody sent: another account's token never
/// takes its place, and the same account's new one does.
#[test]
fn another_account_has_to_wait() {
    let server = Standin::start("ordinary");
    apart("signs_in_twice", &server);
}

#[test]
#[ignore = "another_account_has_to_wait runs it"]
fn signs_in_twice() {
    let who = account::sign_in(TOKEN, false, NEVER).unwrap();
    let store = who.store().unwrap();
    let mark = |v: &str| store.set_meta("mark", v).unwrap();
    mark("mine");
    // (The file says somebody else is signed in.)
    let file = account::watched();
    let mut was: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    was["id"] = json!("999");
    was["email"] = json!("other@example.com");
    std::fs::write(&file, was.to_string()).unwrap();
    assert!(matches!(account::sign_in(TOKEN, false, NEVER), Err(Refusal::Another(e)) if e == "other@example.com"));
    assert_eq!(account::current().unwrap().id, "999");
    std::fs::write(&file, serde_json::to_vec(&who).unwrap()).unwrap();
    let again = account::sign_in(TOKEN, false, NEVER).unwrap();
    assert_eq!(again.store().unwrap().meta("mark").unwrap().as_deref(), Some("mine"));
    account::sign_out(&again).unwrap();
    assert!(account::current().is_none() && !again.folder().exists());
}
