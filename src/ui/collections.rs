use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::config::AlbumSort;
use crate::ctx::{Ctx, Event, Nav};
use crate::library::{Album, Artist, Folder, Genre, Track, obj};
use crate::ui::track_list::{self, Kind, TrackList};
use crate::ui::widgets::{self, CoverView};
use crate::util;

pub struct Card {
    pub root: gtk::Box,
    cover: Rc<CoverView>,
    title: gtk::Label,
    subtitle: gtk::Label,
    play: gtk::Button,
    tracks: RefCell<Vec<Rc<Track>>>,
}

impl Card {
    pub fn new(ctx: &Rc<Ctx>, size: i32, round: bool, icon: &str) -> Rc<Self> {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .css_classes(["card-tile"])
            .halign(gtk::Align::Center)
            .build();
        let cover = CoverView::new(size, true, icon);
        if round {
            cover.root.add_css_class("circular");
            root.add_css_class("round");
        }
        let overlay = gtk::Overlay::builder().child(&cover.root).build();
        let play = gtk::Button::builder()
            .icon_name("media-playback-start-symbolic")
            .tooltip_text("Play")
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .margin_end(if round { 10 } else { 8 })
            .margin_bottom(if round { 10 } else { 8 })
            .css_classes(["circular", "suggested-action", "card-play"])
            .build();
        overlay.add_overlay(&play);
        let title = widgets::label("", &["card-title"]);
        let subtitle = widgets::label("", &["dim-label", "caption"]);
        title.set_max_width_chars(1);
        subtitle.set_max_width_chars(1);
        title.set_size_request(size, -1);
        subtitle.set_size_request(size, -1);
        if round {
            title.set_xalign(0.5);
            subtitle.set_xalign(0.5);
        }
        root.append(&overlay);
        root.append(&title);
        root.append(&subtitle);
        let card = Rc::new(Self {
            root,
            cover,
            title,
            subtitle,
            play,
            tracks: RefCell::new(Vec::new()),
        });
        let w = Rc::downgrade(&card);
        let c = ctx.clone();
        card.play.connect_clicked(move |_| {
            if let Some(card) = w.upgrade() {
                let t = card.tracks.borrow().clone();
                c.play_tracks(&t, Some(0));
            }
        });
        card
    }

    pub fn bind(self: &Rc<Self>, ctx: &Ctx, cover: &str, seed: &str, title: &str, subtitle: &str, tracks: Vec<Rc<Track>>) {
        self.cover.set(ctx, cover, seed);
        self.title.set_label(title);
        self.title.set_tooltip_text(Some(title));
        self.subtitle.set_label(subtitle);
        *self.tracks.borrow_mut() = tracks;
    }
}

pub type Keep = Rc<dyn std::any::Any>;

pub fn album_card(ctx: &Rc<Ctx>, album: &Rc<Album>, size: i32) -> Rc<Card> {
    let card = Card::new(ctx, size, false, "umusic-album-symbolic");
    card.bind(ctx, &album.cover, &album.key, &album.title, &album.artist, album.tracks.clone());
    let click = gtk::GestureClick::new();
    let c = ctx.clone();
    let key = album.key.clone();
    click.connect_released(move |g, _, _, _| {
        if g.current_button() == 1 {
            c.navigate(Nav::Album(key.clone()));
        }
    });
    card.root.add_controller(click);
    card.root.add_css_class("activatable");
    card
}

