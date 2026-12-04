pub mod covers;
pub mod drives;
pub mod scanner;

use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use crate::db::TrackRecord;
use crate::util;

pub struct Track {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub year: u32,
    pub track_no: u32,
    pub disc_no: u32,
    pub duration: f64,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub bit_depth: u32,
    pub format: String,
    pub size: i64,
    pub added_at: i64,
    pub cover: String,
    pub album_key: String,
    pub album_display: String,
    pub dir: String,
    pub search: String,
    pub favorite: Cell<bool>,
    pub play_count: Cell<u32>,
    pub last_played: Cell<i64>,
}

impl Track {
    pub fn from_record(r: TrackRecord) -> Self {
        let m = r.meta;
        let dir = util::parent_dir(&m.path);
        let album_key = util::album_key(&m.album_artist, &m.album, &dir);
        let album_display = if m.album.trim().is_empty() {
            std::path::Path::new(&dir)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Unknown Album".to_string())
        } else {
            m.album.clone()
        };
        let search = format!(
            "{} {} {} {} {}",
            m.title, m.artist, album_display, m.album_artist, m.genre
        )
        .to_lowercase();
        Self {
            id: r.id,
            path: m.path,
            title: m.title,
            artist: m.artist,
            album: m.album,
            album_artist: m.album_artist,
            genre: m.genre,
            year: m.year,
            track_no: m.track_no,
            disc_no: m.disc_no,
            duration: m.duration,
            bitrate: m.bitrate,
            sample_rate: m.sample_rate,
            channels: m.channels,
            bit_depth: m.bit_depth,
            format: m.format,
            size: m.size,
            added_at: r.added_at,
            cover: m.cover,
            album_key,
            album_display,
            dir,
            search,
            favorite: Cell::new(r.favorite),
            play_count: Cell::new(r.play_count),
            last_played: Cell::new(r.last_played),
        }
    }

    pub fn album_name(&self) -> &str {
        &self.album_display
    }

    pub fn subtitle(&self) -> String {
        format!("{} · {}", self.artist, self.album_name())
    }
}

pub struct Album {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub year: u32,
    pub cover: String,
    pub tracks: Vec<Rc<Track>>,
    pub duration: f64,
    pub added_at: i64,
    pub search: String,
}

pub struct Artist {
    pub name: String,
    pub cover: String,
    pub tracks: Vec<Rc<Track>>,
    pub albums: Vec<Rc<Album>>,
    pub search: String,
}

pub struct Genre {
    pub name: String,
    pub tracks: Vec<Rc<Track>>,
    pub covers: Vec<String>,
}

pub struct Folder {
    pub path: String,
    pub name: String,
    pub tracks: Vec<Rc<Track>>,
    pub cover: String,
}

#[derive(Clone)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub tracks: Vec<i64>,
}

pub fn obj<T: 'static + Clone>(o: &glib::Object) -> T {
    o.downcast_ref::<glib::BoxedAnyObject>()
        .expect("boxed object")
        .borrow::<T>()
        .clone()
}

pub struct Library {
    pub tracks: RefCell<HashMap<i64, Rc<Track>>>,
    objects: RefCell<HashMap<i64, glib::BoxedAnyObject>>,
    pub albums: RefCell<Vec<Rc<Album>>>,
    album_index: RefCell<HashMap<String, Rc<Album>>>,
    pub artists: RefCell<Vec<Rc<Artist>>>,
    artist_index: RefCell<HashMap<String, Rc<Artist>>>,
    pub genres: RefCell<Vec<Rc<Genre>>>,
    genre_index: RefCell<HashMap<String, Rc<Genre>>>,
    pub folders: RefCell<Vec<Rc<Folder>>>,
    folder_index: RefCell<HashMap<String, Rc<Folder>>>,
    pub colors: RefCell<HashMap<String, String>>,
    pub playlists: RefCell<Vec<Playlist>>,
    pub min_duration: Cell<f64>,
    pub songs: gio::ListStore,
    pub album_store: gio::ListStore,
    pub artist_store: gio::ListStore,
    pub genre_store: gio::ListStore,
    pub folder_store: gio::ListStore,
    pub loaded: Cell<bool>,
    pub scanning: Cell<bool>,
    pending: Cell<bool>,
    on_changed: RefCell<Option<Rc<dyn Fn()>>>,
    next_temp: Cell<i64>,
}

