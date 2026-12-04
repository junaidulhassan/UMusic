use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use crate::config::Settings;
use crate::db;
use crate::library::covers::CoverCache;
use crate::library::scanner::{self, ScanCmd, ScannerHandle};
use crate::library::{Library, Playlist, Track};
use crate::player::{Player, PlayerEvent};

#[derive(Clone, Debug)]
pub enum Event {
    LibraryChanged,
    FavoriteChanged,
    PlaylistsChanged,
    ScanProgress(String, f64),
    ScanFinished,
    Player(PlayerEvent),
    SettingsChanged,
}

#[derive(Clone, Debug)]
pub enum Nav {
    Page(&'static str),
    Album(String),
    Artist(String),
    Genre(String),
    Folder(String),
    Playlist(i64),
    NowPlaying(bool),
}

type Sub = Rc<dyn Fn(&Event) -> bool>;
type NavFn = Rc<dyn Fn(Nav)>;

pub struct Ctx {
    pub app: adw::Application,
    pub window: RefCell<Option<adw::ApplicationWindow>>,
    pub settings: RefCell<Settings>,
    pub conn: RefCell<rusqlite::Connection>,
    pub library: Rc<Library>,
    pub player: Rc<Player>,
    pub covers: Rc<CoverCache>,
    pub scanner: ScannerHandle,
    pub toasts: RefCell<Option<adw::ToastOverlay>>,
    pub scanning: Cell<bool>,
    pub scan_text: RefCell<String>,
    pub nav: RefCell<Option<NavFn>>,
    subs: RefCell<Vec<Sub>>,
    save_pending: Cell<bool>,
}

impl Ctx {
    pub fn new(app: &adw::Application, events: async_channel::Sender<scanner::ScanEvent>) -> Rc<Self> {
        let settings = Settings::load();
        let conn = db::open().unwrap_or_else(|_| {
            rusqlite::Connection::open_in_memory().expect("sqlite")
        });
        let library = Library::new(settings.min_duration as f64);
        if let Ok(lists) = db::load_playlists(&conn) {
            *library.playlists.borrow_mut() = lists
                .into_iter()
                .map(|p| Playlist {
                    id: p.id,
                    name: p.name,
                    tracks: p.tracks,
                })
                .collect();
        }
        let player = Player::new(library.clone(), &settings);
        let scanner = scanner::spawn(settings.roots.clone(), settings.excluded.clone(), events);
        let ctx = Rc::new(Self {
            app: app.clone(),
            window: RefCell::new(None),
            settings: RefCell::new(settings),
            conn: RefCell::new(conn),
            library,
            player,
            covers: CoverCache::new(),
            scanner,
            toasts: RefCell::new(None),
            scanning: Cell::new(false),
            scan_text: RefCell::new(String::new()),
            nav: RefCell::new(None),
            subs: RefCell::new(Vec::new()),
            save_pending: Cell::new(false),
        });
        let weak = Rc::downgrade(&ctx);
        ctx.player.subscribe(move |e| {
            if let Some(c) = weak.upgrade() {
                if let PlayerEvent::Played(id) = e {
                    c.record_play(*id);
                }
                c.emit(Event::Player(e.clone()));
            }
        });
        let weak = Rc::downgrade(&ctx);
        ctx.library.connect_changed(move || {
            if let Some(c) = weak.upgrade() {
                c.emit(Event::LibraryChanged);
            }
        });
        ctx
    }

    pub fn subscribe(&self, f: impl Fn(&Event) -> bool + 'static) {
        self.subs.borrow_mut().push(Rc::new(f));
    }

    pub fn emit(&self, e: Event) {
        let subs: Vec<Sub> = self.subs.borrow().clone();
        let mut dead = Vec::new();
        for (i, s) in subs.iter().enumerate() {
            if !s(&e) {
                dead.push(i);
            }
        }
        if !dead.is_empty() {
            let mut list = self.subs.borrow_mut();
            for i in dead.into_iter().rev() {
                if i < list.len() && Rc::ptr_eq(&list[i], &subs[i]) {
                    list.remove(i);
                }
            }
        }
    }

