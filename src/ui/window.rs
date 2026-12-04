use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::config::{AlbumSort, SongSort};
use crate::ctx::{Ctx, Event, Nav};
use crate::library::Track;
use crate::player::PlayerEvent;
use crate::ui::collections::{self, FoldersView, GridKind, GridView};
use crate::ui::effects_panel::EffectsPanel;
use crate::ui::home::HomeView;
use crate::ui::now_playing::NowPlaying;
use crate::ui::player_bar::PlayerBar;
use crate::ui::playlists::{self, PlaylistsView};
use crate::ui::queue_panel::QueuePanel;
use crate::ui::track_list::{Kind, TrackList};
use crate::ui::welcome;
use crate::util;

const PAGES: &[(&str, &str, &str)] = &[
    ("home", "Home", "go-home-symbolic"),
    ("songs", "Songs", "umusic-note-symbolic"),
    ("albums", "Albums", "umusic-album-symbolic"),
    ("artists", "Artists", "umusic-artist-symbolic"),
    ("genres", "Genres", "umusic-genre-symbolic"),
    ("folders", "Folders", "folder-symbolic"),
    ("favorites", "Favorites", "umusic-heart-outline-symbolic"),
    ("playlists", "Playlists", "umusic-playlist-symbolic"),
];

pub struct MainWindow {
    pub window: adw::ApplicationWindow,
    root_stack: gtk::Stack,
    view_stack: gtk::Stack,
    content: gtk::Stack,
    sidebar: adw::Sidebar,
    playlist_section: adw::SidebarSection,
    playlist_ids: RefCell<Vec<i64>>,
    title: adw::WindowTitle,
    back: gtk::Button,
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    sort_button: gtk::MenuButton,
    split: adw::OverlaySplitView,
    _home: Rc<HomeView>,
    songs: Rc<TrackList>,
    songs_stack: gtk::Stack,
    favorites: Rc<TrackList>,
    favorites_stack: gtk::Stack,
    albums: Rc<GridView>,
    artists: Rc<GridView>,
    genres: Rc<GridView>,
    folders: Rc<FoldersView>,
    playlists: Rc<PlaylistsView>,
    now: Rc<NowPlaying>,
    _bar: Rc<PlayerBar>,
    scan_revealer: gtk::Revealer,
    scan_label: gtk::Label,
    scan_progress: gtk::ProgressBar,
    current: Cell<&'static str>,
    dyn_css: gtk::CssProvider,
    ctx: Rc<Ctx>,
}

fn song_page(list: &Rc<TrackList>, icon: &str, title: &str, desc: &str) -> gtk::Stack {
    let empty = adw::StatusPage::builder()
        .icon_name(icon)
        .title(title)
        .description(desc)
        .build();
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .build();
    stack.add_named(&list.root, Some("list"));
    stack.add_named(&empty, Some("empty"));
    stack
}

fn hex_to_rgb(hex: &str) -> Option<(f64, f64, f64)> {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f64 / 255.0);
    Some((p(0)?, p(2)?, p(4)?))
}

fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-9 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    (h, s, l)
}

fn hsl_to_hex(h: f64, s: f64, l: f64) -> String {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    format!(
        "#{:02x}{:02x}{:02x}",
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8
    )
}

impl MainWindow {
    pub fn new(ctx: &Rc<Ctx>) -> Rc<Self> {
        let s = ctx.settings.borrow().clone();
        let window = adw::ApplicationWindow::builder()
            .application(&ctx.app)
            .title(util::APP_NAME)
            .icon_name(util::APP_ID)
            .default_width(s.width.max(360))
            .default_height(s.height.max(480))
            .width_request(360)
            .height_request(560)
            .build();
        if s.maximized {
            window.maximize();
        }
        *ctx.window.borrow_mut() = Some(window.clone());

        let dyn_css = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &gdk::Display::default().expect("display"),
            &dyn_css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );

