use gtk::glib;
use lofty::picture::PictureType;
use lofty::prelude::*;
use notify::event::{AccessKind, AccessMode, ModifyKind};
use notify::{EventKind, RecursiveMode, Watcher};
use rayon::prelude::*;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::db::{self, TrackMeta, TrackRecord};
use crate::library::drives;
use crate::util;

pub enum ScanCmd {
    Configure {
        roots: Vec<PathBuf>,
        excluded: Vec<PathBuf>,
    },
    Load,
    Scan {
        force: bool,
    },
    Paths(Vec<PathBuf>),
}

pub enum ScanEvent {
    Loaded {
        tracks: Vec<TrackRecord>,
        covers: Vec<(String, String)>,
    },
    Progress {
        text: String,
        fraction: f64,
    },
    Upserted(Vec<TrackRecord>),
    Removed(Vec<i64>),
    Covers(Vec<(String, String)>),
    Finished {
        added: usize,
        removed: usize,
    },
}

#[derive(Clone)]
pub struct ScannerHandle {
    tx: mpsc::Sender<ScanCmd>,
}

impl ScannerHandle {
    pub fn send(&self, cmd: ScanCmd) {
        let _ = self.tx.send(cmd);
    }
}

pub fn spawn(
    roots: Vec<PathBuf>,
    excluded: Vec<PathBuf>,
    events: async_channel::Sender<ScanEvent>,
) -> ScannerHandle {
    let (tx, rx) = mpsc::channel();
    let cmd_tx = tx.clone();
    let _ = std::thread::Builder::new()
        .name("umusic-scanner".into())
        .spawn(move || {
            let mut worker = Worker {
                conn: None,
                roots,
                excluded,
                events,
                cmd_tx,
                watcher: None,
                known: Arc::new(Mutex::new(HashSet::new())),
            };
            worker.run(rx);
        });
    ScannerHandle { tx }
}

const SKIP_NAMES: &[&str] = &[
    "node_modules",
    "__pycache__",
    "site-packages",
    "$recycle.bin",
    "system volume information",
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "appdata",
    "steamapps",
    "lost+found",
    "snap",
    "target",
    "venv",
    "proc",
];

const ROOT_SKIP: &[&str] = &[
    "usr", "bin", "sbin", "lib", "lib32", "lib64", "libx32", "etc", "var", "boot", "opt", "snap",
    "srv", "root", "tmp", "proc", "sys", "dev", "run", "cdrom", "efi",
];

const COVER_NAMES: &[&str] = &["cover", "folder", "front", "album", "albumart", "artwork", "art"];

struct WalkFilter {
    root: PathBuf,
    mounts: HashSet<PathBuf>,
    excluded: Vec<PathBuf>,
}

impl WalkFilter {
    fn skip_dir(&self, p: &Path) -> bool {
        if p != self.root && self.mounts.contains(p) {
            return true;
        }
        if self.excluded.iter().any(|x| p.starts_with(x)) {
            return true;
        }
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if name.starts_with('.') || SKIP_NAMES.contains(&name.as_str()) {
            return true;
        }
        if self.root == Path::new("/")
            && p.parent() == Some(Path::new("/"))
            && ROOT_SKIP.contains(&name.as_str())
        {
            return true;
        }
        false
    }
}

