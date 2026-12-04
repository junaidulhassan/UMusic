use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::config::SongSort;
use crate::ctx::{Ctx, Event, Nav};
use crate::library::{Track, obj};
use crate::player::{PlayState, PlayerEvent};
use crate::ui::dialogs;
use crate::ui::widgets::{self, CoverView};
use crate::util;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Songs,
    Album,
    Playlist(i64),
    Queue,
}

pub type TrackPred = Rc<dyn Fn(&Track) -> bool>;
type RemoveHook = Box<dyn Fn(u32)>;
type ReorderHook = Box<dyn Fn(u32, u32)>;

pub struct RowHooks {
    pub activate: Box<dyn Fn(u32)>,
    pub remove: Option<RemoveHook>,
    pub reorder: Option<ReorderHook>,
}

pub struct TrackRow {
    pub root: gtk::Box,
    lead: gtk::Stack,
    cover: Rc<CoverView>,
    num: gtk::Label,
    indicator: gtk::Box,
    indicator_bg: gtk::Box,
    title: gtk::Label,
    subtitle: gtk::Label,
    album: gtk::Label,
    heart: gtk::Button,
    duration: gtk::Label,
    track: RefCell<Option<Rc<Track>>>,
    pos: Cell<u32>,
    ctx: Rc<Ctx>,
    kind: Kind,
    hooks: Rc<RowHooks>,
}

impl TrackRow {
    fn new(ctx: &Rc<Ctx>, kind: Kind, hooks: Rc<RowHooks>) -> Rc<Self> {
        let root = gtk::Box::builder()
            .spacing(12)
            .css_classes(["track-row"])
            .build();
        let lead = gtk::Stack::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let cover = CoverView::new(42, false, "umusic-note-symbolic");
        let num = gtk::Label::builder()
            .css_classes(["numeric", "dim-label", "track-num"])
            .width_chars(3)
            .build();
        lead.add_named(&cover.root, Some("cover"));
        lead.add_named(&num, Some("num"));
        lead.set_visible_child_name(if kind == Kind::Album { "num" } else { "cover" });
        let lead_overlay = gtk::Overlay::builder()
            .child(&lead)
            .css_classes(["track-lead"])
            .build();
        let indicator = widgets::playing_indicator();
        let indicator_bg = gtk::Box::builder()
            .css_classes(["indicator-bg"])
            .visible(false)
            .build();
        indicator.set_hexpand(true);
        indicator_bg.append(&indicator);
        if kind != Kind::Album {
            indicator_bg.add_css_class("on-cover");
        }
        lead_overlay.add_overlay(&indicator_bg);

        let title = widgets::label("", &["track-title"]);
        let subtitle = widgets::label("", &["dim-label", "caption", "track-sub"]);
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .spacing(2)
            .build();
        texts.append(&title);
        texts.append(&subtitle);

        let album = widgets::label("", &["dim-label", "track-album"]);
        album.set_width_chars(22);
        album.set_max_width_chars(22);
        album.set_visible(matches!(kind, Kind::Songs | Kind::Playlist(_)));

        let heart = widgets::icon_button("umusic-heart-outline-symbolic", "Add to Favorites");
        heart.add_css_class("heart");
        let duration = gtk::Label::builder()
            .css_classes(["numeric", "dim-label", "caption"])
            .width_chars(5)
            .xalign(1.0)
            .build();
        let more = widgets::icon_button("view-more-symbolic", "More");
        more.add_css_class("row-more");

        root.append(&lead_overlay);
        root.append(&texts);
        root.append(&album);
        root.append(&heart);
        root.append(&duration);
        root.append(&more);

        let row = Rc::new(Self {
            root,
            lead,
            cover,
            num,
            indicator,
            indicator_bg,
            title,
            subtitle,
            album,
            heart,
            duration,
            track: RefCell::new(None),
            pos: Cell::new(0),
            ctx: ctx.clone(),
            kind,
            hooks,
        });

        let w = Rc::downgrade(&row);
        row.heart.connect_clicked(move |btn| {
            let Some(r) = w.upgrade() else { return };
            let id = r.track.borrow().as_ref().map(|t| t.id);
            if let Some(id) = id {
                r.ctx.toggle_favorite(id);
                widgets::pop(btn);
            }
        });

        let w = Rc::downgrade(&row);
        more.connect_clicked(move |btn| {
            if let Some(r) = w.upgrade() {
                r.show_menu(btn.upcast_ref(), None);
            }
        });

        let click = gtk::GestureClick::builder().button(3).build();
        let w = Rc::downgrade(&row);
        click.connect_pressed(move |g, _, x, y| {
            if let Some(r) = w.upgrade() {
                g.set_state(gtk::EventSequenceState::Claimed);
                let root = r.root.clone();
                r.show_menu(root.upcast_ref(), Some((x, y)));
            }
        });
        row.root.add_controller(click);

        if row.hooks.reorder.is_some() {
            row.setup_dnd();
        }
        row
    }

