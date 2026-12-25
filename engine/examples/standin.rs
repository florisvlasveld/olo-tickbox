//! The stand-in Todoist as a program, for pictures and for trying things
//! by hand:
//!
//!     standin ACCOUNT PORT [--sign-in] [--read-only]
//!
//! With `--sign-in` it signs the app in to it first, with the stand-in's
//! own token, so that no token is ever on a command line. That needs
//! TICKBOX_SERVER=http://127.0.0.1:PORT and TICKBOX_SECRETS=FILE, and
//! writes in $XDG_DATA_HOME: give it one of its own.

use tickbox_core::{
    account,
    standin::{Standin, TOKEN},
    sync,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let account = args.first().map_or("ordinary", String::as_str);
    let port = args.get(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let server = Standin::at(account, port);
    if has("--sign-in") {
        assert_eq!(account::server(), server.url(), "TICKBOX_SERVER must name the stand-in");
        let who = account::sign_in(TOKEN, has("--read-only"), &|| false).unwrap_or_else(|e| panic!("signing in: {e:?}"));
        let store = who.store().expect("the copy");
        let api = who.api(&store).expect("the token");
        sync::round(&store, &api, sync::now(), &|| false).unwrap_or_else(|e| panic!("the first round: {e:?}"));
    }
    println!("{}", server.url());
    loop {
        std::thread::park();
    }
}
