//! Listens on the address Todoist gives an account for push. Its
//! documentation says nothing of what arrives there, so a message only
//! means that something changed, and the sync asks what.
//!
//! The address holds a secret. It is asked for each time, kept nowhere
//! and never in what goes wrong.

use std::{
    io::{Read, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Condvar,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use olo_sync::Mutex;
use tungstenite::{Message, http::Uri};

use crate::net::{Fault, TODOIST};

const PATIENCE: Duration = Duration::from_secs(15);

/// Ends a listening, from another thread.
#[derive(Clone, Default)]
pub struct Stop(Arc<Inner>);

#[derive(Default)]
struct Inner {
    stopped: AtomicBool,
    line: Mutex<Option<TcpStream>>,
    waiting: std::sync::Mutex<()>,
    bell: Condvar,
}

impl Stop {
    pub fn stop(&self) {
        {
            let _held = self.0.waiting.lock().unwrap_or_else(|e| e.into_inner());
            self.0.stopped.store(true, Ordering::Relaxed);
        }
        self.0.bell.notify_all();
        self.cut();
    }

    /// Ends the connection there is. (The network is another one now, and
    /// the old line would stay silent for ever.)
    pub fn cut(&self) {
        if let Some(l) = self.0.line.lock().unwrap().take() {
            _ = l.shutdown(Shutdown::Both);
        }
    }

    pub fn stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Relaxed)
    }

    /// Waits this long, or until it is stopped.
    pub fn wait(&self, long: Duration) {
        let held = self.0.waiting.lock().unwrap_or_else(|e| e.into_inner());
        _ = self.0.bell.wait_timeout_while(held, long, |()| !self.stopped());
    }
}

/// Where the address leads: its host, its port and whether by TLS. Only
/// to Todoist, or to a test's stand-in on this computer.
fn place(address: &str, server: &str) -> Option<(String, u16, bool)> {
    let uri: Uri = address.parse().ok()?;
    let (host, safe) = (uri.host()?.to_ascii_lowercase(), uri.scheme_str() == Some("wss"));
    let theirs = safe && (host == "todoist.com" || host.ends_with(".todoist.com"));
    let test = server != TODOIST && uri.scheme_str() == Some("ws") && host == "127.0.0.1";
    if server == TODOIST && !theirs || server != TODOIST && !test {
        return None;
    }
    Some((host, uri.port_u16().unwrap_or(if safe { 443 } else { 80 }), safe))
}

trait Line: Read + Write {}
impl<T: Read + Write> Line for T {}