fn mtime_of(md: &std::fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

type Found = HashMap<String, (i64, i64)>;

fn walk(root: &Path, mounts: &HashSet<PathBuf>, excluded: &[PathBuf], counter: &AtomicUsize, progress: &dyn Fn(usize)) -> Found {
    let filter = Arc::new(WalkFilter {
        root: root.to_path_buf(),
        mounts: mounts.clone(),
        excluded: excluded.to_vec(),
    });
    let f = filter.clone();
    let walker = jwalk::WalkDir::new(root)
        .skip_hidden(true)
        .follow_links(false)
        .process_read_dir(move |_, _, _, children| {
            children.retain(|res| {
                res.as_ref()
                    .map(|e| {
                        if e.file_type.is_dir() {
                            !f.skip_dir(&e.path())
                        } else {
                            e.file_type.is_file() && util::is_audio(&e.path())
                        }
                    })
                    .unwrap_or(false)
            });
        });
    let mut out = Found::new();
    for entry in walker.into_iter().flatten() {
        if !entry.file_type.is_file() {
            continue;
        }
        let path = entry.path();
        if let Ok(md) = entry.metadata() {
            out.insert(
                path.to_string_lossy().into_owned(),
                (mtime_of(&md), md.len() as i64),
            );
            let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_multiple_of(250) {
                progress(n);
            }
        }
    }
    out
}

pub struct ReadCtx {
    known: Arc<Mutex<HashSet<String>>>,
    busy: Mutex<HashSet<String>>,
    folder_art: Mutex<HashMap<String, Option<PathBuf>>>,
    new_covers: Mutex<Vec<(String, String)>>,
}

impl ReadCtx {
    fn has(&self, key: &str) -> bool {
        self.known.lock().map(|k| k.contains(key)).unwrap_or(false)
    }

    fn claim(&self, key: &str) -> bool {
        if self.has(key) {
            return false;
        }
        self.busy
            .lock()
            .map(|mut b| b.insert(key.to_string()))
            .unwrap_or(false)
    }

    fn finish(&self, key: &str, color: Option<String>) {
        if let Ok(mut b) = self.busy.lock() {
            b.remove(key);
        }
        if let Some(c) = color {
            if let Ok(mut k) = self.known.lock() {
                k.insert(key.to_string());
            }
            if let Ok(mut n) = self.new_covers.lock() {
                n.push((key.to_string(), c));
            }
        }
    }

    fn folder_image(&self, dir: &str) -> Option<PathBuf> {
        if let Some(v) = self.folder_art.lock().ok()?.get(dir) {
            return v.clone();
        }
        let mut images = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                let ext = p
                    .extension()
                    .map(|x| x.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                    images.push(p);
                }
            }
        }
        let pick = images
            .iter()
            .find(|p| {
                let stem = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                COVER_NAMES.iter().any(|n| stem == *n || stem.starts_with(&format!("{n} ")))
            })
            .cloned()
            .or_else(|| if images.len() == 1 { images.pop() } else { None });
        if let Ok(mut m) = self.folder_art.lock() {
            m.insert(dir.to_string(), pick.clone());
        }
        pick
    }
}

fn clean(s: Option<std::borrow::Cow<'_, str>>) -> String {
    s.map(|v| v.trim().trim_matches('\0').to_string())
        .unwrap_or_default()
}