#[allow(clippy::too_many_arguments)]
pub fn detail_header(
    ctx: &Rc<Ctx>,
    cover: &gtk::Widget,
    kicker: &str,
    title: &str,
    link: Option<(String, Nav)>,
    meta: &str,
    tracks: Rc<dyn Fn() -> Vec<Rc<Track>>>,
    extra: &[gtk::Widget],
) -> gtk::Box {
    let header = gtk::Box::builder()
        .spacing(24)
        .css_classes(["detail-header"])
        .build();
    header.append(cover);
    let info = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .spacing(6)
        .hexpand(true)
        .build();
    info.append(&widgets::label(&kicker.to_uppercase(), &["kicker"]));
    let t = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .wrap(true)
        .lines(2)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["detail-title"])
        .build();
    info.append(&t);
    if let Some((text, nav)) = link {
        let b = gtk::Button::builder()
            .label(&text)
            .halign(gtk::Align::Start)
            .css_classes(["flat", "link-button"])
            .build();
        let c = ctx.clone();
        b.connect_clicked(move |_| c.navigate(nav.clone()));
        info.append(&b);
    }
    info.append(&widgets::label(meta, &["dim-label"]));
    let buttons = gtk::Box::builder().spacing(8).margin_top(10).build();
    let play = widgets::pill("Play", "media-playback-start-symbolic", true);
    let shuffle = widgets::pill("Shuffle", "media-playlist-shuffle-symbolic", false);
    let c = ctx.clone();
    let tr = tracks.clone();
    play.connect_clicked(move |_| {
        if c.player.shuffle() {
            c.player.set_shuffle(false);
        }
        c.play_tracks(&tr(), Some(0));
    });
    let c = ctx.clone();
    let tr = tracks.clone();
    shuffle.connect_clicked(move |_| c.shuffle_tracks(&tr()));
    buttons.append(&play);
    buttons.append(&shuffle);
    let more = widgets::icon_button("view-more-symbolic", "More");
    let c = ctx.clone();
    let tr = tracks.clone();
    more.connect_clicked(move |b| {
        track_list::track_menu(&c, tr(), b.upcast_ref(), None, Vec::new());
    });
    for w in extra {
        buttons.append(w);
    }
    buttons.append(&more);
    info.append(&buttons);
    header.append(&info);
    header
}

fn list_store(tracks: &[Rc<Track>], ctx: &Ctx) -> gio::ListStore {
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let objs: Vec<glib::BoxedAnyObject> = tracks.iter().map(|t| ctx.library.track_object(t)).collect();
    store.splice(0, 0, &objs);
    store
}

pub struct DetailPage {
    pub page: adw::NavigationPage,
    pub list: Rc<TrackList>,
    pub keep: Vec<Keep>,
}

fn detail_page(title: &str, tag: &str, header: gtk::Box, list: Rc<TrackList>, keep: Vec<Keep>) -> DetailPage {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let clamp = adw::Clamp::builder()
        .maximum_size(1100)
        .tightening_threshold(900)
        .child(&header)
        .build();
    content.append(&clamp);
    content.append(&list.root);
    let page = adw::NavigationPage::builder()
        .title(title)
        .tag(tag)
        .child(&content)
        .build();
    DetailPage { page, list, keep }
}

pub fn album_page(ctx: &Rc<Ctx>, album: &Rc<Album>) -> DetailPage {
    let cover = CoverView::new(200, true, "umusic-album-symbolic");
    cover.set(ctx, &album.cover, &album.key);
    cover.root.add_css_class("shadowed");
    let mut meta = Vec::new();
    if album.year > 0 {
        meta.push(album.year.to_string());
    }
    meta.push(util::plural(album.tracks.len(), "song", "songs"));
    meta.push(util::fmt_long(album.duration));
    let store = list_store(&album.tracks, ctx);
    let list = TrackList::new(ctx, &store, Kind::Album, None);
    let l = list.clone();
    let header = detail_header(
        ctx,
        cover.root.upcast_ref(),
        "Album",
        &album.title,
        Some((album.artist.clone(), Nav::Artist(album.artist.clone()))),
        &meta.join(" · "),
        Rc::new(move || l.tracks()),
        &[],
    );
    detail_page(&album.title, &format!("album:{}", album.key), header, list, vec![cover])
}