    fn setup_dnd(self: &Rc<Self>) {
        let source = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .build();
        let w = Rc::downgrade(self);
        source.connect_prepare(move |_, _, _| {
            let r = w.upgrade()?;
            Some(gdk::ContentProvider::for_value(&(r.pos.get()).to_value()))
        });
        let w = Rc::downgrade(self);
        source.connect_drag_begin(move |src, _| {
            if let Some(r) = w.upgrade() {
                let paintable = gtk::WidgetPaintable::new(Some(&r.root));
                src.set_icon(Some(&paintable), 24, 24);
                r.root.add_css_class("dragging");
            }
        });
        let w = Rc::downgrade(self);
        source.connect_drag_end(move |_, _, _| {
            if let Some(r) = w.upgrade() {
                r.root.remove_css_class("dragging");
            }
        });
        self.root.add_controller(source);

        let target = gtk::DropTarget::new(glib::Type::U32, gdk::DragAction::MOVE);
        let w = Rc::downgrade(self);
        target.connect_enter(move |_, _, _| {
            if let Some(r) = w.upgrade() {
                r.root.add_css_class("drop-target");
            }
            gdk::DragAction::MOVE
        });
        let w = Rc::downgrade(self);
        target.connect_leave(move |_| {
            if let Some(r) = w.upgrade() {
                r.root.remove_css_class("drop-target");
            }
        });
        let w = Rc::downgrade(self);
        target.connect_drop(move |_, value, _, _| {
            let Some(r) = w.upgrade() else { return false };
            r.root.remove_css_class("drop-target");
            let Ok(from) = value.get::<u32>() else { return false };
            let to = r.pos.get();
            if from != to
                && let Some(f) = &r.hooks.reorder
            {
                f(from, to);
            }
            true
        });
        self.root.add_controller(target);
    }

    fn bind(self: &Rc<Self>, item: Option<glib::Object>, pos: u32) {
        self.pos.set(pos);
        let Some(item) = item else {
            *self.track.borrow_mut() = None;
            return;
        };
        let t: Rc<Track> = obj(&item);
        self.title.set_label(&t.title);
        self.title.set_tooltip_text(Some(&t.title));
        match self.kind {
            Kind::Album => {
                self.subtitle.set_label(&t.artist);
                self.num.set_label(&if t.track_no > 0 {
                    t.track_no.to_string()
                } else {
                    "–".into()
                });
            }
            _ => {
                self.subtitle.set_label(&t.artist);
                self.album.set_label(t.album_name());
                let key = self.ctx.library.cover_for(&t);
                self.cover.set(&self.ctx, &key, &t.album_key);
            }
        }
        self.duration.set_label(&util::fmt_time(t.duration));
        *self.track.borrow_mut() = Some(t);
        self.refresh();
    }

