use adw::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

use crate::config::Repeat;
use crate::ctx::{Ctx, Event, Nav};
use crate::player::{PlayState, PlayerEvent};
use crate::ui::widgets::{self, CoverView, SeekBar};

pub struct Controls {
    pub root: gtk::Box,
    pub play: gtk::Button,
    play_stack: gtk::Stack,
    shuffle: gtk::ToggleButton,
    repeat: gtk::Button,
    updating: Cell<bool>,
}

impl Controls {
    pub fn new(ctx: &Rc<Ctx>, large: bool) -> Rc<Self> {
        let root = gtk::Box::builder()
            .spacing(if large { 18 } else { 8 })
            .halign(gtk::Align::Center)
            .css_classes(["controls"])
            .build();
        let shuffle = gtk::ToggleButton::builder()
            .icon_name("media-playlist-shuffle-symbolic")
            .tooltip_text("Shuffle")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular", "mode-button"])
            .build();
        let prev = widgets::icon_button("media-skip-backward-symbolic", "Previous");
        let next = widgets::icon_button("media-skip-forward-symbolic", "Next");
        let play_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::None)
            .hhomogeneous(true)
            .vhomogeneous(true)
            .build();
        let size = if large { 30 } else { 18 };
        play_stack.add_named(
            &gtk::Image::builder()
                .icon_name("media-playback-start-symbolic")
                .pixel_size(size)
                .build(),
            Some("play"),
        );
        play_stack.add_named(
            &gtk::Image::builder()
                .icon_name("media-playback-pause-symbolic")
                .pixel_size(size)
                .build(),
            Some("pause"),
        );
        let play = gtk::Button::builder()
            .child(&play_stack)
            .tooltip_text("Play")
            .valign(gtk::Align::Center)
            .css_classes(["circular", "play-button"])
            .build();
        if large {
            play.add_css_class("large");
            prev.add_css_class("large-skip");
            next.add_css_class("large-skip");
        }
        let repeat = widgets::icon_button("media-playlist-repeat-symbolic", "Repeat");
        repeat.add_css_class("mode-button");
        root.append(&shuffle);
        root.append(&prev);
        root.append(&play);
        root.append(&next);
        root.append(&repeat);

        let controls = Rc::new(Self {
            root,
            play,
            play_stack,
            shuffle,
            repeat,
            updating: Cell::new(false),
        });
        let c = ctx.clone();
        controls.play.connect_clicked(move |_| c.player.toggle());
        let c = ctx.clone();
        prev.connect_clicked(move |_| c.player.previous());
        let c = ctx.clone();
        next.connect_clicked(move |_| c.player.next());
        let c = ctx.clone();
        let w = Rc::downgrade(&controls);
        controls.shuffle.connect_toggled(move |b| {
            if let Some(s) = w.upgrade()
                && !s.updating.get()
            {
                c.player.set_shuffle(b.is_active());
            }
        });
        let c = ctx.clone();
        controls.repeat.connect_clicked(move |_| c.player.cycle_repeat());
        controls.refresh(ctx);
        let w = Rc::downgrade(&controls);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(s) = w.upgrade() else { return false };
            if let Event::Player(PlayerEvent::StateChanged | PlayerEvent::ModeChanged | PlayerEvent::TrackChanged) = e {
                s.refresh(&c);
            }
            true
        });
        controls
    }

    pub fn refresh(&self, ctx: &Ctx) {
        let playing = ctx.player.state() == PlayState::Playing;
        self.play_stack
            .set_visible_child_name(if playing { "pause" } else { "play" });
        self.play
            .set_tooltip_text(Some(if playing { "Pause" } else { "Play" }));
        self.updating.set(true);
        self.shuffle.set_active(ctx.player.shuffle());
        self.updating.set(false);
        let (icon, tip, on) = match ctx.player.repeat() {
            Repeat::Off => ("media-playlist-repeat-symbolic", "Repeat: Off", false),
            Repeat::All => ("media-playlist-repeat-symbolic", "Repeat: All", true),
            Repeat::One => ("media-playlist-repeat-song-symbolic", "Repeat: One", true),
        };
        if self.repeat.icon_name().as_deref() != Some(icon) {
            self.repeat.set_icon_name(icon);
            self.repeat.set_tooltip_text(Some(tip));
        }
        if on {
            self.repeat.add_css_class("active-mode");
        } else {
            self.repeat.remove_css_class("active-mode");
        }
    }
}

pub struct Volume {
    pub root: gtk::Box,
    button: gtk::Button,
    scale: gtk::Scale,
    updating: Cell<bool>,
}