pub fn artist_page(ctx: &Rc<Ctx>, artist: &Rc<Artist>) -> DetailPage {
    let cover = CoverView::new(180, true, "umusic-artist-symbolic");
    cover.root.add_css_class("circular");
    cover.root.add_css_class("shadowed");
    cover.set(ctx, &artist.cover, &artist.name);
    let meta = format!(
        "{} · {}",
        util::plural(artist.albums.len(), "album", "albums"),
        util::plural(artist.tracks.len(), "song", "songs")
    );
    let mut sorted = artist.tracks.clone();
    sorted.sort_by(|a, b| track_list::sort_cmp(a, b, crate::config::SongSort::Album));
    let store = list_store(&sorted, ctx);
    let list = TrackList::new(ctx, &store, Kind::Songs, None);
    list.set_sort(crate::config::SongSort::Album, false);
    let l = list.clone();
    let header = detail_header(
        ctx,
        cover.root.upcast_ref(),
        "Artist",
        &artist.name,
        None,
        &meta,
        Rc::new(move || l.tracks()),
        &[],
    );
    let mut page = detail_page(&artist.name, &format!("artist:{}", artist.name), header, list, vec![cover]);
    if artist.albums.len() > 1
        && let Some(content) = page.page.child().and_downcast::<gtk::Box>()
    {
        let row = gtk::Box::builder().spacing(18).build();
        for a in artist.albums.iter().take(24) {
            let card = album_card(ctx, a, 128);
            row.append(&card.root);
            page.keep.push(card);
        }
        let scroller = gtk::ScrolledWindow::builder()
            .child(&row)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .css_classes(["shelf"])
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(1100)
            .tightening_threshold(900)
            .child(&scroller)
            .build();
        if let Some(first) = content.first_child() {
            content.insert_child_after(&clamp, Some(&first));
        }
    }
    page
}

pub fn genre_page(ctx: &Rc<Ctx>, genre: &Rc<Genre>) -> DetailPage {
    let tile = gtk::Box::builder()
        .css_classes(["genre-art", &util::color_class(&genre.name)])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .overflow(gtk::Overflow::Hidden)
        .build();
    tile.set_size_request(180, 180);
    let glyph = gtk::Image::builder()
        .icon_name("umusic-genre-symbolic")
        .pixel_size(72)
        .hexpand(true)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    tile.append(&glyph);
    let total: f64 = genre.tracks.iter().map(|t| t.duration).sum();
    let meta = format!(
        "{} · {}",
        util::plural(genre.tracks.len(), "song", "songs"),
        util::fmt_long(total)
    );
    let store = list_store(&genre.tracks, ctx);
    let list = TrackList::new(ctx, &store, Kind::Songs, None);
    list.set_sort(crate::config::SongSort::Artist, false);
    let l = list.clone();
    let header = detail_header(
        ctx,
        tile.upcast_ref(),
        "Genre",
        &genre.name,
        None,
        &meta,
        Rc::new(move || l.tracks()),
        &[],
    );
    detail_page(&genre.name, &format!("genre:{}", genre.name), header, list, Vec::new())
}

pub fn folder_page(ctx: &Rc<Ctx>, folder: &Rc<Folder>) -> DetailPage {
    let cover = CoverView::new(180, true, "folder-music-symbolic");
    cover.root.add_css_class("shadowed");
    cover.set(ctx, &folder.cover, &folder.path);
    let total: f64 = folder.tracks.iter().map(|t| t.duration).sum();
    let meta = format!(
        "{} · {}",
        util::plural(folder.tracks.len(), "song", "songs"),
        util::fmt_long(total)
    );
    let mut sorted = folder.tracks.clone();
    sorted.sort_by(|a, b| {
        a.path.to_lowercase().cmp(&b.path.to_lowercase())
    });
    let store = list_store(&sorted, ctx);
    let list = TrackList::new(ctx, &store, Kind::Songs, None);
    list.set_sort(crate::config::SongSort::Title, false);
    let open = widgets::icon_button("folder-open-symbolic", "Open Folder");
    let path = folder.path.clone();
    let c = ctx.clone();
    open.connect_clicked(move |_| {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&path)));
        launcher.launch(c.window().as_ref(), None::<&gio::Cancellable>, |_| {});
    });
    let l = list.clone();
    let header = detail_header(
        ctx,
        cover.root.upcast_ref(),
        &folder.path,
        &folder.name,
        None,
        &meta,
        Rc::new(move || l.tracks()),
        &[open.upcast()],
    );
    detail_page(&folder.name, &format!("folder:{}", folder.path), header, list, vec![cover])
}