impl Library {
    pub fn new(min_duration: f64) -> Rc<Self> {
        Rc::new(Self {
            tracks: RefCell::default(),
            objects: RefCell::default(),
            albums: RefCell::default(),
            album_index: RefCell::default(),
            artists: RefCell::default(),
            artist_index: RefCell::default(),
            genres: RefCell::default(),
            genre_index: RefCell::default(),
            folders: RefCell::default(),
            folder_index: RefCell::default(),
            colors: RefCell::default(),
            playlists: RefCell::default(),
            min_duration: Cell::new(min_duration),
            songs: gio::ListStore::new::<glib::BoxedAnyObject>(),
            album_store: gio::ListStore::new::<glib::BoxedAnyObject>(),
            artist_store: gio::ListStore::new::<glib::BoxedAnyObject>(),
            genre_store: gio::ListStore::new::<glib::BoxedAnyObject>(),
            folder_store: gio::ListStore::new::<glib::BoxedAnyObject>(),
            loaded: Cell::new(false),
            scanning: Cell::new(false),
            pending: Cell::new(false),
            on_changed: RefCell::new(None),
            next_temp: Cell::new(-1),
        })
    }

    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        *self.on_changed.borrow_mut() = Some(Rc::new(f));
    }

    pub fn track(&self, id: i64) -> Option<Rc<Track>> {
        self.tracks.borrow().get(&id).cloned()
    }

    pub fn track_by_path(&self, path: &str) -> Option<Rc<Track>> {
        self.tracks
            .borrow()
            .values()
            .find(|t| t.path == path)
            .cloned()
    }

    pub fn add_temporary(&self, mut rec: TrackRecord) -> Rc<Track> {
        let id = self.next_temp.get();
        self.next_temp.set(id - 1);
        rec.id = id;
        let t = Rc::new(Track::from_record(rec));
        self.tracks.borrow_mut().insert(id, t.clone());
        t
    }

    pub fn album(&self, key: &str) -> Option<Rc<Album>> {
        self.album_index.borrow().get(key).cloned()
    }

    pub fn artist(&self, name: &str) -> Option<Rc<Artist>> {
        self.artist_index.borrow().get(&util::fold_key(name)).cloned()
    }

    pub fn genre(&self, name: &str) -> Option<Rc<Genre>> {
        self.genre_index.borrow().get(&util::fold_key(name)).cloned()
    }

    pub fn folder(&self, path: &str) -> Option<Rc<Folder>> {
        self.folder_index.borrow().get(path).cloned()
    }

    pub fn cover_for(&self, t: &Track) -> String {
        if !t.cover.is_empty() {
            return t.cover.clone();
        }
        self.album_index
            .borrow()
            .get(&t.album_key)
            .map(|a| a.cover.clone())
            .unwrap_or_default()
    }

    pub fn color_for(&self, key: &str) -> Option<String> {
        self.colors.borrow().get(key).filter(|c| !c.is_empty()).cloned()
    }

    pub fn visible(&self, t: &Track) -> bool {
        t.id > 0 && (t.duration <= 0.0 || t.duration >= self.min_duration.get())
    }

    pub fn set_loaded(self: &Rc<Self>, records: Vec<TrackRecord>, colors: Vec<(String, String)>) {
        {
            let mut map = self.tracks.borrow_mut();
            for r in records {
                map.insert(r.id, Rc::new(Track::from_record(r)));
            }
        }
        self.colors.borrow_mut().extend(colors);
        self.loaded.set(true);
        self.rebuild();
    }

    pub fn upsert(self: &Rc<Self>, records: Vec<TrackRecord>) {
        {
            let mut map = self.tracks.borrow_mut();
            let mut objs = self.objects.borrow_mut();
            for r in records {
                objs.remove(&r.id);
                map.insert(r.id, Rc::new(Track::from_record(r)));
            }
        }
        self.schedule();
    }

    pub fn remove(self: &Rc<Self>, ids: &[i64]) {
        {
            let mut map = self.tracks.borrow_mut();
            let mut objs = self.objects.borrow_mut();
            for id in ids {
                map.remove(id);
                objs.remove(id);
            }
        }
        self.schedule();
    }

    pub fn add_colors(self: &Rc<Self>, colors: Vec<(String, String)>) {
        self.colors.borrow_mut().extend(colors);
        self.schedule();
    }

    pub fn schedule(self: &Rc<Self>) {
        if self.pending.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        let delay = if self.scanning.get() { 1200 } else { 350 };
        glib::timeout_add_local_once(Duration::from_millis(delay), move || {
            if let Some(lib) = weak.upgrade() {
                lib.pending.set(false);
                lib.rebuild();
            }
        });
    }

    pub fn track_object(&self, t: &Rc<Track>) -> glib::BoxedAnyObject {
        self.objects
            .borrow_mut()
            .entry(t.id)
            .or_insert_with(|| glib::BoxedAnyObject::new(t.clone()))
            .clone()
    }

    pub fn rebuild(self: &Rc<Self>) {
        let mut visible: Vec<Rc<Track>> = self
            .tracks
            .borrow()
            .values()
            .filter(|t| self.visible(t))
            .cloned()
            .collect();
        visible.sort_by(|a, b| {
            a.album_key
                .cmp(&b.album_key)
                .then(a.disc_no.cmp(&b.disc_no))
                .then(a.track_no.cmp(&b.track_no))
                .then(a.title.cmp(&b.title))
        });

        let mut albums: Vec<Rc<Album>> = Vec::new();
        let mut album_index = HashMap::new();
        let mut i = 0;
        while i < visible.len() {
            let key = visible[i].album_key.clone();
            let mut j = i;
            while j < visible.len() && visible[j].album_key == key {
                j += 1;
            }
            let tracks: Vec<Rc<Track>> = visible[i..j].to_vec();
            let first = &tracks[0];
            let artist = if !first.album_artist.is_empty() {
                first.album_artist.clone()
            } else if tracks.iter().all(|t| t.artist == first.artist) {
                first.artist.clone()
            } else {
                "Various Artists".to_string()
            };
            let cover = tracks
                .iter()
                .find(|t| !t.cover.is_empty())
                .map(|t| t.cover.clone())
                .unwrap_or_default();
            let title = first.album_name().to_string();
            let album = Rc::new(Album {
                search: format!("{} {}", title, artist).to_lowercase(),
                key: key.clone(),
                title,
                artist,
                year: tracks.iter().map(|t| t.year).max().unwrap_or(0),
                cover,
                duration: tracks.iter().map(|t| t.duration).sum(),
                added_at: tracks.iter().map(|t| t.added_at).max().unwrap_or(0),
                tracks,
            });
            album_index.insert(key, album.clone());
            albums.push(album);
            i = j;
        }
        albums.sort_by_cached_key(|a| a.title.to_lowercase());

        let mut artist_map: HashMap<String, (String, Vec<Rc<Track>>)> = HashMap::new();
        let mut genre_map: HashMap<String, (String, Vec<Rc<Track>>)> = HashMap::new();
        let mut folder_map: HashMap<String, Vec<Rc<Track>>> = HashMap::new();
        for t in &visible {
            artist_map
                .entry(util::fold_key(&t.artist))
                .or_insert_with(|| (t.artist.clone(), Vec::new()))
                .1
                .push(t.clone());
            genre_map
                .entry(util::fold_key(&t.genre))
                .or_insert_with(|| (t.genre.clone(), Vec::new()))
                .1
                .push(t.clone());
            folder_map.entry(t.dir.clone()).or_default().push(t.clone());
        }

        let mut artist_index = HashMap::new();
        let mut artists: Vec<Rc<Artist>> = artist_map
            .into_iter()
            .map(|(k, (name, tracks))| {
                let mut seen = Vec::<String>::new();
                let mut a_albums = Vec::new();
                for t in &tracks {
                    if !seen.contains(&t.album_key) {
                        seen.push(t.album_key.clone());
                        if let Some(a) = album_index.get(&t.album_key) {
                            a_albums.push(a.clone());
                        }
                    }
                }
                a_albums.sort_by_key(|a: &Rc<Album>| std::cmp::Reverse(a.year));
                let cover = a_albums
                    .iter()
                    .find(|a| !a.cover.is_empty())
                    .map(|a| a.cover.clone())
                    .unwrap_or_default();
                let artist = Rc::new(Artist {
                    search: name.to_lowercase(),
                    name,
                    cover,
                    tracks,
                    albums: a_albums,
                });
                artist_index.insert(k, artist.clone());
                artist
            })
            .collect();
        artists.sort_by_cached_key(|a| a.name.to_lowercase());

        let mut genre_index = HashMap::new();
        let mut genres: Vec<Rc<Genre>> = genre_map
            .into_iter()
            .map(|(k, (name, tracks))| {
                let mut covers = Vec::new();
                for t in &tracks {
                    let c = if t.cover.is_empty() {
                        album_index
                            .get(&t.album_key)
                            .map(|a: &Rc<Album>| a.cover.clone())
                            .unwrap_or_default()
                    } else {
                        t.cover.clone()
                    };
                    if !c.is_empty() && !covers.contains(&c) {
                        covers.push(c);
                        if covers.len() >= 4 {
                            break;
                        }
                    }
                }
                let g = Rc::new(Genre {
                    name,
                    tracks,
                    covers,
                });
                genre_index.insert(k, g.clone());
                g
            })
            .collect();
        genres.sort_by(|a, b| {
            (a.name == "Unknown")
                .cmp(&(b.name == "Unknown"))
                .then(b.tracks.len().cmp(&a.tracks.len()))
                .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        let mut folder_index = HashMap::new();
        let mut folders: Vec<Rc<Folder>> = folder_map
            .into_iter()
            .map(|(path, tracks)| {
                let name = std::path::Path::new(&path)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone());
                let cover = tracks
                    .iter()
                    .find_map(|t| {
                        let c = album_index
                            .get(&t.album_key)
                            .map(|a: &Rc<Album>| a.cover.clone())
                            .unwrap_or_default();
                        if c.is_empty() { None } else { Some(c) }
                    })
                    .unwrap_or_default();
                let f = Rc::new(Folder {
                    path: path.clone(),
                    name,
                    tracks,
                    cover,
                });
                folder_index.insert(path, f.clone());
                f
            })
            .collect();
        folders.sort_by_cached_key(|f| f.name.to_lowercase());

        *self.albums.borrow_mut() = albums.clone();
        *self.album_index.borrow_mut() = album_index;
        *self.artists.borrow_mut() = artists.clone();
        *self.artist_index.borrow_mut() = artist_index;
        *self.genres.borrow_mut() = genres.clone();
        *self.genre_index.borrow_mut() = genre_index;
        *self.folders.borrow_mut() = folders.clone();
        *self.folder_index.borrow_mut() = folder_index;

        let song_objs: Vec<glib::BoxedAnyObject> =
            visible.iter().map(|t| self.track_object(t)).collect();
        let changed = song_objs.len() != self.songs.n_items() as usize
            || song_objs.iter().enumerate().any(|(i, o)| {
                self.songs
                    .item(i as u32)
                    .map(|x| x.as_ptr() != o.upcast_ref::<glib::Object>().as_ptr())
                    .unwrap_or(true)
            });
        if changed {
            self.songs.splice(0, self.songs.n_items(), &song_objs);
        }
        let objs = |v: Vec<glib::BoxedAnyObject>, store: &gio::ListStore| {
            store.splice(0, store.n_items(), &v);
        };
        objs(
            albums.iter().map(|a| glib::BoxedAnyObject::new(a.clone())).collect(),
            &self.album_store,
        );
        objs(
            artists.iter().map(|a| glib::BoxedAnyObject::new(a.clone())).collect(),
            &self.artist_store,
        );
        objs(
            genres.iter().map(|g| glib::BoxedAnyObject::new(g.clone())).collect(),
            &self.genre_store,
        );
        objs(
            folders.iter().map(|f| glib::BoxedAnyObject::new(f.clone())).collect(),
            &self.folder_store,
        );

        let cb = self.on_changed.borrow().clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    pub fn visible_tracks(&self) -> Vec<Rc<Track>> {
        (0..self.songs.n_items())
            .filter_map(|i| self.songs.item(i))
            .map(|o| obj::<Rc<Track>>(&o))
            .collect()
    }

    pub fn playlist(&self, id: i64) -> Option<Playlist> {
        self.playlists.borrow().iter().find(|p| p.id == id).cloned()
    }

    pub fn playlist_tracks(&self, id: i64) -> Vec<Rc<Track>> {
        let map = self.tracks.borrow();
        self.playlist(id)
            .map(|p| p.tracks.iter().filter_map(|t| map.get(t).cloned()).collect())
            .unwrap_or_default()
    }
}