        let home = HomeView::new(ctx);
        let songs = TrackList::new(ctx, &ctx.library.songs, Kind::Songs, None);
        songs.set_sort(s.song_sort, s.song_desc);
        let songs_stack = song_page(
            &songs,
            "umusic-note-symbolic",
            "No Songs",
            "Your songs will appear here once the library scan finds them",
        );
        let favorites = TrackList::new(
            ctx,
            &ctx.library.songs,
            Kind::Songs,
            Some(Rc::new(|t: &Track| t.favorite.get())),
        );
        favorites.set_sort(s.song_sort, s.song_desc);
        let favorites_stack = song_page(
            &favorites,
            "umusic-heart-outline-symbolic",
            "No Favorites Yet",
            "Tap the heart on any song to keep it here",
        );
        let albums = GridView::new(ctx, GridKind::Albums, "Albums", "umusic-album-symbolic", "No Albums");
        albums.set_album_sort(s.album_sort, s.album_desc);
        let artists = GridView::new(ctx, GridKind::Artists, "Artists", "umusic-artist-symbolic", "No Artists");
        let genres = GridView::new(ctx, GridKind::Genres, "Genres", "umusic-genre-symbolic", "No Genres");
        let folders = FoldersView::new(ctx);
        let playlists = PlaylistsView::new(ctx);

        let content = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(220)
            .vexpand(true)
            .build();
        content.add_named(&home.root, Some("home"));
        content.add_named(&songs_stack, Some("songs"));
        content.add_named(&albums.nav, Some("albums"));
        content.add_named(&artists.nav, Some("artists"));
        content.add_named(&genres.nav, Some("genres"));
        content.add_named(&folders.nav, Some("folders"));
        content.add_named(&favorites_stack, Some("favorites"));
        content.add_named(&playlists.nav, Some("playlists"));

        let sidebar = adw::Sidebar::new();
        let main_section = adw::SidebarSection::new();
        for (_, title, icon) in PAGES {
            main_section.append(adw::SidebarItem::builder().title(*title).icon_name(*icon).build());
        }
        sidebar.append(main_section);
        let playlist_section = adw::SidebarSection::new();
        playlist_section.set_title(Some("Playlists"));
        sidebar.append(playlist_section.clone());

        let scan_label = widgets_label("", &["caption"]);
        scan_label.set_wrap(true);
        scan_label.set_ellipsize(gtk::pango::EllipsizeMode::None);
        let scan_progress = gtk::ProgressBar::builder().css_classes(["osd"]).build();
        let scan_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .css_classes(["scan-card", "card"])
            .build();
        let scan_head = gtk::Box::builder().spacing(8).build();
        scan_head.append(&adw::Spinner::builder().build());
        scan_head.append(&widgets_label("Updating Library", &["heading"]));
        scan_box.append(&scan_head);
        scan_box.append(&scan_label);
        scan_box.append(&scan_progress);
        let scan_revealer = gtk::Revealer::builder()
            .child(&scan_box)
            .transition_type(gtk::RevealerTransitionType::SlideUp)
            .transition_duration(300)
            .build();

        let side_header = adw::HeaderBar::builder()
            .show_end_title_buttons(false)
            .build();
        let brand = gtk::Box::builder().spacing(8).build();
        brand.append(
            &gtk::Image::builder()
                .icon_name(util::APP_ID)
                .pixel_size(24)
                .build(),
        );
        brand.append(&widgets_label(util::APP_NAME, &["heading", "brand"]));
        side_header.set_title_widget(Some(&brand));
        let side_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        let side_scroll = gtk::ScrolledWindow::builder()
            .child(&sidebar)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        side_box.append(&side_scroll);
        side_box.append(&scan_revealer);
        let side_view = adw::ToolbarView::new();
        side_view.add_top_bar(&side_header);
        side_view.set_content(Some(&side_box));