    pub fn refresh(self: &Rc<Self>) {
        let Some(t) = self.track.borrow().clone() else { return };
        if self.kind != Kind::Album {
            let key = self.ctx.library.cover_for(&t);
            self.cover.set(&self.ctx, &key, &t.album_key);
        }
        widgets::set_heart(&self.heart, t.favorite.get());
        let current = self.ctx.player.current().map(|c| c.id == t.id).unwrap_or(false)
            && self.kind != Kind::Queue;
        if current {
            self.root.add_css_class("playing");
            self.indicator_bg.set_visible(true);
            if self.kind == Kind::Album {
                self.lead.add_css_class("dimmed");
            }
            if self.ctx.player.state() == PlayState::Playing {
                self.indicator.remove_css_class("paused");
            } else {
                self.indicator.add_css_class("paused");
            }
        } else {
            self.root.remove_css_class("playing");
            self.indicator_bg.set_visible(false);
            self.lead.remove_css_class("dimmed");
        }
    }

    fn show_menu(self: &Rc<Self>, anchor: &gtk::Widget, at: Option<(f64, f64)>) {
        let Some(t) = self.track.borrow().clone() else { return };
        let pos = self.pos.get();
        let hooks = self.hooks.clone();
        let mut extra: Vec<(String, Box<dyn Fn()>)> = Vec::new();
        if hooks.remove.is_some() {
            let label = match self.kind {
                Kind::Queue => "Remove from Queue",
                _ => "Remove from Playlist",
            };
            let h = hooks.clone();
            extra.push((
                label.to_string(),
                Box::new(move || {
                    if let Some(r) = &h.remove {
                        r(pos);
                    }
                }),
            ));
        }
        track_menu(&self.ctx, vec![t], anchor, at, extra);
    }
}

