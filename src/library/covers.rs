use gtk::{gdk, glib, prelude::*};
use lofty::picture::PictureType;
use lofty::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use crate::util;

type Key = (String, bool);
type Callback = Box<dyn FnOnce(Option<gdk::Texture>)>;

enum Msg {
    Thumb(Key, Option<gdk::Texture>),
    Full(u64, Option<gdk::Texture>),
}

pub struct CoverCache {
    map: RefCell<HashMap<Key, gdk::Texture>>,
    order: RefCell<VecDeque<Key>>,
    pending: RefCell<HashMap<Key, Vec<Callback>>>,
    full: RefCell<HashMap<u64, Callback>>,
    next_req: Cell<u64>,
    tx: async_channel::Sender<Msg>,
    pool: rayon::ThreadPool,
}

const CAP_SMALL: usize = 2400;
const CAP_LARGE: usize = 360;

impl CoverCache {
    pub fn new() -> Rc<Self> {
        let (tx, rx) = async_channel::unbounded::<Msg>();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(3)
            .thread_name(|i| format!("umusic-covers-{i}"))
            .build()
            .expect("cover thread pool");
        let cache = Rc::new(Self {
            map: RefCell::default(),
            order: RefCell::default(),
            pending: RefCell::default(),
            full: RefCell::default(),
            next_req: Cell::new(1),
            tx,
            pool,
        });
        let weak = Rc::downgrade(&cache);
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                let Some(c) = weak.upgrade() else { break };
                c.deliver(msg);
            }
        });
        cache
    }

    fn deliver(&self, msg: Msg) {
        match msg {
            Msg::Thumb(key, tex) => {
                if let Some(t) = &tex {
                    self.insert(key.clone(), t.clone());
                }
                let cbs = self.pending.borrow_mut().remove(&key).unwrap_or_default();
                for cb in cbs {
                    cb(tex.clone());
                }
            }
            Msg::Full(id, tex) => {
                let cb = self.full.borrow_mut().remove(&id);
                if let Some(cb) = cb {
                    cb(tex);
                }
            }
        }
    }

    fn insert(&self, key: Key, tex: gdk::Texture) {
        let mut map = self.map.borrow_mut();
        let mut order = self.order.borrow_mut();
        if map.insert(key.clone(), tex).is_none() {
            order.push_back(key);
        }
        let large = order.iter().filter(|k| k.1).count();
        let small = order.len() - large;
        if large > CAP_LARGE || small > CAP_SMALL {
            let want_large = large > CAP_LARGE;
            if let Some(pos) = order.iter().position(|k| k.1 == want_large)
                && let Some(old) = order.remove(pos)
            {
                map.remove(&old);
            }
        }
    }

    pub fn cached(&self, key: &str, large: bool) -> Option<gdk::Texture> {
        self.map.borrow().get(&(key.to_string(), large)).cloned()
    }

    pub fn get(&self, key: &str, large: bool, cb: impl FnOnce(Option<gdk::Texture>) + 'static) {
        if key.is_empty() {
            cb(None);
            return;
        }
        let k = (key.to_string(), large);
        if let Some(t) = self.map.borrow().get(&k) {
            cb(Some(t.clone()));
            return;
        }
        let mut pending = self.pending.borrow_mut();
        if let Some(list) = pending.get_mut(&k) {
            list.push(Box::new(cb));
            return;
        }
        pending.insert(k.clone(), vec![Box::new(cb)]);
        let tx = self.tx.clone();
        self.pool.spawn(move || {
            let path = util::cover_path(&k.0, k.1);
            let tex = gdk::Texture::from_filename(&path).ok();
            let _ = tx.send_blocking(Msg::Thumb(k, tex));
        });
    }

    pub fn full(&self, path: &str, fallback: &str, cb: impl FnOnce(Option<gdk::Texture>) + 'static) {
        let id = self.next_req.get();
        self.next_req.set(id + 1);
        self.full.borrow_mut().insert(id, Box::new(cb));
        let tx = self.tx.clone();
        let path = path.to_string();
        let fallback = fallback.to_string();
        self.pool.spawn(move || {
            let tex = embedded(&path).or_else(|| {
                if fallback.is_empty() {
                    None
                } else {
                    gdk::Texture::from_filename(util::cover_path(&fallback, true)).ok()
                }
            });
            let _ = tx.send_blocking(Msg::Full(id, tex));
        });
    }

    pub fn blurred(&self, key: &str, cb: impl FnOnce(Option<gdk::Texture>) + 'static) {
        let id = self.next_req.get();
        self.next_req.set(id + 1);
        self.full.borrow_mut().insert(id, Box::new(cb));
        let tx = self.tx.clone();
        let key = key.to_string();
        self.pool.spawn(move || {
            let tex = blur_texture(&key);
            let _ = tx.send_blocking(Msg::Full(id, tex));
        });
    }

    pub fn clear(&self) {
        self.map.borrow_mut().clear();
        self.order.borrow_mut().clear();
    }
}

fn blur_texture(key: &str) -> Option<gdk::Texture> {
    if key.is_empty() {
        return None;
    }
    let img = image::open(util::cover_path(key, false)).ok()?;
    let small = img
        .resize_exact(36, 36, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let blurred = image::imageops::blur(&small, 3.2);
    let (w, h) = blurred.dimensions();
    let bytes = glib::Bytes::from_owned(blurred.into_raw());
    Some(
        gdk::MemoryTexture::new(
            w as i32,
            h as i32,
            gdk::MemoryFormat::R8g8b8a8,
            &bytes,
            (w * 4) as usize,
        )
        .upcast(),
    )
}

fn embedded(path: &str) -> Option<gdk::Texture> {
    let tf = lofty::read_from_path(path).ok()?;
    let tag = tf.primary_tag().or_else(|| tf.first_tag())?;
    let pic = tag
        .get_picture_type(PictureType::CoverFront)
        .or_else(|| tag.pictures().first())?;
    let img = image::load_from_memory(pic.data()).ok()?;
    let img = if img.width() > 900 || img.height() > 900 {
        img.resize(900, 900, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let bytes = glib::Bytes::from_owned(rgba.into_raw());
    Some(
        gdk::MemoryTexture::new(
            w as i32,
            h as i32,
            gdk::MemoryFormat::R8g8b8a8,
            &bytes,
            (w * 4) as usize,
        )
        .upcast(),
    )
}
