//! Tickbox: a Todoist client for Olo. See `docs/DESIGN.md`.

mod account;
mod acts;
mod board;
mod cal;
mod card;
mod cheer;
mod cli;
mod date;
mod display;
mod faces;
mod files;
mod filled;
mod find;
mod forms;
mod goals;
mod hub;
mod list;
mod lit;
mod log;
mod markdown;
mod marks;
mod more;
mod motion;
mod panel;
mod pick;
mod quick;
mod remind;
mod service;
mod share;
mod side;
mod signs;
mod sizes;
mod spot;
mod status;
mod sweep;
mod table;
mod templates;
mod told;
mod update;
mod view;
mod win;
#[macro_use]
mod words;

use std::process::ExitCode;

use olo_kit::instance::{self, Launch};

use win::Msg;

pub const APP_ID: &str = "io.github.florisvlasveld.Tickbox";
/// The desktop entry, without its ending.
pub const DESKTOP: &str = APP_ID;
pub const ICON: &str = APP_ID;

/// The release this is, "2026.12.23-1", or the Olo release it was built
/// for from source, "2026.12.23-dev".
pub fn version() -> String {
    // (A test says which one it is, so that there can be a newer one.)
    if update::testing()
        && let Ok(v) = std::env::var("TICKBOX_AS")
    {
        return v;
    }
    let of = |tag: &str| tag.trim_start_matches('v').to_owned();
    match (option_env!("TICKBOX_RELEASE"), option_env!("TICKBOX_OLO_TAG")) {
        (Some(release), _) if !release.is_empty() => of(release),
        (_, tag) => format!("{}-dev", of(tag.unwrap_or(env!("CARGO_PKG_VERSION")))),
    }
}

/// What a launch asks of the window.
fn command(args: &[String]) -> Option<String> {
    let at = args.iter().position(|a| a == "--show")?;
    Some(format!("show:{}", args.get(at + 1)?))
}

fn main() -> ExitCode {
    olo_crash::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let service = args.first().is_some_and(|a| a == "--service");
    // (A one-job command says what went wrong itself.)
    let quiet = if service || args.is_empty() { "info" } else { "error" };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(quiet));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).try_init();
    if let Err(e) = tickbox_core::account::secrets() {
        eprintln!("tickbox: {e}");
        return ExitCode::FAILURE;
    }
    let wait = args.iter().any(|a| a == "--wait");
    let rest = args.iter().skip(1).find(|a| *a != "--wait").map(String::as_str);
    match (args.first().map(String::as_str), rest) {
        (Some("--help" | "-h"), _) => {
            print!("{}", cli::HELP);
            return ExitCode::SUCCESS;
        }
        (Some("--version"), _) => {
            println!("tickbox {}", version());
            return ExitCode::SUCCESS;
        }
        (Some("--print"), place) => return cli::print(place),
        (Some("--add"), Some(text)) => return cli::add(text, wait),
        (Some("--done"), Some(id)) => return cli::done(id, wait),
        (Some("--sync"), _) => return cli::sync(),
        (Some("--check-update" | "--update"), _) => return olo_app_update::command(update::app(), &args, || None).unwrap_or(ExitCode::FAILURE),
        (Some("--service"), _) => return service::run(),
        (Some("--add" | "--done"), None) => {
            eprint!("{}", cli::HELP);
            return ExitCode::FAILURE;
        }
        _ => {}
    }
    if instance::forward(APP_ID, &args) {
        return ExitCode::SUCCESS;
    }
    hub::hub().start();
    olo_kit::run(APP_ID, |app| {
        // (Several windows make one state, and a form that would lose what
        // is typed in it holds an upgrade up. Once Olo's display server has
        // gone the form has too, and nobody can close it: waiting for it left
        // a Tickbox without a window, which also took what was started next.)
        olo_kit::on_upgrade(|windows| serde_json::to_string(&windows).ok());
        olo_kit::upgrade_waits_while(|| !olo_kit::compositor_lost() && panel::form_open());
        let open = || win::main(win::Saved::default());
        let mut window = None;
        if let Some(state) = olo_kit::restored_state() {
            window = win::restore(&state);
            if window.is_none() && !quick::is_open() {
                window = Some(open());
            }
        } else if args.first().is_some_and(|a| a == "--quick") {
            quick::window(None, None);
        } else {
            let main = open();
            if let Some(c) = command(&args) {
                main.messenger().send(Msg::Command(c));
            }
            window = Some(main);
        }
        // (Installed from this window, a command or by hand: go on as that.)
        std::mem::forget(olo_kit::watch::watch(service::program(), |_| update::follow()));
        instance::listen(APP_ID, olo_kit::proxy());
        olo_kit::message_handler(app, move |message, _| {
            let Ok(launch) = message.downcast::<Launch>() else { return };
            if launch.args.first().is_some_and(|a| a == "--quick") {
                quick::window(None, window.as_ref().filter(|w| w.is_open()).map(|w| w.messenger()));
                return;
            }
            if !olo_kit::raise(window.as_ref()) {
                window = Some(open());
            }
            if let (Some(c), Some(w)) = (command(&launch.args), &window) {
                w.messenger().send(Msg::Command(c));
            }
        });
    });
    hub::hub().finish();
    update::written();
    ExitCode::SUCCESS
}