pub fn track_menu(
    ctx: &Rc<Ctx>,
    tracks: Vec<Rc<Track>>,
    anchor: &gtk::Widget,
    at: Option<(f64, f64)>,
    extra: Vec<(String, Box<dyn Fn()>)>,
) {
    if tracks.is_empty() {
        return;
    }
    let ids: Vec<i64> = tracks.iter().map(|t| t.id).collect();
    let single = tracks.len() == 1;
    let first = tracks[0].clone();
    let group = gio::SimpleActionGroup::new();
    let add = |name: &str, f: Box<dyn Fn()>| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        group.add_action(&a);
    };

    let c = ctx.clone();
    let i = ids.clone();
    add("play-next", Box::new(move || {
        c.player.enqueue_next(&i);
        c.toast("Playing next");
    }));
    let c = ctx.clone();
    let i = ids.clone();
    add("add-queue", Box::new(move || {
        c.player.enqueue(&i);
        c.toast(&format!("Added {} to the queue", util::plural(i.len(), "song", "songs")));
    }));
    let c = ctx.clone();
    let i = ids.clone();
    add("new-playlist", Box::new(move || {
        let c2 = c.clone();
        let i2 = i.clone();
        dialogs::prompt(&c, "New Playlist", "", "Create", move |name| {
            c2.create_playlist(&name, &i2);
        });
    }));
    let playlist_action = gio::SimpleAction::new("add-playlist", Some(glib::VariantTy::INT64));
    let c = ctx.clone();
    let i = ids.clone();
    playlist_action.connect_activate(move |_, v| {
        if let Some(pid) = v.and_then(|v| v.get::<i64>()) {
            c.add_to_playlist(pid, &i);
        }
    });
    group.add_action(&playlist_action);
    let c = ctx.clone();
    let t = first.clone();
    add("go-album", Box::new(move || c.navigate(Nav::Album(t.album_key.clone()))));
    let c = ctx.clone();
    let t = first.clone();
    add("go-artist", Box::new(move || c.navigate(Nav::Artist(t.artist.clone()))));
    let c = ctx.clone();
    let t = first.clone();
    add("details", Box::new(move || dialogs::track_details(&c, &t)));
    let c = ctx.clone();
    let t = first.clone();
    add("open-folder", Box::new(move || c.open_folder(&t)));
    let c = ctx.clone();
    let i = ids.clone();
    add("remove-library", Box::new(move || c.remove_from_library(&i)));
    let c = ctx.clone();
    let ts = tracks.clone();
    add("trash", Box::new(move || dialogs::confirm_trash(&c, ts.clone())));
    let extra_names: Vec<String> = extra.iter().map(|(l, _)| l.clone()).collect();
    for (n, (_, f)) in extra.into_iter().enumerate() {
        add(&format!("extra{n}"), f);
    }

    let menu = gio::Menu::new();
    let s1 = gio::Menu::new();
    s1.append(Some("Play Next"), Some("row.play-next"));
    s1.append(Some("Add to Queue"), Some("row.add-queue"));
    menu.append_section(None, &s1);
    let pl = gio::Menu::new();
    let lists = gio::Menu::new();
    for p in ctx.library.playlists.borrow().iter() {
        let item = gio::MenuItem::new(Some(&p.name), None);
        item.set_action_and_target_value(Some("row.add-playlist"), Some(&p.id.to_variant()));
        lists.append_item(&item);
    }
    let newsec = gio::Menu::new();
    newsec.append(Some("New Playlist…"), Some("row.new-playlist"));
    lists.append_section(None, &newsec);
    pl.append_submenu(Some("Add to Playlist"), &lists);
    menu.append_section(None, &pl);
    if single {
        let s2 = gio::Menu::new();
        s2.append(Some("Go to Album"), Some("row.go-album"));
        s2.append(Some("Go to Artist"), Some("row.go-artist"));
        s2.append(Some("Song Details"), Some("row.details"));
        s2.append(Some("Open Containing Folder"), Some("row.open-folder"));
        menu.append_section(None, &s2);
    }
    let s3 = gio::Menu::new();
    for (n, label) in extra_names.iter().enumerate() {
        s3.append(Some(label), Some(&format!("row.extra{n}")));
    }
    let s4 = gio::Menu::new();
    s4.append(Some("Remove from Library"), Some("row.remove-library"));
    s4.append(Some("Move to Trash"), Some("row.trash"));
    menu.append_section(None, &s3);
    menu.append_section(None, &s4);

    anchor.insert_action_group("row", Some(&group));
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_parent(anchor);
    popover.set_has_arrow(at.is_none());
    if let Some((x, y)) = at {
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.set_halign(gtk::Align::Start);
    }
    popover.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    popover.popup();
}

pub struct TrackList {
    pub root: gtk::ScrolledWindow,
    pub view: gtk::ListView,
    pub base: gio::ListModel,
    filter: gtk::CustomFilter,
    sorter: gtk::CustomSorter,
    pub model: gtk::SortListModel,
    search: Rc<RefCell<Vec<String>>>,
    sort: Rc<Cell<(SongSort, bool)>>,
    rows: Rc<RefCell<Vec<Weak<TrackRow>>>>,
    pub kind: Kind,
}

pub fn sort_cmp(a: &Track, b: &Track, key: SongSort) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let text = |x: &str, y: &str| -> Ordering {
        x.to_lowercase().cmp(&y.to_lowercase())
    };
    match key {
        SongSort::Title => text(&a.title, &b.title),
        SongSort::Artist => text(&a.artist, &b.artist)
            .then(text(&a.album, &b.album))
            .then(a.disc_no.cmp(&b.disc_no))
            .then(a.track_no.cmp(&b.track_no)),
        SongSort::Album => text(&a.album, &b.album)
            .then(a.disc_no.cmp(&b.disc_no))
            .then(a.track_no.cmp(&b.track_no)),
        SongSort::Added => b.added_at.cmp(&a.added_at).then(text(&a.title, &b.title)),
        SongSort::Duration => a
            .duration
            .partial_cmp(&b.duration)
            .unwrap_or(Ordering::Equal),
        SongSort::Plays => b
            .play_count
            .get()
            .cmp(&a.play_count.get())
            .then(text(&a.title, &b.title)),
    }
}