    pub fn window(&self) -> Option<adw::ApplicationWindow> {
        self.window.borrow().clone()
    }

    pub fn toast(&self, text: &str) {
        if let Some(t) = self.toasts.borrow().as_ref() {
            let toast = adw::Toast::new(text);
            toast.set_timeout(3);
            t.add_toast(toast);
        }
    }

    pub fn navigate(&self, nav: Nav) {
        let f = self.nav.borrow().clone();
        if let Some(f) = f {
            f(nav);
        }
    }

    pub fn save_settings_soon(self: &Rc<Self>) {
        if self.save_pending.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(600), move || {
            if let Some(c) = weak.upgrade() {
                c.save_pending.set(false);
                c.save_state();
            }
        });
    }

    pub fn save_state(&self) {
        let mut s = self.settings.borrow_mut();
        s.volume = self.player.volume();
        s.muted = self.player.muted();
        s.shuffle = self.player.shuffle();
        s.repeat = self.player.repeat();
        s.effects = self.player.effects();
        {
            let q = self.player.queue.borrow();
            s.queue = q.items.iter().copied().filter(|id| *id > 0).collect();
            s.queue_index = q.index;
        }
        s.position = self.player.position().unwrap_or(0.0);
        s.save();
    }

    pub fn update_settings(self: &Rc<Self>, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings.borrow_mut());
        self.settings.borrow().save();
        self.emit(Event::SettingsChanged);
    }

    pub fn configure_scanner(&self) {
        let s = self.settings.borrow();
        self.scanner.send(ScanCmd::Configure {
            roots: s.roots.clone(),
            excluded: s.excluded.clone(),
        });
    }

    pub fn rescan(&self, force: bool) {
        self.configure_scanner();
        self.scanner.send(ScanCmd::Scan { force });
    }

    pub fn play_tracks(&self, tracks: &[Rc<Track>], start: Option<usize>) {
        let ids: Vec<i64> = tracks.iter().map(|t| t.id).collect();
        self.player.play_ids(ids, start);
    }

    pub fn shuffle_tracks(&self, tracks: &[Rc<Track>]) {
        if !self.player.shuffle() {
            self.player.set_shuffle(true);
        }
        self.play_tracks(tracks, None);
    }

    pub fn toggle_favorite(&self, id: i64) {
        let Some(t) = self.library.track(id) else { return };
        let fav = !t.favorite.get();
        t.favorite.set(fav);
        if id > 0 {
            db::set_favorite(&self.conn.borrow(), id, fav);
        }
        self.emit(Event::FavoriteChanged);
    }

    pub fn record_play(&self, id: i64) {
        let Some(t) = self.library.track(id) else { return };
        let now = crate::util::now();
        t.play_count.set(t.play_count.get() + 1);
        t.last_played.set(now);
        if id > 0 {
            db::record_play(&self.conn.borrow(), id, now);
        }
    }

    pub fn create_playlist(&self, name: &str, tracks: &[i64]) -> Option<i64> {
        let rec = db::create_playlist(&self.conn.borrow(), name)?;
        let id = rec.id;
        self.library.playlists.borrow_mut().push(Playlist {
            id,
            name: rec.name,
            tracks: Vec::new(),
        });
        if !tracks.is_empty() {
            self.add_to_playlist(id, tracks);
        } else {
            self.emit(Event::PlaylistsChanged);
        }
        Some(id)
    }

    fn store_playlist(&self, id: i64) {
        if let Some(p) = self.library.playlist(id) {
            let ids: Vec<i64> = p.tracks.iter().copied().filter(|t| *t > 0).collect();
            db::set_playlist_tracks(&mut self.conn.borrow_mut(), id, &ids);
        }
        self.emit(Event::PlaylistsChanged);
    }

    pub fn add_to_playlist(&self, id: i64, tracks: &[i64]) {
        let name = {
            let mut lists = self.library.playlists.borrow_mut();
            let Some(p) = lists.iter_mut().find(|p| p.id == id) else { return };
            p.tracks.extend(tracks.iter().copied().filter(|t| *t > 0));
            p.name.clone()
        };
        self.store_playlist(id);
        self.toast(&format!(
            "Added {} to “{}”",
            crate::util::plural(tracks.len(), "song", "songs"),
            name
        ));
    }

    pub fn remove_from_playlist(&self, id: i64, pos: usize) {
        {
            let mut lists = self.library.playlists.borrow_mut();
            let Some(p) = lists.iter_mut().find(|p| p.id == id) else { return };
            if pos < p.tracks.len() {
                p.tracks.remove(pos);
            }
        }
        self.store_playlist(id);
    }

    pub fn move_in_playlist(&self, id: i64, from: usize, to: usize) {
        {
            let mut lists = self.library.playlists.borrow_mut();
            let Some(p) = lists.iter_mut().find(|p| p.id == id) else { return };
            if from >= p.tracks.len() || to >= p.tracks.len() {
                return;
            }
            let t = p.tracks.remove(from);
            p.tracks.insert(to, t);
        }
        self.store_playlist(id);
    }

    pub fn rename_playlist(&self, id: i64, name: &str) {
        if let Some(p) = self
            .library
            .playlists
            .borrow_mut()
            .iter_mut()
            .find(|p| p.id == id)
        {
            p.name = name.to_string();
        }
        db::rename_playlist(&self.conn.borrow(), id, name);
        self.emit(Event::PlaylistsChanged);
    }

    pub fn delete_playlist(&self, id: i64) {
        self.library.playlists.borrow_mut().retain(|p| p.id != id);
        db::delete_playlist(&self.conn.borrow(), id);
        self.emit(Event::PlaylistsChanged);
    }

    fn drop_tracks(&self, ids: &[i64]) {
        for id in ids {
            self.player.forget_track(*id);
        }
        for p in self.library.playlists.borrow_mut().iter_mut() {
            p.tracks.retain(|t| !ids.contains(t));
        }
        self.library.remove(ids);
        self.emit(Event::PlaylistsChanged);
    }

    pub fn remove_from_library(&self, ids: &[i64]) {
        let real: Vec<i64> = ids.iter().copied().filter(|i| *i > 0).collect();
        db::hide_tracks(&self.conn.borrow(), &real);
        self.drop_tracks(ids);
        self.toast(&format!(
            "Removed {} from your library",
            crate::util::plural(ids.len(), "song", "songs")
        ));
    }

    pub fn trash_tracks(self: &Rc<Self>, tracks: Vec<Rc<Track>>) {
        let mut done = Vec::new();
        let mut failed = 0;
        for t in &tracks {
            let file = gio::File::for_path(PathBuf::from(&t.path));
            if file.trash(None::<&gio::Cancellable>).is_ok() {
                if t.id > 0 {
                    db::delete_track(&self.conn.borrow(), t.id);
                }
                done.push(t.id);
            } else {
                failed += 1;
            }
        }
        if !done.is_empty() {
            self.drop_tracks(&done);
            self.toast(&format!(
                "Moved {} to the Trash",
                crate::util::plural(done.len(), "song", "songs")
            ));
        }
        if failed > 0 {
            self.toast(&format!(
                "Couldn't move {} to the Trash",
                crate::util::plural(failed, "file", "files")
            ));
        }
    }

    pub fn open_folder(&self, track: &Track) {
        let file = gio::File::for_path(&track.path);
        let launcher = gtk::FileLauncher::new(Some(&file));
        let win = self.window();
        launcher.open_containing_folder(win.as_ref(), None::<&gio::Cancellable>, |_| {});
    }
}
