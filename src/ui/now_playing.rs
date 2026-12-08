use adw::prelude::*;
use gtk::gdk;
use std::cell::Cell;
use std::rc::Rc;

use crate::ctx::{Ctx, Event, Nav};
use crate::player::{PlayState, PlayerEvent};
use crate::ui::effects_panel::EffectsPanel;
use crate::ui::player_bar::{Controls, Volume};
use crate::ui::queue_panel::QueuePanel;
use crate::ui::track_list;
use crate::ui::visualizer::Visualizer;
use crate::ui::widgets::{self, SeekBar};

pub struct NowPlaying {
    pub root: gtk::Overlay,
    pub side: gtk::Box,
    pub visualizer: Rc<Visualizer>,
    pub toggle: adw::ToggleGroup,
    backdrop: gtk::Stack,
    back_a: gtk::Picture,
    back_b: gtk::Picture,
    cover_stack: gtk::Stack,
    cover_a: gtk::Picture,
    cover_b: gtk::Picture,
    title: gtk::Label,
    artist: gtk::Button,
    album: gtk::Button,
    heart: gtk::Button,
    req: Cell<u64>,
    art: std::cell::RefCell<String>,
    flip: Cell<bool>,
    back_flip: Cell<bool>,
    _seek: Rc<SeekBar>,
    _controls: Rc<Controls>,
    _volume: Rc<Volume>,
    _queue: Rc<QueuePanel>,
    _fx: Rc<EffectsPanel>,
}

fn picture() -> gtk::Picture {
    gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .can_shrink(true)
        .hexpand(true)
        .vexpand(true)
        .build()
}

impl NowPlaying {
    pub fn new(ctx: &Rc<Ctx>) -> Rc<Self> {
        let back_a = picture();
        let back_b = picture();
        let backdrop = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(700)
            .css_classes(["np-backdrop"])
            .build();
        backdrop.add_named(&back_a, Some("a"));
        backdrop.add_named(&back_b, Some("b"));
        let scrim = gtk::Box::builder()
            .css_classes(["np-scrim"])
            .hexpand(true)
            .vexpand(true)
            .build();

        let header = adw::HeaderBar::builder()
            .css_classes(["flat", "np-header"])
            .build();
        let close = widgets::icon_button("go-down-symbolic", "Back to Library");
        let c = ctx.clone();
        close.connect_clicked(move |_| c.navigate(Nav::NowPlaying(false)));
        header.pack_start(&close);
        header.set_title_widget(Some(
            &adw::WindowTitle::builder().title("Now Playing").build(),
        ));
        let more = widgets::icon_button("view-more-symbolic", "More");
        let c = ctx.clone();
        more.connect_clicked(move |b| {
            if let Some(t) = c.player.current() {
                track_list::track_menu(&c, vec![t], b.upcast_ref(), None, Vec::new());
            }
        });
        header.pack_end(&more);

        let cover_a = picture();
        let cover_b = picture();
        let cover_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(450)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["np-cover"])
            .build();
        let holder = gtk::Box::builder()
            .css_classes(["np-cover-placeholder"])
            .build();
        holder.append(
            &gtk::Image::builder()
                .icon_name("umusic-note-symbolic")
                .pixel_size(96)
                .hexpand(true)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build(),
        );
        cover_stack.add_named(&holder, Some("holder"));
        cover_stack.add_named(&cover_a, Some("a"));
        cover_stack.add_named(&cover_b, Some("b"));
        let cover_frame = gtk::AspectFrame::builder()
            .ratio(1.0)
            .obey_child(false)
            .child(&cover_stack)
            .build();
        let cover_clamp = adw::Clamp::builder()
            .maximum_size(440)
            .child(&cover_frame)
            .vexpand(true)
            .valign(gtk::Align::Center)
            .build();
        cover_clamp.set_size_request(220, 220);