impl TrackList {
    pub fn new(
        ctx: &Rc<Ctx>,
        base: &impl IsA<gio::ListModel>,
        kind: Kind,
        pred: Option<TrackPred>,
    ) -> Rc<Self> {
        let base: gio::ListModel = base.clone().upcast();
        let search: Rc<RefCell<Vec<String>>> = Rc::default();
        let sort = Rc::new(Cell::new((SongSort::Title, false)));

        let s = search.clone();
        let filter = gtk::CustomFilter::new(move |o| {
            let t: Rc<Track> = obj(o);
            if let Some(p) = &pred
                && !p(&t)
            {
                return false;
            }
            let terms = s.borrow();
            terms.iter().all(|term| t.search.contains(term.as_str()))
        });
        let st = sort.clone();
        let active = kind == Kind::Songs;
        let sorter = gtk::CustomSorter::new(move |a, b| {
            if !active {
                return gtk::Ordering::Equal;
            }
            let (key, desc) = st.get();
            let ta: Rc<Track> = obj(a);
            let tb: Rc<Track> = obj(b);
            let o = sort_cmp(&ta, &tb, key);
            let o = if desc { o.reverse() } else { o };
            o.into()
        });
        let filter_model = gtk::FilterListModel::new(Some(base.clone()), Some(filter.clone()));
        filter_model.set_incremental(false);
        let model = gtk::SortListModel::new(
            Some(filter_model),
            if active { Some(sorter.clone()) } else { None },
        );
        let selection = gtk::NoSelection::new(Some(model.clone()));
        let factory = gtk::SignalListItemFactory::new();
        let view = gtk::ListView::builder()
            .model(&selection)
            .factory(&factory)
            .single_click_activate(true)
            .css_classes(["track-list"])
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(1200)
            .tightening_threshold(1000)
            .child(&view)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();

        let list = Rc::new(Self {
            root,
            view,
            base,
            filter,
            sorter,
            model,
            search,
            sort,
            rows: Rc::default(),
            kind,
        });

        let hooks = Rc::new(list.make_hooks(ctx));
        let rows = list.rows.clone();
        let c = ctx.clone();
        factory.connect_setup(move |_, item| {
            let Some(li) = item.downcast_ref::<gtk::ListItem>() else { return };
            li.set_activatable(true);
            let row = TrackRow::new(&c, kind, hooks.clone());
            li.set_child(Some(&row.root));
            let r = row.clone();
            li.connect_item_notify(move |li| r.bind(li.item(), li.position()));
            let r = row.clone();
            li.connect_position_notify(move |li| r.pos.set(li.position()));
            let mut rs = rows.borrow_mut();
            rs.retain(|w| w.strong_count() > 0);
            rs.push(Rc::downgrade(&row));
        });

        let w = Rc::downgrade(&list);
        let hooks2 = list.make_hooks(ctx);
        list.view.connect_activate(move |_, pos| {
            if w.upgrade().is_some() {
                (hooks2.activate)(pos);
            }
        });

        let w = Rc::downgrade(&list);
        ctx.subscribe(move |e| {
            let Some(l) = w.upgrade() else { return false };
            match e {
                Event::Player(PlayerEvent::TrackChanged | PlayerEvent::StateChanged)
                | Event::FavoriteChanged
                | Event::LibraryChanged => l.refresh_rows(),
                _ => {}
            }
            true
        });
        list
    }

