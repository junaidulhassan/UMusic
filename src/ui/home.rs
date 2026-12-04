use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use crate::ctx::{Ctx, Event, Nav};
use crate::library::{Album, Track};
use crate::player::PlayerEvent;
use crate::ui::collections::{Keep, album_card};
use crate::ui::widgets::{self, CoverView};
use crate::util;

pub struct HomeView {
    pub root: gtk::Stack,
    body: gtk::Box,
    greeting: gtk::Label,
    stats: gtk::Label,
    shelves: gtk::Box,
    empty: adw::StatusPage,
    pending: Cell<bool>,
    dirty: Cell<bool>,
    keep: RefCell<Vec<Keep>>,
}

impl HomeView {
    pub fn new(ctx: &Rc<Ctx>) -> Rc<Self> {
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(30)
            .css_classes(["home"])
            .build();
        let hero = gtk::Box::builder().spacing(18).css_classes(["hero"]).build();
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        let greeting = widgets::label("", &["hero-title"]);
        let stats = widgets::label("", &["dim-label", "hero-sub"]);
        texts.append(&greeting);
        texts.append(&stats);
        let buttons = gtk::Box::builder()
            .spacing(8)
            .valign(gtk::Align::Center)
            .build();
        let shuffle = widgets::pill("Shuffle All", "media-playlist-shuffle-symbolic", true);
        let favs = widgets::pill("Favorites", "umusic-heart-filled-symbolic", false);
        let c = ctx.clone();
        shuffle.connect_clicked(move |_| {
            let t = c.library.visible_tracks();
            c.shuffle_tracks(&t);
        });
        let c = ctx.clone();
        favs.connect_clicked(move |_| {
            let t: Vec<Rc<Track>> = c
                .library
                .visible_tracks()
                .into_iter()
                .filter(|t| t.favorite.get())
                .collect();
            if t.is_empty() {
                c.toast("Tap the heart on any song to add it to your favorites");
            } else {
                c.play_tracks(&t, Some(0));
            }
        });
        buttons.append(&shuffle);
        buttons.append(&favs);
        hero.append(&texts);
        hero.append(&buttons);
        body.append(&hero);
        let shelves = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(30)
            .build();
        body.append(&shelves);

        let clamp = adw::Clamp::builder()
            .maximum_size(1400)
            .tightening_threshold(1100)
            .child(&body)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let empty = adw::StatusPage::builder()
            .icon_name("umusic-note-symbolic")
            .title("Your Music Lives Here")
            .description("UMusic is looking for songs on your drives. They will show up here in a moment.")
            .build();
        let root = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(300)
            .build();
        root.add_named(&scroller, Some("home"));
        root.add_named(&empty, Some("empty"));
        let view = Rc::new(Self {
            root,
            body,
            greeting,
            stats,
            shelves,
            empty,
            pending: Cell::new(false),
            dirty: Cell::new(false),
            keep: RefCell::new(Vec::new()),
        });
        let w = Rc::downgrade(&view);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(v) = w.upgrade() else { return false };
            match e {
                Event::LibraryChanged | Event::PlaylistsChanged => {
                    if v.root.is_mapped() {
                        v.schedule(&c)
                    } else {
                        v.dirty.set(true);
                    }
                }
                Event::Player(PlayerEvent::Played(_)) => v.dirty.set(true),
                Event::ScanProgress(..) | Event::ScanFinished => v.update_empty(&c),
                _ => {}
            }
            true
        });
        let w = Rc::downgrade(&view);
        let c = ctx.clone();
        view.root.connect_map(move |_| {
            if let Some(v) = w.upgrade()
                && v.dirty.get()
            {
                v.rebuild(&c);
            }
        });
        view.rebuild(ctx);
        view
    }

    fn schedule(self: &Rc<Self>, ctx: &Rc<Ctx>) {
        if self.pending.replace(true) {
            return;
        }
        let w = Rc::downgrade(self);
        let c = ctx.clone();
        glib::timeout_add_local_once(Duration::from_millis(400), move || {
            if let Some(v) = w.upgrade() {
                v.pending.set(false);
                v.rebuild(&c);
            }
        });
    }

    fn update_empty(&self, ctx: &Ctx) {
        let has = ctx.library.songs.n_items() > 0;
        if !has {
            if ctx.scanning.get() {
                self.empty.set_title("Finding Your Music…");
                self.empty.set_description(Some(&ctx.scan_text.borrow()));
            } else if ctx.library.loaded.get() {
                self.empty.set_title("No Music Found");
                self.empty.set_description(Some(
                    "Add a folder or drive in Preferences to start building your library.",
                ));
            }
        }
        self.root
            .set_visible_child_name(if has { "home" } else { "empty" });
    }

    fn shelf(&self, title: &str, child: &impl IsA<gtk::Widget>, scroll: bool) {
        let b = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .build();
        b.append(&widgets::section_header(title));
        if scroll {
            let s = gtk::ScrolledWindow::builder()
                .child(child)
                .vscrollbar_policy(gtk::PolicyType::Never)
                .css_classes(["shelf"])
                .build();
            b.append(&s);
        } else {
            b.append(child);
        }
        self.shelves.append(&b);
    }

    fn album_row(&self, ctx: &Rc<Ctx>, albums: &[Rc<Album>]) -> gtk::Box {
        let row = gtk::Box::builder().spacing(20).build();
        let mut keep = self.keep.borrow_mut();
        for a in albums {
            let card = album_card(ctx, a, 168);
            row.append(&card.root);
            keep.push(card);
        }
        row
    }

    pub fn rebuild(&self, ctx: &Rc<Ctx>) {
        self.update_empty(ctx);
        self.greeting.set_label(util::greeting());
        let lib = &ctx.library;
        let tracks = lib.visible_tracks();
        let total: f64 = tracks.iter().map(|t| t.duration).sum();
        self.stats.set_label(&format!(
            "{} · {} · {} · {} of music",
            util::plural(tracks.len(), "song", "songs"),
            util::plural(lib.albums.borrow().len(), "album", "albums"),
            util::plural(lib.artists.borrow().len(), "artist", "artists"),
            util::fmt_long(total)
        ));
        widgets::clear_box(&self.shelves);
        self.keep.borrow_mut().clear();
        self.dirty.set(false);
        if tracks.is_empty() {
            return;
        }

        let mut played: Vec<Rc<Track>> = tracks
            .iter()
            .filter(|t| t.last_played.get() > 0)
            .cloned()
            .collect();
        played.sort_by_key(|t| std::cmp::Reverse(t.last_played.get()));
        let mut seen = HashSet::new();
        let recent_albums: Vec<Rc<Album>> = played
            .iter()
            .filter(|t| seen.insert(t.album_key.clone()))
            .filter_map(|t| lib.album(&t.album_key))
            .take(14)
            .collect();
        if !recent_albums.is_empty() {
            self.shelf("Recently Played", &self.album_row(ctx, &recent_albums), true);
        }

        let mut added: Vec<Rc<Album>> = lib.albums.borrow().clone();
        added.sort_by_key(|a| std::cmp::Reverse(a.added_at));
        added.truncate(14);
        self.shelf("Recently Added", &self.album_row(ctx, &added), true);

        let mut top: Vec<Rc<Track>> = tracks
            .iter()
            .filter(|t| t.play_count.get() > 0)
            .cloned()
            .collect();
        top.sort_by_key(|t| std::cmp::Reverse(t.play_count.get()));
        top.truncate(8);
        if top.is_empty() {
            let mut fresh = tracks.clone();
            fresh.sort_by_key(|t| std::cmp::Reverse(t.added_at));
            fresh.truncate(8);
            self.shelf("Fresh Picks", &self.track_grid(ctx, &fresh), false);
        } else {
            self.shelf("Most Played", &self.track_grid(ctx, &top), false);
        }

        let genres = lib.genres.borrow().clone();
        if genres.len() > 1 {
            let flow = gtk::FlowBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .max_children_per_line(12)
                .row_spacing(10)
                .column_spacing(10)
                .homogeneous(false)
                .build();
            for g in genres.iter().filter(|g| g.name != "Unknown").take(16) {
                let chip = gtk::Button::builder()
                    .label(&g.name)
                    .css_classes(["genre-chip", &util::color_class(&g.name)])
                    .build();
                let c = ctx.clone();
                let name = g.name.clone();
                chip.connect_clicked(move |_| c.navigate(Nav::Genre(name.clone())));
                flow.insert(&chip, -1);
            }
            if flow.first_child().is_some() {
                self.shelf("Genres", &flow, false);
            }
        }
        let _ = &self.body;
    }

    fn track_grid(&self, ctx: &Rc<Ctx>, tracks: &[Rc<Track>]) -> gtk::Grid {
        let grid = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(6)
            .column_homogeneous(true)
            .build();
        let list: Rc<Vec<Rc<Track>>> = Rc::new(tracks.to_vec());
        for (i, t) in tracks.iter().enumerate() {
            let row = gtk::Box::builder()
                .spacing(12)
                .css_classes(["mini-track"])
                .build();
            let cover = CoverView::new(48, false, "umusic-note-symbolic");
            cover.set(ctx, &ctx.library.cover_for(t), &t.album_key);
            let texts = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .valign(gtk::Align::Center)
                .hexpand(true)
                .spacing(2)
                .build();
            let title = widgets::label(&t.title, &["track-title"]);
            title.set_max_width_chars(1);
            let sub = widgets::label(&t.artist, &["dim-label", "caption"]);
            sub.set_max_width_chars(1);
            texts.append(&title);
            texts.append(&sub);
            let plays = gtk::Label::builder()
                .label(if t.play_count.get() > 0 {
                    util::plural(t.play_count.get() as usize, "play", "plays")
                } else {
                    util::fmt_time(t.duration)
                })
                .css_classes(["dim-label", "caption", "numeric"])
                .build();
            row.append(&cover.root);
            row.append(&texts);
            row.append(&plays);
            let button = gtk::Button::builder()
                .child(&row)
                .css_classes(["flat", "mini-track-button"])
                .build();
            let c = ctx.clone();
            let l = list.clone();
            button.connect_clicked(move |_| c.play_tracks(&l, Some(i)));
            self.keep.borrow_mut().push(cover);
            grid.attach(&button, (i % 2) as i32, (i / 2) as i32, 1, 1);
        }
        grid
    }
}