impl Volume {
    pub fn new(ctx: &Rc<Ctx>, width: i32) -> Rc<Self> {
        let root = gtk::Box::builder()
            .spacing(2)
            .valign(gtk::Align::Center)
            .css_classes(["volume"])
            .build();
        let button = widgets::icon_button("audio-volume-high-symbolic", "Mute");
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
        scale.set_draw_value(false);
        scale.set_size_request(width, -1);
        root.append(&button);
        root.append(&scale);
        let v = Rc::new(Self {
            root,
            button,
            scale,
            updating: Cell::new(false),
        });
        let c = ctx.clone();
        v.button.connect_clicked(move |_| c.player.toggle_mute());
        let c = ctx.clone();
        let w = Rc::downgrade(&v);
        v.scale.connect_value_changed(move |s| {
            if let Some(v) = w.upgrade()
                && !v.updating.get()
            {
                c.player.set_volume(s.value());
                c.save_settings_soon();
            }
        });
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let c = ctx.clone();
        scroll.connect_scroll(move |_, _, dy| {
            c.player.set_volume(c.player.volume() - dy * 0.05);
            gtk::glib::Propagation::Stop
        });
        v.root.add_controller(scroll);
        v.refresh(ctx);
        let w = Rc::downgrade(&v);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(v) = w.upgrade() else { return false };
            if let Event::Player(PlayerEvent::VolumeChanged) = e {
                v.refresh(&c);
            }
            true
        });
        v
    }

    fn refresh(&self, ctx: &Ctx) {
        let vol = ctx.player.volume();
        let muted = ctx.player.muted() || vol <= 0.001;
        self.updating.set(true);
        self.scale.set_value(if ctx.player.muted() { 0.0 } else { vol });
        self.updating.set(false);
        let icon = if muted {
            "audio-volume-muted-symbolic"
        } else if vol < 0.34 {
            "audio-volume-low-symbolic"
        } else if vol < 0.67 {
            "audio-volume-medium-symbolic"
        } else {
            "audio-volume-high-symbolic"
        };
        self.button.set_icon_name(icon);
        self.button
            .set_tooltip_text(Some(if ctx.player.muted() { "Unmute" } else { "Mute" }));
    }
}

pub struct PlayerBar {
    pub revealer: gtk::Revealer,
    pub seek: Rc<SeekBar>,
    pub side: gtk::Box,
    _volume: Rc<Volume>,
    cover: Rc<CoverView>,
    title: gtk::Label,
    artist: gtk::Label,
    heart: gtk::Button,
    _controls: Rc<Controls>,
}

impl PlayerBar {
    pub fn new(ctx: &Rc<Ctx>, on_effects: impl Fn() + 'static, on_queue: impl Fn() + 'static) -> Rc<Self> {
        let bar = gtk::CenterBox::builder()
            .css_classes(["player-bar"])
            .build();

        let left = gtk::Box::builder().spacing(4).build();
        let info = gtk::Box::builder().spacing(12).build();
        let cover = CoverView::new(54, false, "umusic-note-symbolic");
        cover.root.add_css_class("bar-cover");
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .spacing(2)
            .build();
        let title = widgets::label("", &["bar-title"]);
        title.set_max_width_chars(26);
        let artist = widgets::label("", &["dim-label", "caption"]);
        artist.set_max_width_chars(30);
        texts.append(&title);
        texts.append(&artist);
        info.append(&cover.root);
        info.append(&texts);
        let open = gtk::Button::builder()
            .child(&info)
            .tooltip_text("Now Playing")
            .css_classes(["flat", "now-playing-button"])
            .build();
        let c = ctx.clone();
        open.connect_clicked(move |_| c.navigate(Nav::NowPlaying(true)));
        let heart = widgets::icon_button("umusic-heart-outline-symbolic", "Add to Favorites");
        heart.add_css_class("heart");
        let c = ctx.clone();
        heart.connect_clicked(move |b| {
            if let Some(t) = c.player.current() {
                c.toggle_favorite(t.id);
                widgets::pop(b);
            }
        });
        left.append(&open);
        left.append(&heart);

        let center = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(0)
            .valign(gtk::Align::Center)
            .build();
        let controls = Controls::new(ctx, false);
        let seek = SeekBar::new(ctx, true);
        seek.root.set_size_request(460, -1);
        center.append(&controls.root);
        center.append(&seek.root);

        let side = gtk::Box::builder()
            .spacing(2)
            .valign(gtk::Align::Center)
            .build();
        let fx = widgets::icon_button("umusic-equalizer-symbolic", "Sound Effects");
        fx.connect_clicked(move |_| on_effects());
        let queue = widgets::icon_button("umusic-queue-symbolic", "Queue");
        queue.connect_clicked(move |_| on_queue());
        let volume = Volume::new(ctx, 110);
        let expand = widgets::icon_button("go-up-symbolic", "Now Playing");
        let c = ctx.clone();
        expand.connect_clicked(move |_| c.navigate(Nav::NowPlaying(true)));
        side.append(&fx);
        side.append(&queue);
        side.append(&volume.root);
        side.append(&expand);

        bar.set_start_widget(Some(&left));
        bar.set_center_widget(Some(&center));
        bar.set_end_widget(Some(&side));

        let revealer = gtk::Revealer::builder()
            .child(&bar)
            .transition_type(gtk::RevealerTransitionType::SlideUp)
            .transition_duration(380)
            .reveal_child(false)
            .build();
        let pb = Rc::new(Self {
            revealer,
            seek,
            side,
            _volume: volume,
            cover,
            title,
            artist,
            heart,
            _controls: controls,
        });
        pb.refresh(ctx);
        let w = Rc::downgrade(&pb);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(p) = w.upgrade() else { return false };
            match e {
                Event::Player(PlayerEvent::TrackChanged) | Event::FavoriteChanged | Event::LibraryChanged => {
                    p.refresh(&c)
                }
                _ => {}
            }
            true
        });
        pb
    }

    fn refresh(&self, ctx: &Ctx) {
        match ctx.player.current() {
            Some(t) => {
                self.revealer.set_reveal_child(true);
                self.title.set_label(&t.title);
                self.title.set_tooltip_text(Some(&t.title));
                self.artist.set_label(&t.artist);
                self.cover.set(ctx, &ctx.library.cover_for(&t), &t.album_key);
                widgets::set_heart(&self.heart, t.favorite.get());
            }
            None => self.revealer.set_reveal_child(false),
        }
    }
}