        let title = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["np-title"])
            .build();
        let artist = gtk::Button::builder()
            .css_classes(["flat", "link-button", "np-artist"])
            .build();
        let album = gtk::Button::builder()
            .css_classes(["flat", "link-button", "np-album"])
            .build();
        let c = ctx.clone();
        artist.connect_clicked(move |_| {
            if let Some(t) = c.player.current() {
                c.navigate(Nav::NowPlaying(false));
                c.navigate(Nav::Artist(t.artist.clone()));
            }
        });
        let c = ctx.clone();
        album.connect_clicked(move |_| {
            if let Some(t) = c.player.current() {
                c.navigate(Nav::NowPlaying(false));
                c.navigate(Nav::Album(t.album_key.clone()));
            }
        });
        let sub = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .spacing(2)
            .build();
        sub.append(&artist);
        sub.append(&gtk::Label::builder().label("·").css_classes(["dim-label"]).build());
        sub.append(&album);
        let heart = widgets::icon_button("umusic-heart-outline-symbolic", "Add to Favorites");
        heart.add_css_class("heart");
        heart.add_css_class("np-heart");
        let c = ctx.clone();
        heart.connect_clicked(move |b| {
            if let Some(t) = c.player.current() {
                c.toggle_favorite(t.id);
                widgets::pop(b);
            }
        });
        let title_row = gtk::Box::builder().spacing(8).build();
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        texts.append(&title);
        texts.append(&sub);
        let spacer = gtk::Box::builder().build();
        spacer.set_size_request(34, -1);
        title_row.append(&spacer);
        title_row.append(&texts);
        title_row.append(&heart);

        let seek = SeekBar::new(ctx, false);
        let controls = Controls::new(ctx, true);
        let volume = Volume::new(ctx, 180);
        volume.root.set_halign(gtk::Align::Center);
        let visualizer = Visualizer::new(ctx, 1);
        let strip = gtk::Box::builder().height_request(112).build();
        visualizer.set_anchor(&strip);

        let main = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .css_classes(["np-main"])
            .build();
        let lower = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .margin_bottom(28)
            .build();
        lower.append(&title_row);
        lower.append(&seek.root);
        lower.append(&controls.root);
        lower.append(&volume.root);
        lower.append(&strip);
        let stage = gtk::Overlay::builder().child(&visualizer.area).build();
        stage.add_overlay(&lower);
        stage.set_measure_overlay(&lower, true);
        main.append(&cover_clamp);
        main.append(&stage);
        let main_clamp = adw::Clamp::builder()
            .maximum_size(520)
            .child(&main)
            .hexpand(true)
            .build();

        let queue = QueuePanel::new(ctx);
        let fx = EffectsPanel::new(ctx);
        let toggle = adw::ToggleGroup::builder()
            .css_classes(["round", "np-toggle"])
            .homogeneous(true)
            .build();
        let t1 = adw::Toggle::builder().name("queue").label("Up Next").build();
        let t2 = adw::Toggle::builder().name("sound").label("Sound").build();
        toggle.add(t1);
        toggle.add(t2);
        let side_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::SlideLeftRight)
            .transition_duration(260)
            .vexpand(true)
            .build();
        side_stack.add_named(&queue.root, Some("queue"));
        side_stack.add_named(&fx.root, Some("sound"));
        toggle.set_active_name(Some("queue"));
        let ss = side_stack.clone();
        toggle.connect_active_name_notify(move |t| {
            if let Some(n) = t.active_name() {
                ss.set_visible_child_name(&n);
            }
        });
        let side = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .width_request(380)
            .css_classes(["np-side"])
            .build();
        side.append(&toggle);
        side.append(&side_stack);

        let body = gtk::Box::builder()
            .spacing(36)
            .css_classes(["np-body"])
            .build();
        body.append(&main_clamp);
        body.append(&side);

        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&body));

        let root = gtk::Overlay::builder()
            .child(&backdrop)
            .css_classes(["now-playing"])
            .build();
        root.add_overlay(&scrim);
        root.add_overlay(&view);
        root.set_measure_overlay(&view, true);

        let np = Rc::new(Self {
            root,
            side,
            visualizer,
            toggle,
            backdrop,
            back_a,
            back_b,
            cover_stack,
            cover_a,
            cover_b,
            title,
            artist,
            album,
            heart,
            req: Cell::new(0),
            art: std::cell::RefCell::new(String::new()),
            flip: Cell::new(false),
            back_flip: Cell::new(false),
            _seek: seek,
            _controls: controls,
            _volume: volume,
            _queue: queue,
            _fx: fx,
        });
        np.track_changed(ctx);
        let w = Rc::downgrade(&np);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(n) = w.upgrade() else { return false };
            match e {
                Event::Player(PlayerEvent::TrackChanged) => n.track_changed(&c),
                Event::Player(PlayerEvent::StateChanged) => n.state_changed(&c),
                Event::FavoriteChanged => n.update_heart(&c),
                Event::LibraryChanged => n.update_heart(&c),
                _ => {}
            }
            true
        });
        np
    }

    pub fn show_tab(&self, name: &str) {
        self.toggle.set_active_name(Some(name));
    }

    fn update_heart(&self, ctx: &Ctx) {
        if let Some(t) = ctx.player.current() {
            widgets::set_heart(&self.heart, t.favorite.get());
        }
    }

    fn state_changed(&self, ctx: &Ctx) {
        if ctx.player.state() == PlayState::Playing {
            self.cover_stack.remove_css_class("paused");
        } else {
            self.cover_stack.add_css_class("paused");
        }
    }

    fn track_changed(self: &Rc<Self>, ctx: &Rc<Ctx>) {
        self.state_changed(ctx);
        let Some(t) = ctx.player.current() else {
            self.title.set_label("Nothing Playing");
            self.artist.set_label("");
            self.album.set_label("");
            self.cover_stack.set_visible_child_name("holder");
            self.art.borrow_mut().clear();
            return;
        };
        self.title.set_label(&t.title);
        self.artist.set_label(&t.artist);
        self.album.set_label(t.album_name());
        self.update_heart(ctx);
        let key = ctx.library.cover_for(&t);
        let art = if key.is_empty() { t.path.clone() } else { key.clone() };
        if *self.art.borrow() == art {
            return;
        }
        *self.art.borrow_mut() = art;
        let req = self.req.get() + 1;
        self.req.set(req);
        let w = Rc::downgrade(self);
        ctx.covers.full(&t.path, &key, move |tex| {
            let Some(n) = w.upgrade() else { return };
            if n.req.get() != req {
                return;
            }
            match tex {
                Some(tex) => {
                    let flip = !n.flip.get();
                    n.flip.set(flip);
                    let (pic, name) = if flip { (&n.cover_a, "a") } else { (&n.cover_b, "b") };
                    pic.set_paintable(Some(&tex));
                    n.cover_stack.set_visible_child_name(name);
                }
                None => n.cover_stack.set_visible_child_name("holder"),
            }
        });
        let w = Rc::downgrade(self);
        ctx.covers.blurred(&key, move |tex| {
            let Some(n) = w.upgrade() else { return };
            if n.req.get() != req {
                return;
            }
            let flip = !n.back_flip.get();
            n.back_flip.set(flip);
            let (pic, name) = if flip { (&n.back_a, "a") } else { (&n.back_b, "b") };
            pic.set_paintable(tex.as_ref().map(|t| t.upcast_ref::<gdk::Paintable>()));
            n.backdrop.set_visible_child_name(name);
        });
    }
}
