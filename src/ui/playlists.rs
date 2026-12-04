use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

use crate::ctx::{Ctx, Event, Nav};
use crate::library::Track;
use crate::ui::collections::{self, DetailPage, Keep};
use crate::ui::dialogs;
use crate::ui::track_list::{Kind, TrackList};
use crate::ui::widgets::{self, CoverView};
use crate::util;

pub struct PlaylistsView {
    pub nav: adw::NavigationView,
    flow: gtk::FlowBox,
    stack: gtk::Stack,
    pub current: RefCell<Option<(i64, DetailPage)>>,
    keep: RefCell<Vec<Keep>>,
}

fn collage(ctx: &Rc<Ctx>, tracks: &[Rc<Track>], size: i32, seed: &str, keep: &mut Vec<Keep>) -> gtk::Widget {
    let mut keys: Vec<String> = Vec::new();
    for t in tracks {
        let k = ctx.library.cover_for(t);
        if !k.is_empty() && !keys.contains(&k) {
            keys.push(k);
            if keys.len() == 4 {
                break;
            }
        }
    }
    if keys.len() < 4 {
        let cv = CoverView::new(size, true, "umusic-playlist-symbolic");
        cv.set(ctx, keys.first().map(|s| s.as_str()).unwrap_or(""), seed);
        let root = cv.root.clone();
        keep.push(cv);
        return root.upcast();
    }
    let grid = gtk::Grid::builder()
        .css_classes(["cover", "collage"])
        .overflow(gtk::Overflow::Hidden)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let half = size / 2;
    for (i, k) in keys.iter().enumerate() {
        let cv = CoverView::new(half, size > 120, "umusic-note-symbolic");
        cv.root.remove_css_class("cover");
        cv.set(ctx, k, k);
        grid.attach(&cv.root, (i % 2) as i32, (i / 2) as i32, 1, 1);
        keep.push(cv);
    }
    grid.upcast()
}