pub struct GridView {
    pub nav: adw::NavigationView,
    pub grid: gtk::GridView,
    filter: gtk::CustomFilter,
    sorter: gtk::CustomSorter,
    pub model: gtk::SortListModel,
    search: Rc<RefCell<Vec<String>>>,
    pub album_sort: Rc<Cell<(AlbumSort, bool)>>,
    pub stack: gtk::Stack,
    pub current: RefCell<Option<DetailPage>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GridKind {
    Albums,
    Artists,
    Genres,
}

fn search_text(kind: GridKind, o: &glib::Object) -> String {
    match kind {
        GridKind::Albums => obj::<Rc<Album>>(o).search.clone(),
        GridKind::Artists => obj::<Rc<Artist>>(o).search.clone(),
        GridKind::Genres => obj::<Rc<Genre>>(o).name.to_lowercase(),
    }
}

impl GridView {
    pub fn new(ctx: &Rc<Ctx>, kind: GridKind, title: &str, empty_icon: &str, empty_title: &str) -> Rc<Self> {
        let store = match kind {
            GridKind::Albums => ctx.library.album_store.clone(),
            GridKind::Artists => ctx.library.artist_store.clone(),
            GridKind::Genres => ctx.library.genre_store.clone(),
        };
        let search: Rc<RefCell<Vec<String>>> = Rc::default();
        let s = search.clone();
        let filter = gtk::CustomFilter::new(move |o| {
            let terms = s.borrow();
            if terms.is_empty() {
                return true;
            }
            let text = search_text(kind, o);
            terms.iter().all(|t| text.contains(t.as_str()))
        });
        let album_sort = Rc::new(Cell::new((AlbumSort::Title, false)));
        let st = album_sort.clone();
        let sorter = gtk::CustomSorter::new(move |a, b| {
            if kind != GridKind::Albums {
                return gtk::Ordering::Equal;
            }
            let (key, desc) = st.get();
            let x: Rc<Album> = obj(a);
            let y: Rc<Album> = obj(b);
            let o = match key {
                AlbumSort::Title => x.title.to_lowercase().cmp(&y.title.to_lowercase()),
                AlbumSort::Artist => x
                    .artist
                    .to_lowercase()
                    .cmp(&y.artist.to_lowercase())
                    .then(x.year.cmp(&y.year)),
                AlbumSort::Year => y.year.cmp(&x.year),
                AlbumSort::Added => y.added_at.cmp(&x.added_at),
            };
            (if desc { o.reverse() } else { o }).into()
        });
        let fm = gtk::FilterListModel::new(Some(store), Some(filter.clone()));
        let model = gtk::SortListModel::new(Some(fm), Some(sorter.clone()));
        let selection = gtk::NoSelection::new(Some(model.clone()));
        let factory = gtk::SignalListItemFactory::new();
        let c = ctx.clone();
        factory.connect_setup(move |_, item| {
            let Some(li) = item.downcast_ref::<gtk::ListItem>() else { return };
            match kind {
                GridKind::Genres => {
                    let tile = GenreTile::new(&c);
                    li.set_child(Some(&tile.root));
                    let c2 = c.clone();
                    li.connect_item_notify(move |li| {
                        if let Some(o) = li.item() {
                            tile.bind(&c2, &obj::<Rc<Genre>>(&o));
                        }
                    });
                }
                _ => {
                    let round = kind == GridKind::Artists;
                    let card = Card::new(
                        &c,
                        if round { 160 } else { 176 },
                        round,
                        if round { "umusic-artist-symbolic" } else { "umusic-album-symbolic" },
                    );
                    li.set_child(Some(&card.root));
                    let c2 = c.clone();
                    li.connect_item_notify(move |li| {
                        let Some(o) = li.item() else { return };
                        if round {
                            let a: Rc<Artist> = obj(&o);
                            card.bind(
                                &c2,
                                &a.cover,
                                &a.name,
                                &a.name,
                                &util::plural(a.tracks.len(), "song", "songs"),
                                a.tracks.clone(),
                            );
                        } else {
                            let a: Rc<Album> = obj(&o);
                            let sub = if a.year > 0 {
                                format!("{} · {}", a.artist, a.year)
                            } else {
                                a.artist.clone()
                            };
                            card.bind(&c2, &a.cover, &a.key, &a.title, &sub, a.tracks.clone());
                        }
                    });
                }
            }
        });
        let grid = gtk::GridView::builder()
            .model(&selection)
            .factory(&factory)
            .single_click_activate(true)
            .max_columns(16)
            .min_columns(2)
            .css_classes(["card-grid"])
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&grid)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let empty = adw::StatusPage::builder()
            .icon_name(empty_icon)
            .title(empty_title)
            .description("Songs will appear here once your library is scanned")
            .build();
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        stack.add_named(&scroller, Some("grid"));
        stack.add_named(&empty, Some("empty"));
        let root_page = adw::NavigationPage::builder()
            .title(title)
            .tag("root")
            .child(&stack)
            .build();
        let nav = adw::NavigationView::new();
        nav.add(&root_page);
        let view = Rc::new(Self {
            nav,
            grid,
            filter,
            sorter,
            model,
            search,
            album_sort,
            stack,
            current: RefCell::new(None),
        });
        let w = Rc::downgrade(&view);
        let c = ctx.clone();
        view.grid.connect_activate(move |_, pos| {
            let Some(v) = w.upgrade() else { return };
            let Some(o) = v.model.item(pos) else { return };
            let nav = match kind {
                GridKind::Albums => Nav::Album(obj::<Rc<Album>>(&o).key.clone()),
                GridKind::Artists => Nav::Artist(obj::<Rc<Artist>>(&o).name.clone()),
                GridKind::Genres => Nav::Genre(obj::<Rc<Genre>>(&o).name.clone()),
            };
            c.navigate(nav);
        });
        let w = Rc::downgrade(&view);
        ctx.subscribe(move |e| {
            let Some(v) = w.upgrade() else { return false };
            if let Event::LibraryChanged = e {
                v.update_empty();
            }
            true
        });
        view.update_empty();
        view
    }

