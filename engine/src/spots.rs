//! Finds places by name, for a reminder at a place. Todoist has no address
//! for that, so the words go to Photon, a search over OpenStreetMap that
//! needs no account. Nothing else goes along: no token, no task and not
//! where this computer is.

use std::time::Duration;

use serde_json::Value;

use crate::{
    model::{Spot, text},
    net::{Fault, TODOIST, escape},
};

const PHOTON: &str = "https://photon.komoot.io";

/// How far around a place counts as being there, in metres: what
/// Todoist's own apps set.
pub const RADIUS: i64 = 100;

/// The languages Photon can answer in.
const TONGUES: &[&str] = &["en", "de", "fr", "it"];

pub(crate) fn agent() -> ureq::Agent {
    olo_pqc::tls::install_default();
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(Duration::from_secs(15))).http_status_as_error(false).max_redirects(0).build().into()
}

/// A place with the lines that tell it from others of its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub spot: Spot,
    pub name: String,
    pub about: String,
}

pub fn read(v: &Value) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for f in v["features"].as_array().into_iter().flatten() {
        let (p, at) = (&f["properties"], &f["geometry"]["coordinates"]);
        let (Some(long), Some(lat)) = (at[0].as_f64(), at[1].as_f64()) else { continue };
        let street = [text(p, "street"), text(p, "housenumber")].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let name = if text(p, "name").is_empty() { street.clone() } else { text(p, "name").to_owned() };
        if name.is_empty() {
            continue;
        }
        let mut about: Vec<&str> = Vec::new();
        for part in [&street, text(p, "city"), text(p, "state"), text(p, "country")] {
            if !part.is_empty() && *part != name && !about.contains(&part) {
                about.push(part);
            }
        }
        let about = about.join(", ");
        if out.iter().any(|f| f.name == name && f.about == about) {
            continue;
        }
        out.push(Found { spot: Spot { name: name.clone(), lat: lat.to_string(), long: long.to_string(), leaving: false, radius: RADIUS }, name, about });
    }
    out
}

/// The places these words may mean, the likeliest first.
pub fn find(words: &str, lang: &str) -> Result<Vec<Found>, Fault> {
    // (A test's stand-in answers for Photon too.)
    let server = crate::account::server();
    let base = if server == TODOIST { PHOTON.to_owned() } else { server };
    let lang = if TONGUES.contains(&lang) { lang } else { "default" };
    let lost = |e: &dyn std::fmt::Display| Fault::Unreachable(e.to_string());
    let request = ureq::http::Request::builder().uri(format!("{base}/api/?q={}&limit=8&lang={lang}", escape(words.trim()))).header("User-Agent", concat!("Tickbox/", env!("CARGO_PKG_VERSION")));
    let mut a = agent().run(request.body(()).map_err(|e| lost(&e))?).map_err(|e| lost(&e))?;
    if !a.status().is_success() {
        return Err(Fault::Server(a.status().as_u16()));
    }
    let said = a.body_mut().with_config().limit(4 << 20).read_to_vec().map_err(|e| lost(&e))?;
    serde_json::from_slice(&said).map(|v| read(&v)).map_err(|e| lost(&e))
}