/// Listens until the line ends or `stop` does, and says each message to
/// `heard`. Nothing is sent but the answers the protocol asks for.
pub fn listen(address: &str, server: &str, stop: &Stop, heard: &mut dyn FnMut(&[u8])) -> Result<(), Fault> {
    // (Never the error's own words: they can have the address in them.)
    let lost = |what: &str| Fault::Unreachable(format!("the push address: {what}"));
    let (host, port, safe) = place(address, server).ok_or_else(|| lost("it isn't Todoist's"))?;
    let at = (host.as_str(), port).to_socket_addrs().ok().and_then(|mut a| a.next()).ok_or_else(|| lost("its name isn't known"))?;
    let line = TcpStream::connect_timeout(&at, PATIENCE).map_err(|e| lost(&e.kind().to_string()))?;
    let timed = |t: Option<Duration>| line.set_read_timeout(t).and_then(|()| line.set_write_timeout(Some(PATIENCE)));
    timed(Some(PATIENCE)).map_err(|e| lost(&e.kind().to_string()))?;
    let copy = || line.try_clone().map_err(|e| lost(&e.kind().to_string()));
    *stop.0.line.lock().unwrap() = Some(copy()?);
    if stop.stopped() {
        return Ok(());
    }
    let through: Box<dyn Line> = if safe {
        olo_pqc::tls::install_default();
        use rustls_platform_verifier::ConfigVerifierExt as _;
        let config = rustls::ClientConfig::with_platform_verifier().map_err(|_| lost("no certificates"))?;
        let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|_| lost("its name can't be checked"))?;
        let tls = rustls::ClientConnection::new(Arc::new(config), name).map_err(|_| lost("TLS"))?;
        Box::new(rustls::StreamOwned::new(tls, copy()?))
    } else {
        Box::new(copy()?)
    };
    let mut request = tungstenite::client::IntoClientRequest::into_client_request(address).map_err(|_| lost("it can't be asked"))?;
    request.headers_mut().insert("User-Agent", tungstenite::http::HeaderValue::from_static(concat!("Tickbox/", env!("CARGO_PKG_VERSION"))));
    let (mut ws, _) = tungstenite::client::client(request, through).map_err(|e| {
        lost(&match e {
            tungstenite::HandshakeError::Failure(tungstenite::Error::Http(a)) => format!("it answered {}", a.status().as_u16()),
            _ => "it didn't answer as one".into(),
        })
    })?;
    // (From here it waits for as long as it takes: nothing is polled.)
    timed(None).map_err(|e| lost(&e.kind().to_string()))?;
    loop {
        match ws.read() {
            Ok(Message::Text(t)) => heard(t.as_bytes()),
            Ok(Message::Binary(b)) => heard(&b),
            Ok(Message::Close(_)) | Err(tungstenite::Error::ConnectionClosed) => return Ok(()),
            // (The answer to a ping goes with this.)
            Ok(_) => _ = ws.flush(),
            Err(_) if stop.stopped() => return Ok(()),
            Err(_) => return Err(lost("the line went")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_leads_to_todoist_only() {
        let real = |a: &str| place(a, TODOIST);
        assert_eq!(real("wss://ws.todoist.com/ws?token=x"), Some(("ws.todoist.com".into(), 443, true)));
        for a in ["ws://ws.todoist.com/ws", "wss://todoist.com.example.org/", "wss://nottodoist.com/", "wss://127.0.0.1/", "ws://127.0.0.1:9/", "https://todoist.com/", "nonsense"] {
            assert_eq!(real(a), None, "{a}");
        }
        assert_eq!(place("ws://127.0.0.1:9/x", "http://127.0.0.1:8"), Some(("127.0.0.1".into(), 9, false)));
        assert_eq!(place("wss://ws.todoist.com/", "http://127.0.0.1:8"), None);
    }

    /// What is said is heard, a ping is answered, nothing else is sent,
    /// and Stop ends it.
    #[test]
    fn a_message_is_heard_and_stop_ends_it() {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = door.local_addr().unwrap().port();
        let there = std::thread::spawn(move || {
            let (s, _) = door.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            ws.send(Message::Ping("hi".into())).unwrap();
            assert_eq!(ws.read().unwrap(), Message::Pong("hi".into()));
            ws.send(Message::text(r#"{"type":"sync_needed"}"#)).unwrap();
            // (Then nothing comes until the other side goes.)
            ws.read().unwrap_err();
        });
        let stop = Stop::default();
        let (to, heard) = std::sync::mpsc::channel();
        let mine = stop.clone();
        let ear = std::thread::spawn(move || listen(&format!("ws://127.0.0.1:{port}/?token=s3cret"), "http://127.0.0.1:1", &mine, &mut |m| to.send(m.to_vec()).unwrap()));
        assert_eq!(heard.recv_timeout(Duration::from_secs(20)).unwrap(), br#"{"type":"sync_needed"}"#);
        stop.stop();
        ear.join().unwrap().unwrap();
        there.join().unwrap();
        // (What goes wrong doesn't say the address.)
        let e = listen(&format!("ws://127.0.0.1:{port}/?token=s3cret"), "http://127.0.0.1:1", &Stop::default(), &mut |_| {}).unwrap_err();
        assert!(!format!("{e:?} {e}").contains("s3cret"));
    }
}
