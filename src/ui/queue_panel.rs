use adw::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;

use crate::ctx::{Ctx, Event};
use crate::player::PlayerEvent;
use crate::ui::track_list::{Kind, TrackList};
use crate::ui::widgets::{self, CoverView};
use crate::util;

pub struct QueuePanel {
    pub root: gtk::Box,
    store: gio::ListStore,
    list: Rc<TrackList>,
    cover: Rc<CoverView>,
    title: gtk::Label,
    artist: gtk::Label,
    count: gtk::Label,
    stack: gtk::Stack,
    indicator: gtk::Box,
}

impl QueuePanel {
    pub fn new(ctx: &Rc<Ctx>) -> Rc<Self> {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .css_classes(["queue-panel"])
            .build();
        root.append(&widgets::label("Now Playing", &["heading", "fx-heading"]));
        let now = gtk::Box::builder()
            .spacing(12)
            .css_classes(["card", "queue-now"])
            .build();
        let cover = CoverView::new(56, false, "umusic-note-symbolic");
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .spacing(2)
            .hexpand(true)
            .build();
        let title = widgets::label("Nothing playing", &["track-title"]);
        let artist = widgets::label("", &["dim-label", "caption"]);
        texts.append(&title);
        texts.append(&artist);
        now.append(&cover.root);
        now.append(&texts);
        let indicator = widgets::playing_indicator();
        now.append(&indicator);
        root.append(&now);

        let head = gtk::Box::builder().spacing(8).build();
        let up = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .build();
        up.append(&widgets::label("Up Next", &["heading", "fx-heading"]));
        let count = widgets::label("", &["caption", "dim-label"]);
        up.append(&count);
        let shuffle = widgets::icon_button("media-playlist-shuffle-symbolic", "Shuffle Queue");
        let c = ctx.clone();
        shuffle.connect_clicked(move |_| c.player.set_shuffle(true));
        let clear = gtk::Button::builder()
            .label("Clear")
            .css_classes(["pill", "small-pill"])
            .valign(gtk::Align::Center)
            .build();
        let c = ctx.clone();
        clear.connect_clicked(move |_| c.player.clear_queue());
        head.append(&up);
        head.append(&shuffle);
        head.append(&clear);
        root.append(&head);

        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let list = TrackList::new(ctx, &store, Kind::Queue, None);
        list.view.add_css_class("queue-list");
        let empty = adw::StatusPage::builder()
            .icon_name("umusic-queue-symbolic")
            .title("Nothing Up Next")
            .description("Use “Play Next” or “Add to Queue” on any song")
            .css_classes(["compact"])
            .vexpand(true)
            .build();
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .vexpand(true)
            .build();
        stack.add_named(&list.root, Some("list"));
        stack.add_named(&empty, Some("empty"));
        root.append(&stack);

        let panel = Rc::new(Self {
            root,
            store,
            list,
            cover,
            title,
            artist,
            count,
            stack,
            indicator,
        });
        panel.refresh(ctx);
        let w = Rc::downgrade(&panel);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(p) = w.upgrade() else { return false };
            match e {
                Event::Player(PlayerEvent::QueueChanged | PlayerEvent::TrackChanged) | Event::LibraryChanged => {
                    p.refresh(&c)
                }
                Event::Player(PlayerEvent::StateChanged) => p.sync_indicator(&c),
                _ => {}
            }
            true
        });
        panel
    }

    fn sync_indicator(&self, ctx: &Ctx) {
        let playing = ctx.player.state() == crate::player::PlayState::Playing;
        self.indicator.set_visible(ctx.player.current().is_some());
        if playing {
            self.indicator.remove_css_class("paused");
        } else {
            self.indicator.add_css_class("paused");
        }
    }

    pub fn refresh(&self, ctx: &Ctx) {
        self.sync_indicator(ctx);
        let upcoming = ctx.player.queue.borrow().upcoming();
        let objs: Vec<glib::BoxedAnyObject> = upcoming
            .iter()
            .filter_map(|(_, id)| ctx.library.track(*id))
            .map(glib::BoxedAnyObject::new)
            .collect();
        let total: f64 = upcoming
            .iter()
            .filter_map(|(_, id)| ctx.library.track(*id))
            .map(|t| t.duration)
            .sum();
        self.store.splice(0, self.store.n_items(), &objs);
        self.count.set_label(&if objs.is_empty() {
            "Queue is empty".to_string()
        } else {
            format!(
                "{} · {}",
                util::plural(objs.len(), "song", "songs"),
                util::fmt_long(total)
            )
        });
        self.stack
            .set_visible_child_name(if objs.is_empty() { "empty" } else { "list" });
        match ctx.player.current() {
            Some(t) => {
                self.title.set_label(&t.title);
                self.artist.set_label(&t.subtitle());
                self.cover.set(ctx, &ctx.library.cover_for(&t), &t.album_key);
            }
            None => {
                self.title.set_label("Nothing playing");
                self.artist.set_label("");
                self.cover.set(ctx, "", "");
            }
        }
        let _ = &self.list;
    }
}