    fn update_empty(&self) {
        let has = self.model.n_items() > 0 || !self.search.borrow().is_empty();
        self.stack
            .set_visible_child_name(if has { "grid" } else { "empty" });
    }

    pub fn set_search(&self, text: &str) {
        let terms: Vec<String> = text
            .to_lowercase()
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        *self.search.borrow_mut() = terms;
        self.filter.changed(gtk::FilterChange::Different);
        if let Some(d) = self.current.borrow().as_ref() {
            d.list.set_search(text);
        }
        self.update_empty();
    }

    pub fn set_album_sort(&self, key: AlbumSort, desc: bool) {
        self.album_sort.set((key, desc));
        self.sorter.changed(gtk::SorterChange::Different);
    }

    pub fn push(&self, page: DetailPage) {
        self.nav.pop_to_tag("root");
        self.nav.push(&page.page);
        *self.current.borrow_mut() = Some(page);
    }
}

pub struct GenreTile {
    pub root: gtk::Overlay,
    bg: gtk::Box,
    name: gtk::Label,
    count: gtk::Label,
    covers: Vec<Rc<CoverView>>,
    tint: RefCell<String>,
}

impl GenreTile {
    pub fn new(_ctx: &Rc<Ctx>) -> Rc<Self> {
        let bg = gtk::Box::builder()
            .css_classes(["genre-tile"])
            .build();
        bg.set_size_request(220, 128);
        let root = gtk::Overlay::builder()
            .child(&bg)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["genre-tile-wrap"])
            .halign(gtk::Align::Center)
            .build();
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::End)
            .halign(gtk::Align::Start)
            .margin_start(16)
            .margin_bottom(14)
            .spacing(2)
            .build();
        let name = widgets::label("", &["genre-name"]);
        name.set_max_width_chars(14);
        let count = widgets::label("", &["genre-count"]);
        texts.append(&name);
        texts.append(&count);
        root.add_overlay(&texts);
        let stack_box = gtk::Box::builder()
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(14)
            .margin_end(14)
            .spacing(0)
            .css_classes(["genre-covers"])
            .build();
        let mut covers = Vec::new();
        for _ in 0..2 {
            let cv = CoverView::new(54, false, "umusic-note-symbolic");
            cv.root.add_css_class("genre-cover");
            stack_box.append(&cv.root);
            covers.push(cv);
        }
        root.add_overlay(&stack_box);
        Rc::new(Self {
            root,
            bg,
            name,
            count,
            covers,
            tint: RefCell::new(String::new()),
        })
    }

    pub fn bind(&self, ctx: &Ctx, g: &Rc<Genre>) {
        let class = util::color_class(&g.name);
        let old = self.tint.replace(class.clone());
        if !old.is_empty() {
            self.bg.remove_css_class(&old);
        }
        self.bg.add_css_class(&class);
        self.name.set_label(&g.name);
        self.count
            .set_label(&util::plural(g.tracks.len(), "song", "songs"));
        for (i, cv) in self.covers.iter().enumerate() {
            match g.covers.get(i) {
                Some(k) => {
                    cv.root.set_visible(true);
                    cv.set(ctx, k, k);
                }
                None => cv.root.set_visible(false),
            }
        }
    }
}