impl PlaylistsView {
    pub fn new(ctx: &Rc<Ctx>) -> Rc<Self> {
        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(12)
            .min_children_per_line(2)
            .row_spacing(24)
            .column_spacing(24)
            .homogeneous(true)
            .valign(gtk::Align::Start)
            .css_classes(["playlist-flow"])
            .build();
        let header = gtk::Box::builder().spacing(12).css_classes(["page-intro"]).build();
        let intro = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .spacing(4)
            .build();
        intro.append(&widgets::label("Your Playlists", &["hero-title"]));
        intro.append(&widgets::label(
            "Collect songs for every mood and moment",
            &["dim-label"],
        ));
        let create = widgets::pill("New Playlist", "list-add-symbolic", true);
        let c = ctx.clone();
        create.connect_clicked(move |_| new_playlist(&c));
        header.append(&intro);
        header.append(&create);
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(24)
            .css_classes(["home"])
            .build();
        content.append(&header);
        content.append(&flow);
        let clamp = adw::Clamp::builder()
            .maximum_size(1400)
            .tightening_threshold(1100)
            .child(&content)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let create2 = widgets::pill("New Playlist", "list-add-symbolic", true);
        create2.set_halign(gtk::Align::Center);
        let c = ctx.clone();
        create2.connect_clicked(move |_| new_playlist(&c));
        let empty = adw::StatusPage::builder()
            .icon_name("umusic-playlist-symbolic")
            .title("No Playlists Yet")
            .description("Create a playlist, then add songs from any song's menu")
            .child(&create2)
            .build();
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        stack.add_named(&scroller, Some("list"));
        stack.add_named(&empty, Some("empty"));
        let root_page = adw::NavigationPage::builder()
            .title("Playlists")
            .tag("root")
            .child(&stack)
            .build();
        let nav = adw::NavigationView::new();
        nav.add(&root_page);
        let view = Rc::new(Self {
            nav,
            flow,
            stack,
            current: RefCell::new(None),
            keep: RefCell::new(Vec::new()),
        });
        let w = Rc::downgrade(&view);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(v) = w.upgrade() else { return false };
            if matches!(e, Event::PlaylistsChanged | Event::LibraryChanged) {
                v.rebuild(&c);
            }
            true
        });
        view.rebuild(ctx);
        view
    }

    pub fn rebuild(&self, ctx: &Rc<Ctx>) {
        while let Some(c) = self.flow.first_child() {
            self.flow.remove(&c);
        }
        let mut keep: Vec<Keep> = Vec::new();
        let lists = ctx.library.playlists.borrow().clone();
        self.stack
            .set_visible_child_name(if lists.is_empty() { "empty" } else { "list" });
        for p in &lists {
            let tracks = ctx.library.playlist_tracks(p.id);
            let card = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(8)
                .css_classes(["card-tile", "activatable"])
                .halign(gtk::Align::Center)
                .build();
            let art = collage(ctx, &tracks, 176, &p.name, &mut keep);
            let overlay = gtk::Overlay::builder().child(&art).build();
            let play = gtk::Button::builder()
                .icon_name("media-playback-start-symbolic")
                .halign(gtk::Align::End)
                .valign(gtk::Align::End)
                .margin_end(8)
                .margin_bottom(8)
                .css_classes(["circular", "suggested-action", "card-play"])
                .build();
            let c = ctx.clone();
            let tr = tracks.clone();
            play.connect_clicked(move |_| c.play_tracks(&tr, Some(0)));
            overlay.add_overlay(&play);
            card.append(&overlay);
            let title = widgets::label(&p.name, &["card-title"]);
            title.set_max_width_chars(1);
            title.set_size_request(176, -1);
            card.append(&title);
            let total: f64 = tracks.iter().map(|t| t.duration).sum();
            let sub = widgets::label(
                &format!(
                    "{} · {}",
                    util::plural(tracks.len(), "song", "songs"),
                    util::fmt_long(total)
                ),
                &["dim-label", "caption"],
            );
            sub.set_max_width_chars(1);
            card.append(&sub);
            let click = gtk::GestureClick::new();
            let c = ctx.clone();
            let id = p.id;
            click.connect_released(move |_, _, _, _| c.navigate(Nav::Playlist(id)));
            card.add_controller(click);
            self.flow.insert(&card, -1);
        }
        *self.keep.borrow_mut() = keep;
        let current_id = self.current.borrow().as_ref().map(|(id, _)| *id);
        if let Some(id) = current_id {
            if ctx.library.playlist(id).is_none() {
                self.nav.pop_to_tag("root");
                *self.current.borrow_mut() = None;
            } else if let Some((_, page)) = self.current.borrow().as_ref() {
                refill(ctx, &page.list, id);
            }
        }
    }

    pub fn open(&self, ctx: &Rc<Ctx>, id: i64) {
        let Some(p) = ctx.library.playlist(id) else { return };
        let tracks = ctx.library.playlist_tracks(id);
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let list = TrackList::new(ctx, &store, Kind::Playlist(id), None);
        refill(ctx, &list, id);
        let mut keep: Vec<Keep> = Vec::new();
        let art = collage(ctx, &tracks, 200, &p.name, &mut keep);
        art.add_css_class("shadowed");
        let total: f64 = tracks.iter().map(|t| t.duration).sum();
        let rename = widgets::icon_button("document-edit-symbolic", "Rename Playlist");
        let c = ctx.clone();
        let name = p.name.clone();
        rename.connect_clicked(move |_| {
            let c2 = c.clone();
            dialogs::prompt(&c, "Rename Playlist", &name, "Rename", move |n| {
                c2.rename_playlist(id, &n);
            });
        });
        let delete = widgets::icon_button("user-trash-symbolic", "Delete Playlist");
        let c = ctx.clone();
        let name = p.name.clone();
        delete.connect_clicked(move |_| {
            let c2 = c.clone();
            dialogs::confirm(
                &c,
                "Delete Playlist?",
                &format!("“{name}” will be deleted. The songs stay in your library."),
                "_Delete",
                move || c2.delete_playlist(id),
            );
        });
        let l = list.clone();
        let header = collections::detail_header(
            ctx,
            &art,
            "Playlist",
            &p.name,
            None,
            &format!(
                "{} · {}",
                util::plural(tracks.len(), "song", "songs"),
                util::fmt_long(total)
            ),
            Rc::new(move || l.tracks()),
            &[rename.upcast(), delete.upcast()],
        );
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(
            &adw::Clamp::builder()
                .maximum_size(1100)
                .tightening_threshold(900)
                .child(&header)
                .build(),
        );
        let empty = adw::StatusPage::builder()
            .icon_name("umusic-playlist-symbolic")
            .title("This Playlist Is Empty")
            .description("Use “Add to Playlist” in any song's menu")
            .vexpand(true)
            .build();
        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&list.root, Some("list"));
        stack.add_named(&empty, Some("empty"));
        let st = stack.clone();
        let l2 = list.clone();
        let update = move || {
            st.set_visible_child_name(if l2.base.n_items() > 0 { "list" } else { "empty" });
        };
        update();
        list.base.connect_items_changed(move |_, _, _, _| update());
        content.append(&stack);
        let page = adw::NavigationPage::builder()
            .title(&p.name)
            .tag(format!("playlist:{id}"))
            .child(&content)
            .build();
        self.nav.pop_to_tag("root");
        self.nav.push(&page);
        *self.current.borrow_mut() = Some((id, DetailPage { page, list, keep }));
    }

    pub fn set_search(&self, text: &str) {
        if let Some((_, d)) = self.current.borrow().as_ref() {
            d.list.set_search(text);
        }
    }
}

fn refill(ctx: &Ctx, list: &TrackList, id: i64) {
    let Some(store) = list.base.downcast_ref::<gio::ListStore>() else { return };
    let tracks = ctx.library.playlist_tracks(id);
    let objs: Vec<glib::BoxedAnyObject> = tracks.into_iter().map(glib::BoxedAnyObject::new).collect();
    store.splice(0, store.n_items(), &objs);
}

pub fn new_playlist(ctx: &Rc<Ctx>) {
    let c = ctx.clone();
    dialogs::prompt(ctx, "New Playlist", "", "Create", move |name| {
        if let Some(id) = c.create_playlist(&name, &[]) {
            c.navigate(Nav::Playlist(id));
        }
    });
}