        let header = adw::HeaderBar::new();
        let title = adw::WindowTitle::new("Home", "");
        header.set_title_widget(Some(&title));
        let toggle_sidebar = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text("Toggle Sidebar")
            .visible(false)
            .build();
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text("Back")
            .visible(false)
            .build();
        header.pack_start(&toggle_sidebar);
        header.pack_start(&back);
        let menu = gio::Menu::new();
        let s1 = gio::Menu::new();
        s1.append(Some("Rescan Library"), Some("app.rescan"));
        s1.append(Some("New Playlist…"), Some("win.new-playlist"));
        menu.append_section(None, &s1);
        let s2 = gio::Menu::new();
        s2.append(Some("Preferences"), Some("app.preferences"));
        s2.append(Some("Keyboard Shortcuts"), Some("app.shortcuts"));
        s2.append(Some("About UMusic"), Some("app.about"));
        menu.append_section(None, &s2);
        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu)
            .tooltip_text("Main Menu")
            .primary(true)
            .build();
        let sort_button = gtk::MenuButton::builder()
            .icon_name("view-sort-descending-symbolic")
            .tooltip_text("Sort")
            .build();
        let search_button = gtk::ToggleButton::builder()
            .icon_name("system-search-symbolic")
            .tooltip_text("Search")
            .build();
        header.pack_end(&menu_button);
        header.pack_end(&sort_button);
        header.pack_end(&search_button);
        let search_entry = gtk::SearchEntry::builder()
            .placeholder_text("Search songs, albums, artists")
            .hexpand(true)
            .build();
        let search_clamp = adw::Clamp::builder()
            .maximum_size(560)
            .child(&search_entry)
            .build();
        let search_bar = gtk::SearchBar::builder()
            .child(&search_clamp)
            .build();
        search_bar.connect_entry(&search_entry);
        search_button
            .bind_property("active", &search_bar, "search-mode-enabled")
            .bidirectional()
            .build();
        let content_view = adw::ToolbarView::new();
        content_view.add_top_bar(&header);
        content_view.add_top_bar(&search_bar);
        content_view.set_content(Some(&content));

        let split = adw::OverlaySplitView::builder()
            .sidebar(&side_view)
            .content(&content_view)
            .min_sidebar_width(220.0)
            .max_sidebar_width(270.0)
            .sidebar_width_fraction(0.2)
            .build();
        toggle_sidebar
            .bind_property("active", &split, "show-sidebar")
            .bidirectional()
            .build();
        split
            .bind_property("collapsed", &toggle_sidebar, "visible")
            .sync_create()
            .build();

        let now = NowPlaying::new(ctx);
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        let bar = PlayerBar::new(
            ctx,
            move || c1.app.activate_action("effects", None),
            move || c2.app.activate_action("queue", None),
        );

        let library_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        split.set_vexpand(true);
        library_box.append(&split);
        library_box.append(&bar.revealer);

        let view_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::OverUpDown)
            .transition_duration(420)
            .build();
        view_stack.add_named(&library_box, Some("library"));
        view_stack.add_named(&now.root, Some("now"));

        let root_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(500)
            .build();
        root_stack.add_named(&view_stack, Some("main"));

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&root_stack));
        *ctx.toasts.borrow_mut() = Some(toasts.clone());
        window.set_content(Some(&toasts));

        let bp_mid = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 1080sp").expect("bp"));
        bp_mid.add_setter(&now.side, "visible", Some(&false.to_value()));
        let bp_narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 760sp").expect("bp"));
        bp_narrow.add_setter(&now.side, "visible", Some(&false.to_value()));
        bp_narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        bp_narrow.add_setter(&bar.side, "visible", Some(&false.to_value()));
        bp_narrow.add_setter(&bar.seek.root, "visible", Some(&false.to_value()));
        bp_narrow.add_setter(&now.visualizer.area, "visible", Some(&false.to_value()));
        window.add_breakpoint(bp_mid);
        window.add_breakpoint(bp_narrow);

        let win = Rc::new(Self {
            window,
            root_stack,
            view_stack,
            content,
            sidebar,
            playlist_section,
            playlist_ids: RefCell::new(Vec::new()),
            title,
            back,
            search_bar,
            search_entry,
            sort_button,
            split,
            _home: home,
            songs,
            songs_stack,
            favorites,
            favorites_stack,
            albums,
            artists,
            genres,
            folders,
            playlists,
            now,
            _bar: bar,
            scan_revealer,
            scan_label,
            scan_progress,
            current: Cell::new("home"),
            dyn_css,
            ctx: ctx.clone(),
        });
        win.setup_signals();
        win.setup_actions();
        win.rebuild_playlists();
        win.update_empty();
        win.show_page("home");
        if !ctx.settings.borrow().first_run_done {
            win.show_welcome();
        }
        win
    }

    fn show_welcome(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        let page = welcome::build(&self.ctx, move || {
            if let Some(win) = w.upgrade() {
                win.root_stack.set_visible_child_name("main");
                let rs = win.root_stack.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                    if let Some(c) = rs.child_by_name("welcome") {
                        rs.remove(&c);
                    }
                });
            }
        });
        self.root_stack.add_named(&page, Some("welcome"));
        self.root_stack
            .set_visible_child_full("welcome", gtk::StackTransitionType::None);
    }

    fn setup_signals(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.sidebar.connect_activated(move |_, idx| {
            let Some(win) = w.upgrade() else { return };
            let idx = idx as usize;
            if idx < PAGES.len() {
                win.navigate(Nav::Page(PAGES[idx].0));
            } else if let Some(id) = win.playlist_ids.borrow().get(idx - PAGES.len()).copied() {
                win.navigate(Nav::Playlist(id));
            }
            if win.split.is_collapsed() {
                win.split.set_show_sidebar(false);
            }
        });

        let w = Rc::downgrade(self);
        self.back.connect_clicked(move |_| {
            if let Some(win) = w.upgrade()
                && let Some(nav) = win.current_nav()
            {
                nav.pop();
            }
        });

        for nav in [
            &self.albums.nav,
            &self.artists.nav,
            &self.genres.nav,
            &self.folders.nav,
            &self.playlists.nav,
        ] {
            let w = Rc::downgrade(self);
            nav.connect_visible_page_notify(move |_| {
                if let Some(win) = w.upgrade() {
                    win.update_header();
                }
            });
        }

        let w = Rc::downgrade(self);
        self.search_entry.connect_search_changed(move |e| {
            if let Some(win) = w.upgrade() {
                win.apply_search(&e.text());
            }
        });

        let w = Rc::downgrade(self);
        let nav: Rc<dyn Fn(Nav)> = Rc::new(move |n| {
            if let Some(win) = w.upgrade() {
                win.navigate(n);
            }
        });
        *self.ctx.nav.borrow_mut() = Some(nav);

        let w = Rc::downgrade(self);
        self.ctx.subscribe(move |e| {
            let Some(win) = w.upgrade() else { return false };
            match e {
                Event::LibraryChanged => {
                    win.update_empty();
                    win.update_header();
                }
                Event::FavoriteChanged => {
                    win.favorites.refilter();
                    win.update_empty();
                    win.update_header();
                }
                Event::PlaylistsChanged => win.rebuild_playlists(),
                Event::ScanProgress(text, frac) => {
                    win.scan_revealer.set_reveal_child(true);
                    win.scan_label.set_label(text);
                    if *frac >= 0.0 {
                        win.scan_progress.set_fraction(*frac);
                    } else {
                        win.scan_progress.pulse();
                    }
                }
                Event::ScanFinished => win.scan_revealer.set_reveal_child(false),
                Event::Player(PlayerEvent::TrackChanged) => {
                    win.update_accent();
                    win.notify_track();
                }
                Event::Player(PlayerEvent::Error(msg)) => win.ctx.toast(msg),
                Event::SettingsChanged => win.update_accent(),
                _ => {}
            }
            true
        });

        let key = gtk::EventControllerKey::new();
        key.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        key.connect_key_pressed(move |_, keyval, _, state| {
            let Some(win) = w.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let typing = gtk::prelude::GtkWindowExt::focus(&win.window)
                .map(|f| f.is::<gtk::Text>() || f.is::<gtk::Editable>() || f.ancestor(gtk::Editable::static_type()).is_some())
                .unwrap_or(false);
            if keyval == gdk::Key::space && state.is_empty() && !typing {
                win.ctx.player.toggle();
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::Escape && win.view_stack.visible_child_name().as_deref() == Some("now") {
                win.navigate(Nav::NowPlaying(false));
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.window.add_controller(key);

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let c = self.ctx.clone();
        drop.connect_drop(move |_, value, _, _| {
            let Ok(list) = value.get::<gdk::FileList>() else { return false };
            let files: Vec<gio::File> = list.files();
            crate::app::open_files(&c, &files);
            true
        });
        self.window.add_controller(drop);

        let c = self.ctx.clone();
        self.window.connect_close_request(move |w| {
            let (width, height) = w.default_size();
            let maximized = w.is_maximized();
            {
                let mut s = c.settings.borrow_mut();
                if !maximized {
                    s.width = width;
                    s.height = height;
                }
                s.maximized = maximized;
            }
            c.save_state();
            glib::Propagation::Proceed
        });
    }

    fn setup_actions(self: &Rc<Self>) {
        let win = &self.window;
        let add = |name: &str, f: Box<dyn Fn()>| {
            let a = gio::SimpleAction::new(name, None);
            a.connect_activate(move |_, _| f());
            win.add_action(&a);
        };
        let c = self.ctx.clone();
        add("play-pause", Box::new(move || c.player.toggle()));
        let c = self.ctx.clone();
        add("next", Box::new(move || c.player.next()));
        let c = self.ctx.clone();
        add("previous", Box::new(move || c.player.previous()));
        let c = self.ctx.clone();
        add("seek-forward", Box::new(move || c.player.seek_by(10.0)));
        let c = self.ctx.clone();
        add("seek-backward", Box::new(move || c.player.seek_by(-10.0)));
        let c = self.ctx.clone();
        add("volume-up", Box::new(move || c.player.set_volume(c.player.volume() + 0.05)));
        let c = self.ctx.clone();
        add("volume-down", Box::new(move || c.player.set_volume(c.player.volume() - 0.05)));
        let c = self.ctx.clone();
        add("mute", Box::new(move || c.player.toggle_mute()));
        let c = self.ctx.clone();
        add("shuffle", Box::new(move || c.player.set_shuffle(!c.player.shuffle())));
        let c = self.ctx.clone();
        add("repeat", Box::new(move || c.player.cycle_repeat()));
        let c = self.ctx.clone();
        add("like", Box::new(move || {
            if let Some(t) = c.player.current() {
                c.toggle_favorite(t.id);
            }
        }));
        let w = Rc::downgrade(self);
        add("search", Box::new(move || {
            if let Some(win) = w.upgrade() {
                win.search_bar.set_search_mode(true);
                win.search_entry.grab_focus();
            }
        }));
        let w = Rc::downgrade(self);
        add("now-playing", Box::new(move || {
            if let Some(win) = w.upgrade() {
                let showing = win.view_stack.visible_child_name().as_deref() == Some("now");
                win.navigate(Nav::NowPlaying(!showing));
            }
        }));
        let c = self.ctx.clone();
        add("new-playlist", Box::new(move || playlists::new_playlist(&c)));

        let w = Rc::downgrade(self);
        let fx = gio::SimpleAction::new("effects", None);
        fx.connect_activate(move |_, _| {
            if let Some(win) = w.upgrade() {
                win.open_side("sound");
            }
        });
        self.ctx.app.add_action(&fx);
        win.add_action(&fx);
        let w = Rc::downgrade(self);
        let q = gio::SimpleAction::new("queue", None);
        q.connect_activate(move |_, _| {
            if let Some(win) = w.upgrade() {
                win.open_side("queue");
            }
        });
        self.ctx.app.add_action(&q);

        let s = self.ctx.settings.borrow().clone();
        let song_sort = gio::SimpleAction::new_stateful(
            "song-sort",
            Some(glib::VariantTy::STRING),
            &format!("{:?}", s.song_sort).to_lowercase().to_variant(),
        );
        let w = Rc::downgrade(self);
        song_sort.connect_activate(move |a, v| {
            let Some(win) = w.upgrade() else { return };
            let Some(v) = v.and_then(|v| v.get::<String>()) else { return };
            a.set_state(&v.to_variant());
            let key = match v.as_str() {
                "artist" => SongSort::Artist,
                "album" => SongSort::Album,
                "added" => SongSort::Added,
                "duration" => SongSort::Duration,
                "plays" => SongSort::Plays,
                _ => SongSort::Title,
            };
            win.ctx.update_settings(|s| s.song_sort = key);
            let desc = win.ctx.settings.borrow().song_desc;
            win.songs.set_sort(key, desc);
            win.favorites.set_sort(key, desc);
        });
        win.add_action(&song_sort);
        let song_desc = gio::SimpleAction::new_stateful("song-desc", None, &s.song_desc.to_variant());
        let w = Rc::downgrade(self);
        song_desc.connect_activate(move |a, _| {
            let Some(win) = w.upgrade() else { return };
            let v = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
            a.set_state(&v.to_variant());
            win.ctx.update_settings(|s| s.song_desc = v);
            let key = win.ctx.settings.borrow().song_sort;
            win.songs.set_sort(key, v);
            win.favorites.set_sort(key, v);
        });
        win.add_action(&song_desc);
        let album_sort = gio::SimpleAction::new_stateful(
            "album-sort",
            Some(glib::VariantTy::STRING),
            &format!("{:?}", s.album_sort).to_lowercase().to_variant(),
        );
        let w = Rc::downgrade(self);
        album_sort.connect_activate(move |a, v| {
            let Some(win) = w.upgrade() else { return };
            let Some(v) = v.and_then(|v| v.get::<String>()) else { return };
            a.set_state(&v.to_variant());
            let key = match v.as_str() {
                "artist" => AlbumSort::Artist,
                "year" => AlbumSort::Year,
                "added" => AlbumSort::Added,
                _ => AlbumSort::Title,
            };
            win.ctx.update_settings(|s| s.album_sort = key);
            let desc = win.ctx.settings.borrow().album_desc;
            win.albums.set_album_sort(key, desc);
        });
        win.add_action(&album_sort);
        let album_desc = gio::SimpleAction::new_stateful("album-desc", None, &s.album_desc.to_variant());
        let w = Rc::downgrade(self);
        album_desc.connect_activate(move |a, _| {
            let Some(win) = w.upgrade() else { return };
            let v = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
            a.set_state(&v.to_variant());
            win.ctx.update_settings(|s| s.album_desc = v);
            let key = win.ctx.settings.borrow().album_sort;
            win.albums.set_album_sort(key, v);
        });
        win.add_action(&album_desc);

        let app = &self.ctx.app;
        for (action, accels) in [
            ("win.next", &["<Ctrl>Right"][..]),
            ("win.previous", &["<Ctrl>Left"][..]),
            ("win.seek-forward", &["<Shift>Right"][..]),
            ("win.seek-backward", &["<Shift>Left"][..]),
            ("win.volume-up", &["<Ctrl>Up"][..]),
            ("win.volume-down", &["<Ctrl>Down"][..]),
            ("win.mute", &["<Ctrl>m"][..]),
            ("win.shuffle", &["<Ctrl>s"][..]),
            ("win.repeat", &["<Ctrl>r"][..]),
            ("win.like", &["<Ctrl>l"][..]),
            ("win.search", &["<Ctrl>f"][..]),
            ("win.now-playing", &["<Ctrl>p"][..]),
            ("win.effects", &["<Ctrl>e"][..]),
            ("win.new-playlist", &["<Ctrl>n"][..]),
            ("win.play-pause", &["AudioPlay", "AudioPause"][..]),
        ] {
            app.set_accels_for_action(action, accels);
        }
    }

    fn open_side(self: &Rc<Self>, tab: &str) {
        if self.now.side.is_visible() {
            self.navigate(Nav::NowPlaying(true));
            self.now.show_tab(tab);
            return;
        }
        let (child, keep): (gtk::Widget, crate::ui::collections::Keep) = if tab == "sound" {
            let p = EffectsPanel::new(&self.ctx);
            (p.root.clone().upcast(), p)
        } else {
            let p = QueuePanel::new(&self.ctx);
            p.root.set_margin_start(12);
            p.root.set_margin_end(12);
            p.root.set_margin_bottom(12);
            (p.root.clone().upcast(), p)
        };
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&child));
        let dialog = adw::Dialog::builder()
            .title(if tab == "sound" { "Sound" } else { "Queue" })
            .content_width(460)
            .content_height(720)
            .child(&view)
            .build();
        let slot = RefCell::new(Some(keep));
        dialog.connect_closed(move |d| {
            d.set_child(None::<&gtk::Widget>);
            slot.borrow_mut().take();
        });
        dialog.present(Some(&self.window));
    }

    fn current_nav(&self) -> Option<adw::NavigationView> {
        match self.current.get() {
            "albums" => Some(self.albums.nav.clone()),
            "artists" => Some(self.artists.nav.clone()),
            "genres" => Some(self.genres.nav.clone()),
            "folders" => Some(self.folders.nav.clone()),
            "playlists" => Some(self.playlists.nav.clone()),
            _ => None,
        }
    }

    fn sort_menu(&self) -> Option<gio::Menu> {
        let page = self.current.get();
        let at_root = self
            .current_nav()
            .and_then(|n| n.visible_page())
            .map(|p| p.tag().as_deref() == Some("root"))
            .unwrap_or(true);
        if !at_root {
            return None;
        }
        let menu = gio::Menu::new();
        let keys = gio::Menu::new();
        let (action, desc, items): (&str, &str, &[(&str, &str)]) = match page {
            "songs" | "favorites" => (
                "win.song-sort",
                "win.song-desc",
                &[
                    ("Title", "title"),
                    ("Artist", "artist"),
                    ("Album", "album"),
                    ("Date Added", "added"),
                    ("Duration", "duration"),
                    ("Most Played", "plays"),
                ],
            ),
            "albums" => (
                "win.album-sort",
                "win.album-desc",
                &[
                    ("Title", "title"),
                    ("Artist", "artist"),
                    ("Year", "year"),
                    ("Date Added", "added"),
                ],
            ),
            _ => return None,
        };
        for (label, target) in items {
            let item = gio::MenuItem::new(Some(label), None);
            item.set_action_and_target_value(Some(action), Some(&target.to_variant()));
            keys.append_item(&item);
        }
        menu.append_section(Some("Sort By"), &keys);
        let order = gio::Menu::new();
        order.append(Some("Reverse Order"), Some(desc));
        menu.append_section(None, &order);
        Some(menu)
    }

    fn update_header(&self) {
        let page = self.current.get();
        let (title, sub) = match page {
            "home" => ("Home".to_string(), String::new()),
            "songs" => (
                "Songs".to_string(),
                util::plural(self.songs.count() as usize, "song", "songs"),
            ),
            "favorites" => (
                "Favorites".to_string(),
                util::plural(self.favorites.count() as usize, "song", "songs"),
            ),
            _ => {
                let nav = self.current_nav();
                let vis = nav.as_ref().and_then(|n| n.visible_page());
                let t = vis
                    .as_ref()
                    .map(|p| p.title().to_string())
                    .unwrap_or_default();
                let at_root = vis.as_ref().and_then(|p| p.tag()).as_deref() == Some("root");
                let sub = if at_root {
                    match page {
                        "albums" => util::plural(self.albums.model.n_items() as usize, "album", "albums"),
                        "artists" => util::plural(self.artists.model.n_items() as usize, "artist", "artists"),
                        "genres" => util::plural(self.genres.model.n_items() as usize, "genre", "genres"),
                        "folders" => util::plural(self.folders.model.n_items() as usize, "folder", "folders"),
                        "playlists" => util::plural(
                            self.ctx.library.playlists.borrow().len(),
                            "playlist",
                            "playlists",
                        ),
                        _ => String::new(),
                    }
                } else {
                    String::new()
                };
                (t, sub)
            }
        };
        self.title.set_title(&title);
        self.title.set_subtitle(&sub);
        let can_back = self
            .current_nav()
            .and_then(|n| n.visible_page())
            .map(|p| p.tag().as_deref() != Some("root"))
            .unwrap_or(false);
        self.back.set_visible(can_back);
        match self.sort_menu() {
            Some(m) => {
                self.sort_button.set_menu_model(Some(&m));
                self.sort_button.set_visible(true);
            }
            None => self.sort_button.set_visible(false),
        }
    }

    fn update_empty(&self) {
        self.songs_stack.set_visible_child_name(if self.songs.count() > 0 || !self.search_entry.text().is_empty() {
            "list"
        } else {
            "empty"
        });
        self.favorites_stack.set_visible_child_name(if self.favorites.count() > 0 || !self.search_entry.text().is_empty() {
            "list"
        } else {
            "empty"
        });
    }

    fn apply_search(&self, text: &str) {
        match self.current.get() {
            "home" => {
                if !text.is_empty() {
                    self.show_page("songs");
                    self.search_entry.set_text(text);
                    self.search_entry.set_position(-1);
                    self.songs.set_search(text);
                }
            }
            "songs" => self.songs.set_search(text),
            "favorites" => self.favorites.set_search(text),
            "albums" => self.albums.set_search(text),
            "artists" => self.artists.set_search(text),
            "genres" => self.genres.set_search(text),
            "folders" => self.folders.set_search(text),
            "playlists" => self.playlists.set_search(text),
            _ => {}
        }
        self.update_empty();
        self.update_header();
    }

    fn show_page(&self, name: &'static str) {
        let prev = self.current.replace(name);
        if prev != name && !self.search_entry.text().is_empty() {
            let text = self.search_entry.text().to_string();
            match prev {
                "songs" => self.songs.set_search(""),
                "favorites" => self.favorites.set_search(""),
                "albums" => self.albums.set_search(""),
                "artists" => self.artists.set_search(""),
                "genres" => self.genres.set_search(""),
                "folders" => self.folders.set_search(""),
                _ => {}
            }
            if prev != "home" {
                self.search_entry.set_text("");
            } else {
                self.search_entry.set_text(&text);
            }
        }
        self.content.set_visible_child_name(name);
        if let Some(idx) = PAGES.iter().position(|p| p.0 == name)
            && self.sidebar.selected() != idx as u32
        {
            self.sidebar.set_selected(idx as u32);
        }
        self.update_header();
        self.update_empty();
    }

    fn navigate(self: &Rc<Self>, nav: Nav) {
        let ctx = self.ctx.clone();
        match nav {
            Nav::Page(name) => {
                if self.current.get() == name
                    && let Some(n) = self.current_nav()
                {
                    n.pop_to_tag("root");
                }
                self.show_page(name);
                if name == "songs" {
                    self.songs.scroll_to_current(&ctx);
                }
            }
            Nav::Album(key) => {
                if let Some(a) = ctx.library.album(&key) {
                    self.show_page("albums");
                    self.albums.push(collections::album_page(&ctx, &a));
                }
            }
            Nav::Artist(name) => {
                if let Some(a) = ctx.library.artist(&name) {
                    self.show_page("artists");
                    self.artists.push(collections::artist_page(&ctx, &a));
                }
            }
            Nav::Genre(name) => {
                if let Some(g) = ctx.library.genre(&name) {
                    self.show_page("genres");
                    self.genres.push(collections::genre_page(&ctx, &g));
                }
            }
            Nav::Folder(path) => {
                if let Some(f) = ctx.library.folder(&path) {
                    self.show_page("folders");
                    self.folders.push(collections::folder_page(&ctx, &f));
                }
            }
            Nav::Playlist(id) => {
                self.show_page("playlists");
                self.playlists.open(&ctx, id);
                if let Some(pos) = self.playlist_ids.borrow().iter().position(|x| *x == id) {
                    self.sidebar.set_selected((PAGES.len() + pos) as u32);
                }
            }
            Nav::NowPlaying(show) => {
                if show && ctx.player.current().is_none() {
                    return;
                }
                self.view_stack
                    .set_visible_child_name(if show { "now" } else { "library" });
            }
        }
        self.update_header();
    }

    fn rebuild_playlists(&self) {
        self.playlist_section.remove_all();
        let lists = self.ctx.library.playlists.borrow().clone();
        for p in &lists {
            self.playlist_section.append(
                adw::SidebarItem::builder()
                    .title(&p.name)
                    .icon_name("umusic-playlist-symbolic")
                    .build(),
            );
        }
        *self.playlist_ids.borrow_mut() = lists.iter().map(|p| p.id).collect();
        self.update_header();
    }

    fn update_accent(&self) {
        let ctx = &self.ctx;
        let color = if ctx.settings.borrow().dynamic_colors {
            ctx.player
                .current()
                .map(|t| ctx.library.cover_for(&t))
                .and_then(|k| ctx.library.color_for(&k))
        } else {
            None
        };
        let css = color
            .and_then(|c| hex_to_rgb(&c))
            .and_then(|(r, g, b)| {
                let (h, s, l) = rgb_to_hsl(r, g, b);
                if s < 0.14 || !(0.08..=0.95).contains(&l) {
                    return None;
                }
                let accent = hsl_to_hex(h, s.clamp(0.45, 0.85), l.clamp(0.42, 0.56));
                let deep = hsl_to_hex(h, s.clamp(0.35, 0.8), l.clamp(0.22, 0.32));
                Some(format!(
                    ":root {{ --accent-bg-color: {accent}; }}\n\
                     .np-scrim {{ background-image: linear-gradient(160deg, alpha({accent}, 0.42), alpha({deep}, 0.30) 45%, alpha(@window_bg_color, 0.55)); }}\n\
                     .player-bar {{ background-image: linear-gradient(90deg, alpha({accent}, 0.10), alpha({accent}, 0.02)); }}"
                ))
            })
            .unwrap_or_default();
        self.dyn_css.load_from_string(&css);
    }

    fn notify_track(&self) {
        let ctx = &self.ctx;
        if !ctx.settings.borrow().notifications || self.window.is_active() {
            return;
        }
        let Some(t) = ctx.player.current() else { return };
        let n = gio::Notification::new(&t.title);
        n.set_body(Some(&t.subtitle()));
        let key = ctx.library.cover_for(&t);
        let path = util::cover_path(&key, true);
        if !key.is_empty() && path.exists() {
            n.set_icon(&gio::FileIcon::new(&gio::File::for_path(path)));
        } else {
            n.set_icon(&gio::ThemedIcon::new(util::APP_ID));
        }
        ctx.app.send_notification(Some("now-playing"), &n);
    }

    pub fn present(&self) {
        self.window.present();
    }
}

fn widgets_label(text: &str, classes: &[&str]) -> gtk::Label {
    crate::ui::widgets::label(text, classes)
}