pub struct FoldersView {
    pub nav: adw::NavigationView,
    filter: gtk::CustomFilter,
    search: Rc<RefCell<Vec<String>>>,
    pub current: RefCell<Option<DetailPage>>,
    pub model: gtk::FilterListModel,
}

impl FoldersView {
    pub fn new(ctx: &Rc<Ctx>) -> Rc<Self> {
        let search: Rc<RefCell<Vec<String>>> = Rc::default();
        let s = search.clone();
        let filter = gtk::CustomFilter::new(move |o| {
            let f: Rc<Folder> = obj(o);
            let text = f.path.to_lowercase();
            s.borrow().iter().all(|t| text.contains(t.as_str()))
        });
        let model = gtk::FilterListModel::new(Some(ctx.library.folder_store.clone()), Some(filter.clone()));
        let factory = gtk::SignalListItemFactory::new();
        let c = ctx.clone();
        factory.connect_setup(move |_, item| {
            let Some(li) = item.downcast_ref::<gtk::ListItem>() else { return };
            let row = gtk::Box::builder()
                .spacing(14)
                .css_classes(["folder-row"])
                .build();
            let cover = CoverView::new(48, false, "folder-music-symbolic");
            let texts = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .valign(gtk::Align::Center)
                .hexpand(true)
                .spacing(2)
                .build();
            let name = widgets::label("", &["track-title"]);
            let path = widgets::label("", &["dim-label", "caption"]);
            path.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            texts.append(&name);
            texts.append(&path);
            let count = gtk::Label::builder()
                .css_classes(["dim-label", "caption", "count-pill"])
                .valign(gtk::Align::Center)
                .build();
            let arrow = gtk::Image::from_icon_name("go-next-symbolic");
            arrow.add_css_class("dim-label");
            row.append(&cover.root);
            row.append(&texts);
            row.append(&count);
            row.append(&arrow);
            li.set_child(Some(&row));
            let c2 = c.clone();
            li.connect_item_notify(move |li| {
                let Some(o) = li.item() else { return };
                let f: Rc<Folder> = obj(&o);
                name.set_label(&f.name);
                path.set_label(&f.path);
                count.set_label(&util::fmt_count(f.tracks.len()));
                cover.set(&c2, &f.cover, &f.path);
            });
        });
        let selection = gtk::NoSelection::new(Some(model.clone()));
        let list = gtk::ListView::builder()
            .model(&selection)
            .factory(&factory)
            .single_click_activate(true)
            .css_classes(["track-list", "folder-list"])
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(1000)
            .child(&list)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let root_page = adw::NavigationPage::builder()
            .title("Folders")
            .tag("root")
            .child(&scroller)
            .build();
        let nav = adw::NavigationView::new();
        nav.add(&root_page);
        let view = Rc::new(Self {
            nav,
            filter,
            search,
            current: RefCell::new(None),
            model,
        });
        let w = Rc::downgrade(&view);
        let c = ctx.clone();
        list.connect_activate(move |_, pos| {
            let Some(v) = w.upgrade() else { return };
            if let Some(o) = v.model.item(pos) {
                c.navigate(Nav::Folder(obj::<Rc<Folder>>(&o).path.clone()));
            }
        });
        view
    }

    pub fn set_search(&self, text: &str) {
        *self.search.borrow_mut() = text
            .to_lowercase()
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        self.filter.changed(gtk::FilterChange::Different);
        if let Some(d) = self.current.borrow().as_ref() {
            d.list.set_search(text);
        }
    }

    pub fn push(&self, page: DetailPage) {
        self.nav.pop_to_tag("root");
        self.nav.push(&page.page);
        *self.current.borrow_mut() = Some(page);
    }
}