    fn make_hooks(self: &Rc<Self>, ctx: &Rc<Ctx>) -> RowHooks {
        let w = Rc::downgrade(self);
        let c = ctx.clone();
        let kind = self.kind;
        let activate: Box<dyn Fn(u32)> = Box::new(move |pos| {
            let Some(l) = w.upgrade() else { return };
            match kind {
                Kind::Queue => {
                    let start = c.player.queue.borrow().index.map(|i| i + 1).unwrap_or(0);
                    if let Some(b) = l.base_index(pos) {
                        c.player.play_index(start + b);
                    }
                }
                _ => {
                    let tracks = l.tracks();
                    c.play_tracks(&tracks, Some(pos as usize));
                }
            }
        });
        let (remove, reorder): (Option<RemoveHook>, Option<ReorderHook>) = match kind {
            Kind::Playlist(pid) => {
                let w1 = Rc::downgrade(self);
                let c1 = ctx.clone();
                let w2 = Rc::downgrade(self);
                let c2 = ctx.clone();
                (
                    Some(Box::new(move |pos| {
                        if let Some(l) = w1.upgrade()
                            && let Some(b) = l.base_index(pos)
                        {
                            c1.remove_from_playlist(pid, b);
                        }
                    })),
                    Some(Box::new(move |from, to| {
                        if let Some(l) = w2.upgrade()
                            && l.search.borrow().is_empty()
                        {
                            c2.move_in_playlist(pid, from as usize, to as usize);
                        }
                    })),
                )
            }
            Kind::Queue => {
                let w1 = Rc::downgrade(self);
                let c1 = ctx.clone();
                let w2 = Rc::downgrade(self);
                let c2 = ctx.clone();
                (
                    Some(Box::new(move |pos| {
                        if let Some(l) = w1.upgrade()
                            && let Some(b) = l.base_index(pos)
                        {
                            let start = c1.player.queue.borrow().index.map(|i| i + 1).unwrap_or(0);
                            c1.player.remove_from_queue(start + b);
                        }
                    })),
                    Some(Box::new(move |from, to| {
                        if w2.upgrade().is_some() {
                            let start = c2.player.queue.borrow().index.map(|i| i + 1).unwrap_or(0);
                            c2.player
                                .move_in_queue(start + from as usize, start + to as usize);
                        }
                    })),
                )
            }
            _ => (None, None),
        };
        RowHooks {
            activate,
            remove,
            reorder,
        }
    }

    pub fn base_index(&self, pos: u32) -> Option<usize> {
        let item = self.model.item(pos)?;
        (0..self.base.n_items()).find_map(|i| {
            let o = self.base.item(i)?;
            if o.as_ptr() == item.as_ptr() {
                Some(i as usize)
            } else {
                None
            }
        })
    }

    pub fn tracks(&self) -> Vec<Rc<Track>> {
        (0..self.model.n_items())
            .filter_map(|i| self.model.item(i))
            .map(|o| obj::<Rc<Track>>(&o))
            .collect()
    }

    pub fn count(&self) -> u32 {
        self.model.n_items()
    }

    pub fn set_search(&self, text: &str) {
        let terms: Vec<String> = text
            .to_lowercase()
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        if *self.search.borrow() == terms {
            return;
        }
        *self.search.borrow_mut() = terms;
        self.filter.changed(gtk::FilterChange::Different);
    }

    pub fn refilter(&self) {
        self.filter.changed(gtk::FilterChange::Different);
    }

    pub fn set_sort(&self, key: SongSort, desc: bool) {
        self.sort.set((key, desc));
        self.sorter.changed(gtk::SorterChange::Different);
    }

    pub fn refresh_rows(&self) {
        for r in self.rows.borrow().iter() {
            if let Some(r) = r.upgrade() {
                r.refresh();
            }
        }
    }

    pub fn scroll_to_current(&self, ctx: &Ctx) {
        let Some(cur) = ctx.player.current() else { return };
        for i in 0..self.model.n_items() {
            if let Some(o) = self.model.item(i)
                && obj::<Rc<Track>>(&o).id == cur.id
            {
                self.view
                    .scroll_to(i, gtk::ListScrollFlags::FOCUS, None::<gtk::ScrollInfo>);
                break;
            }
        }
    }
}
