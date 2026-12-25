//! People's pictures. One is fetched the first time a row wants to show
//! it, from the address Todoist's own apps take it from, and kept beside
//! the copy, so signing out removes it. Until it is here, and for people
//! without one, their first letter stands in its place.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

use olo_kit::{Bounds, Painter, Pixels, RenderImage};
use olo_sync::Mutex;
use tickbox_core::{World, web};

use crate::hub::hub;

enum Face {
    Asked,
    Here(PathBuf),
    /// There is none, or it didn't come. It is asked for again when the
    /// app starts again.
    None,
}

#[derive(Default)]
struct Faces {
    /// Whose picture is which. Two people of one name have none: a wrong
    /// face is worse than a letter.
    of: HashMap<String, Option<String>>,
    all: HashMap<String, Face>,
    to: Option<mpsc::Sender<(String, PathBuf)>>,
}

static FACES: Mutex<Option<Faces>> = Mutex::new(None);
static TURN: AtomicU64 = AtomicU64::new(0);

/// It changes when a picture came: a part of every row's key that shows
/// somebody.
pub fn turn() -> u64 {
    TURN.load(Ordering::Relaxed)
}

/// Who there is, from the copy.
pub fn know(w: &World) {
    let mut of: HashMap<String, Option<String>> = HashMap::new();
    let me = [(w.user.name.clone(), w.user.image.clone(), w.user.id.clone())];
    let others = w.people.values().filter(|p| p.id != w.user.id).map(|p| (p.name.clone(), p.image.clone(), p.id.clone()));
    for (name, image, _) in others.chain(me) {
        of.entry(name).and_modify(|i| *i = None).or_insert(image);
    }
    FACES.lock().unwrap().get_or_insert_default().of = of;
}

/// The picture's file, once it is here. Asked for the first time, it is
/// sent for.
fn file(name: &str) -> Option<PathBuf> {
    let mut all = FACES.lock().unwrap();
    let faces = all.as_mut()?;
    let image = faces.of.get(name)?.clone()?;
    match faces.all.get(&image) {
        Some(Face::Here(p)) => return Some(p.clone()),
        Some(_) => return None,
        None => {}
    }
    let folder = hub().account()?.folder().join("people");
    let to = faces.to.get_or_insert_with(|| {
        let (to, asked) = mpsc::channel();
        std::thread::Builder::new().name("pictures".into()).spawn(move || fetch(asked)).map_or_else(|_| mpsc::channel().0, |_| to)
    });
    let sent = to.send((image.clone(), folder)).is_ok();
    faces.all.insert(image, if sent { Face::Asked } else { Face::None });
    None
}

fn fetch(asked: mpsc::Receiver<(String, PathBuf)>) {
    for (image, folder) in asked {
        let file = folder.join(format!("{image}.jpg"));
        let here = file.is_file()
            || match web::face(&image) {
                Ok(bytes) => keep(&folder, &file, &bytes),
                Err(e) => {
                    tracing::info!("a person's picture didn't come: {e:?}");
                    false
                }
            };
        if let Some(f) = FACES.lock().unwrap().as_mut() {
            f.all.insert(image, if here { Face::Here(file) } else { Face::None });
        }
        if here {
            TURN.fetch_add(1, Ordering::Relaxed);
            hub().faces();
        }
    }
}

fn keep(folder: &Path, file: &Path, bytes: &[u8]) -> bool {
    // (Nothing is made for an account that was signed out meanwhile.)
    if !folder.parent().is_some_and(Path::is_dir) || olo_kit::pictures::decode_only(bytes, 16 << 20).is_none() {
        return false;
    }
    std::fs::create_dir_all(folder).and_then(|()| olo_xdg::replace_file(file, bytes)).inspect_err(|e| tracing::warn!("keeping a picture: {e}")).is_ok()
}

/// The person's picture as big as `b`, if it is here.
pub fn picture(g: &mut Painter, name: &str, b: Bounds<Pixels>) -> Option<Arc<RenderImage>> {
    let file = file(name)?;
    let side = (f32::from(b.size.width) * g.scale_factor()).round().max(1.0) as u32;
    olo_kit::pictures::fitted(g, &file, (side, side))
}