fn title_case(s: &str) -> String {
    if s.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_uppercase()) && s.len() <= 4 {
        return s.to_string();
    }
    s.split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn normalize_genre(raw: &str) -> String {
    let first = raw
        .split([';', '/', ',', '\0', '|'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("");
    let mut s = first;
    if s.starts_with('(')
        && let Some(end) = s.find(')')
        && s[1..end].chars().all(|c| c.is_ascii_digit())
    {
        s = s[end + 1..].trim();
    }
    if s.is_empty() || s.chars().all(|c| c.is_ascii_digit()) {
        return String::new();
    }
    title_case(s)
}

fn guess_from_name(stem: &str) -> (String, String) {
    let cleaned = stem.replace('_', " ");
    let cleaned = cleaned.trim();
    if let Some((a, t)) = cleaned.split_once(" - ") {
        let a = a.trim();
        let t = t.trim();
        if !a.is_empty() && !t.is_empty() && a.len() < 60 {
            return (t.to_string(), a.to_string());
        }
    }
    (cleaned.to_string(), String::new())
}

fn save_jpeg(img: &image::DynamicImage, path: &Path) -> Option<()> {
    let tmp = path.with_extension("tmp");
    let file = std::fs::File::create(&tmp).ok()?;
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(BufWriter::new(file), 88);
    enc.encode_image(&img.to_rgb8()).ok()?;
    drop(enc);
    std::fs::rename(&tmp, path).ok()
}

fn dominant_color(img: &image::RgbImage) -> String {
    let (mut r, mut g, mut b, mut w) = (0f64, 0f64, 0f64, 0f64);
    for p in img.pixels() {
        let (pr, pg, pb) = (p[0] as f64 / 255.0, p[1] as f64 / 255.0, p[2] as f64 / 255.0);
        let max = pr.max(pg).max(pb);
        let min = pr.min(pg).min(pb);
        let l = (max + min) / 2.0;
        let sat = if max == min {
            0.0
        } else {
            (max - min) / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6)
        };
        let weight = sat * sat * (1.0 - (l - 0.5).abs() * 1.6).max(0.05) + 0.02;
        r += pr * weight;
        g += pg * weight;
        b += pb * weight;
        w += weight;
    }
    if w <= 0.0 {
        return "#6b5bd6".into();
    }
    format!(
        "#{:02x}{:02x}{:02x}",
        ((r / w) * 255.0).round() as u8,
        ((g / w) * 255.0).round() as u8,
        ((b / w) * 255.0).round() as u8
    )
}

fn make_cover(key: &str, data: &[u8]) -> Option<String> {
    let img = image::load_from_memory(data).ok()?;
    let large = img.resize_to_fill(320, 320, image::imageops::FilterType::CatmullRom);
    save_jpeg(&large, &util::cover_path(key, true))?;
    let small = large.resize_to_fill(96, 96, image::imageops::FilterType::Triangle);
    save_jpeg(&small, &util::cover_path(key, false))?;
    Some(dominant_color(&small.to_rgb8()))
}

fn pick_picture(tag: &lofty::tag::Tag) -> Option<Vec<u8>> {
    tag.get_picture_type(PictureType::CoverFront)
        .or_else(|| tag.pictures().first())
        .map(|p| p.data().to_vec())
}

thread_local! {
    static DISCOVERER: Option<gst_pbutils::Discoverer> =
        gst_pbutils::Discoverer::new(gst::ClockTime::from_seconds(4)).ok();
}

fn discover(path: &str, m: &mut TrackMeta) {
    DISCOVERER.with(|d| {
        let Some(d) = d else { return };
        let Ok(info) = d.discover_uri(&util::file_uri(path)) else {
            return;
        };
        m.duration = info.duration().map(|t| t.seconds_f64()).unwrap_or(0.0);
        if let Some(tags) = info.tags() {
            if let Some(v) = tags.get::<gst::tags::Title>() {
                m.title = v.get().trim().to_string();
            }
            if let Some(v) = tags.get::<gst::tags::Artist>() {
                m.artist = v.get().trim().to_string();
            }
            if let Some(v) = tags.get::<gst::tags::Album>() {
                m.album = v.get().trim().to_string();
            }
            if let Some(v) = tags.get::<gst::tags::Genre>() {
                m.genre = normalize_genre(v.get());
            }
            if let Some(v) = tags.get::<gst::tags::Bitrate>() {
                m.bitrate = v.get() / 1000;
            }
        }
        if let Some(a) = info.audio_streams().first() {
            m.sample_rate = a.sample_rate();
            m.channels = a.channels();
        }
    });
}

pub fn read_track(path: &str, mtime: i64, size: i64, ctx: Option<&ReadCtx>) -> TrackMeta {
    let p = Path::new(path);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = util::parent_dir(path);
    let mut m = TrackMeta {
        path: path.to_string(),
        format: p
            .extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_default(),
        size,
        mtime,
        ..Default::default()
    };
    let mut picture = None;
    let mut key = String::new();
    match lofty::read_from_path(p) {
        Ok(tf) => {
            let props = tf.properties();
            m.duration = props.duration().as_secs_f64();
            m.bitrate = props.audio_bitrate().or(props.overall_bitrate()).unwrap_or(0);
            m.sample_rate = props.sample_rate().unwrap_or(0);
            m.channels = props.channels().unwrap_or(0) as u32;
            m.bit_depth = props.bit_depth().unwrap_or(0) as u32;
            if let Some(tag) = tf.primary_tag().or_else(|| tf.first_tag()) {
                m.title = clean(tag.title());
                m.artist = clean(tag.artist());
                m.album = clean(tag.album());
                m.album_artist = tag
                    .get_string(ItemKey::AlbumArtist)
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                m.genre = tag.genre().map(|g| normalize_genre(&g)).unwrap_or_default();
                m.year = tag
                    .date()
                    .map(|d| d.year as u32)
                    .or_else(|| {
                        tag.get_string(ItemKey::Year)
                            .and_then(|y| y.get(..4)?.parse().ok())
                    })
                    .unwrap_or(0);
                m.track_no = tag.track().unwrap_or(0);
                m.disc_no = tag.disk().unwrap_or(0);
                key = util::album_key(&m.album_artist, &m.album, &dir);
                if let Some(c) = ctx
                    && c.claim(&key)
                {
                    picture = pick_picture(tag);
                    if picture.is_none() {
                        c.finish(&key, None);
                    }
                }
            }
        }
        Err(_) => discover(path, &mut m),
    }
    if m.title.is_empty() {
        let (title, artist) = guess_from_name(&stem);
        m.title = title;
        if m.artist.is_empty() {
            m.artist = artist;
        }
    }
    if m.artist.is_empty() {
        m.artist = "Unknown Artist".into();
    }
    if m.genre.is_empty() {
        m.genre = "Unknown".into();
    }
    if key.is_empty() {
        key = util::album_key(&m.album_artist, &m.album, &dir);
    }
    if let Some(c) = ctx {
        if let Some(data) = picture {
            let color = make_cover(&key, &data);
            let ok = color.is_some();
            c.finish(&key, color);
            if ok {
                m.cover = key.clone();
            }
        }
        if m.cover.is_empty() {
            if c.has(&key) {
                m.cover = key.clone();
            } else if let Some(img) = c.folder_image(&dir)
                && c.claim(&key)
            {
                let color = std::fs::read(&img).ok().and_then(|d| make_cover(&key, &d));
                let ok = color.is_some();
                c.finish(&key, color);
                if ok {
                    m.cover = key.clone();
                }
            }
        }
    }
    m
}


struct Worker {
    conn: Option<Connection>,
    roots: Vec<PathBuf>,
    excluded: Vec<PathBuf>,
    events: async_channel::Sender<ScanEvent>,
    cmd_tx: mpsc::Sender<ScanCmd>,
    watcher: Option<notify::RecommendedWatcher>,
    known: Arc<Mutex<HashSet<String>>>,
}

impl Worker {
    fn run(&mut self, rx: mpsc::Receiver<ScanCmd>) {
        let mut pending: HashSet<PathBuf> = HashSet::new();
        let mut deadline: Option<Instant> = None;
        loop {
            let res = match deadline {
                Some(d) => rx.recv_timeout(d.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            };
            match res {
                Ok(ScanCmd::Configure { roots, excluded }) => {
                    self.roots = roots;
                    self.excluded = excluded;
                }
                Ok(ScanCmd::Load) => self.load(),
                Ok(ScanCmd::Scan { force }) => self.scan(force),
                Ok(ScanCmd::Paths(paths)) => {
                    pending.extend(paths);
                    deadline = Some(Instant::now() + Duration::from_millis(1500));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    deadline = None;
                    let paths: Vec<PathBuf> = pending.drain().collect();
                    self.process_paths(paths);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn conn(&mut self) -> Option<&mut Connection> {
        if self.conn.is_none() {
            self.conn = db::open().ok();
        }
        self.conn.as_mut()
    }

    fn send(&self, e: ScanEvent) {
        let _ = self.events.send_blocking(e);
    }

    fn progress(&self, text: String, fraction: f64) {
        self.send(ScanEvent::Progress { text, fraction });
    }

    fn refresh_known(&self, covers: &[(String, String)]) {
        if let Ok(mut k) = self.known.lock() {
            for (key, _) in covers {
                if util::cover_path(key, false).exists() {
                    k.insert(key.clone());
                }
            }
        }
    }

    fn load(&mut self) {
        let Some(conn) = self.conn() else {
            self.send(ScanEvent::Loaded {
                tracks: Vec::new(),
                covers: Vec::new(),
            });
            return;
        };
        let tracks = db::load_tracks(conn).unwrap_or_default();
        let covers = db::load_covers(conn).unwrap_or_default();
        let tracks: Vec<TrackRecord> = tracks
            .into_par_iter()
            .filter(|t| Path::new(&t.meta.path).exists())
            .collect();
        self.refresh_known(&covers);
        self.send(ScanEvent::Loaded { tracks, covers });
    }

    fn active_roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = self.roots.iter().filter(|r| r.is_dir()).cloned().collect();
        roots.sort();
        roots.dedup();
        roots
    }

    fn keep_missing(&self, path: &str) -> bool {
        self.roots
            .iter()
            .any(|r| !r.exists() && Path::new(path).starts_with(r))
    }

    fn ctx(&self) -> ReadCtx {
        ReadCtx {
            known: self.known.clone(),
            busy: Mutex::new(HashSet::new()),
            folder_art: Mutex::new(HashMap::new()),
            new_covers: Mutex::new(Vec::new()),
        }
    }

    fn parse_and_store(&mut self, items: Vec<(String, i64, i64)>, report: bool) -> usize {
        let total = items.len();
        if total == 0 {
            return 0;
        }
        let ctx = self.ctx();
        let mut done = 0;
        let mut stored = 0;
        for chunk in items.chunks(96) {
            let metas: Vec<TrackMeta> = chunk
                .par_iter()
                .map(|(p, mtime, size)| read_track(p, *mtime, *size, Some(&ctx)))
                .collect();
            done += chunk.len();
            let covers: Vec<(String, String)> = ctx
                .new_covers
                .lock()
                .map(|mut v| std::mem::take(&mut *v))
                .unwrap_or_default();
            let Some(conn) = self.conn() else { break };
            if !covers.is_empty() {
                let _ = db::save_covers(conn, &covers);
            }
            let recs = db::upsert_tracks(conn, &metas).unwrap_or_default();
            stored += recs.len();
            if !covers.is_empty() {
                self.send(ScanEvent::Covers(covers));
            }
            if !recs.is_empty() {
                self.send(ScanEvent::Upserted(recs));
            }
            if report {
                self.progress(
                    format!(
                        "Reading tags · {} of {}",
                        util::fmt_count(done),
                        util::fmt_count(total)
                    ),
                    done as f64 / total as f64,
                );
            }
        }
        stored
    }

    fn scan(&mut self, force: bool) {
        self.progress("Looking for music…".into(), -1.0);
        let mounts = drives::all_mount_points();
        let roots = self.active_roots();
        let counter = AtomicUsize::new(0);
        let events = self.events.clone();
        let report = move |n: usize| {
            let _ = events.send_blocking(ScanEvent::Progress {
                text: format!("Found {} audio files…", util::fmt_count(n)),
                fraction: -1.0,
            });
        };
        let mut found = Found::new();
        for root in &roots {
            found.extend(walk(root, &mounts, &self.excluded, &counter, &report));
        }
        let Some(conn) = self.conn() else { return };
        let index = db::file_index(conn).unwrap_or_default();
        let mut to_parse: Vec<(String, i64, i64)> = found
            .iter()
            .filter(|(p, (m, s))| {
                force
                    || index
                        .get(*p)
                        .map(|(_, im, is)| im != m || is != s)
                        .unwrap_or(true)
            })
            .map(|(p, (m, s))| (p.clone(), *m, *s))
            .collect();
        to_parse.sort();
        let removed: Vec<i64> = index
            .iter()
            .filter(|(p, _)| !found.contains_key(*p) && !self.keep_missing(p))
            .map(|(_, (id, _, _))| *id)
            .collect();
        let added = self.parse_and_store(to_parse, true);
        if !removed.is_empty()
            && let Some(conn) = self.conn()
        {
            let _ = db::delete_tracks(conn, &removed);
            self.send(ScanEvent::Removed(removed.clone()));
        }
        let dirs: HashSet<String> = found.keys().map(|p| util::parent_dir(p)).collect();
        self.rewatch(&dirs);
        self.send(ScanEvent::Finished {
            added,
            removed: removed.len(),
        });
    }

    fn in_scope(&self, p: &Path) -> bool {
        self.roots.iter().any(|r| p.starts_with(r))
            && !self.excluded.iter().any(|x| p.starts_with(x))
            && !p
                .components()
                .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    }

    fn process_paths(&mut self, paths: Vec<PathBuf>) {
        let mounts = drives::all_mount_points();
        let counter = AtomicUsize::new(0);
        let mut files = Found::new();
        let mut gone: Vec<String> = Vec::new();
        let mut new_dirs = Vec::new();
        for p in paths {
            if !self.in_scope(&p) {
                continue;
            }
            match std::fs::metadata(&p) {
                Ok(md) if md.is_dir() => {
                    files.extend(walk(&p, &mounts, &self.excluded, &counter, &|_| {}));
                    new_dirs.push(p.clone());
                }
                Ok(md) if md.is_file() => {
                    if util::is_audio(&p) {
                        files.insert(p.to_string_lossy().into_owned(), (mtime_of(&md), md.len() as i64));
                    }
                }
                Ok(_) => {}
                Err(_) => gone.push(p.to_string_lossy().into_owned()),
            }
        }
        let Some(conn) = self.conn() else { return };
        let index = db::file_index(conn).unwrap_or_default();
        let to_parse: Vec<(String, i64, i64)> = files
            .iter()
            .filter(|(p, (m, s))| {
                index
                    .get(*p)
                    .map(|(_, im, is)| im != m || is != s)
                    .unwrap_or(true)
            })
            .map(|(p, (m, s))| (p.clone(), *m, *s))
            .collect();
        let removed: Vec<i64> = index
            .iter()
            .filter(|(p, _)| {
                gone.iter().any(|g| {
                    p.as_str() == g || p.starts_with(&format!("{g}/"))
                })
            })
            .map(|(_, (id, _, _))| *id)
            .collect();
        let had_changes = !to_parse.is_empty() || !removed.is_empty();
        let added = self.parse_and_store(to_parse, false);
        if !removed.is_empty()
            && let Some(conn) = self.conn()
        {
            let _ = db::delete_tracks(conn, &removed);
            self.send(ScanEvent::Removed(removed.clone()));
        }
        if let Some(w) = self.watcher.as_mut() {
            for d in new_dirs {
                let _ = w.watch(&d, RecursiveMode::NonRecursive);
            }
            for f in files.keys() {
                let _ = w.watch(Path::new(&util::parent_dir(f)), RecursiveMode::NonRecursive);
            }
        }
        if had_changes {
            self.send(ScanEvent::Finished {
                added,
                removed: removed.len(),
            });
        }
    }

    fn rewatch(&mut self, dirs: &HashSet<String>) {
        self.watcher = None;
        let tx = self.cmd_tx.clone();
        let Ok(mut w) = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(ev) = res else { return };
            let relevant = matches!(
                ev.kind,
                EventKind::Create(_)
                    | EventKind::Remove(_)
                    | EventKind::Modify(ModifyKind::Name(_))
                    | EventKind::Access(AccessKind::Close(AccessMode::Write))
            );
            if relevant && !ev.paths.is_empty() {
                let _ = tx.send(ScanCmd::Paths(ev.paths));
            }
        }) else {
            return;
        };
        let mut watched: HashSet<PathBuf> = HashSet::new();
        for special in [glib::UserDirectory::Music, glib::UserDirectory::Downloads] {
            if let Some(d) = glib::user_special_dir(special)
                && d.is_dir()
                && self.in_scope(&d)
                && w.watch(&d, RecursiveMode::Recursive).is_ok()
            {
                watched.insert(d);
            }
        }
        for d in dirs {
            let p = PathBuf::from(d);
            if watched.iter().any(|w| p.starts_with(w)) {
                continue;
            }
            let _ = w.watch(&p, RecursiveMode::NonRecursive);
        }
        for r in &self.roots {
            if r.is_dir() && !watched.iter().any(|w| r.starts_with(w)) {
                let _ = w.watch(r, RecursiveMode::NonRecursive);
            }
        }
        self.watcher = Some(w);
    }
}
