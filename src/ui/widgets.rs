use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::ctx::{Ctx, Event};
use crate::player::{PlayState, PlayerEvent};
use crate::util;

pub struct CoverView {
    pub root: gtk::Stack,
    image: gtk::Image,
    holder: gtk::Box,
    key: RefCell<String>,
    tint: RefCell<String>,
    large: bool,
}

impl CoverView {
    pub fn new(size: i32, large: bool, icon: &str) -> Rc<Self> {
        let root = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(260)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .hexpand(false)
            .vexpand(false)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["cover"])
            .build();
        root.set_size_request(size, size);
        let holder = gtk::Box::builder()
            .css_classes(["cover-placeholder"])
            .hexpand(true)
            .vexpand(true)
            .build();
        let glyph = gtk::Image::builder()
            .icon_name(icon)
            .pixel_size((size as f32 * 0.38) as i32)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        holder.append(&glyph);
        let image = gtk::Image::builder().pixel_size(size).build();
        root.add_named(&holder, Some("holder"));
        root.add_named(&image, Some("pic"));
        Rc::new(Self {
            root,
            image,
            holder,
            key: RefCell::new(String::new()),
            tint: RefCell::new(String::new()),
            large,
        })
    }

    pub fn set_tint(&self, seed: &str) {
        let class = util::color_class(seed);
        let old = self.tint.replace(class.clone());
        if old != class {
            if !old.is_empty() {
                self.holder.remove_css_class(&old);
            }
            self.holder.add_css_class(&class);
        }
    }

    pub fn set(self: &Rc<Self>, ctx: &Ctx, key: &str, seed: &str) {
        self.set_tint(seed);
        if *self.key.borrow() == key && (key.is_empty() || self.image.paintable().is_some()) {
            return;
        }
        *self.key.borrow_mut() = key.to_string();
        if key.is_empty() {
            self.image.set_paintable(None::<&gdk::Paintable>);
            self.root
                .set_visible_child_full("holder", gtk::StackTransitionType::None);
            return;
        }
        if let Some(t) = ctx.covers.cached(key, self.large) {
            self.image.set_paintable(Some(&t));
            self.root
                .set_visible_child_full("pic", gtk::StackTransitionType::None);
            return;
        }
        self.image.set_paintable(None::<&gdk::Paintable>);
        self.root
            .set_visible_child_full("holder", gtk::StackTransitionType::None);
        let weak = Rc::downgrade(self);
        let k = key.to_string();
        ctx.covers.get(key, self.large, move |tex| {
            let Some(s) = weak.upgrade() else { return };
            if *s.key.borrow() != k {
                return;
            }
            if let Some(t) = tex {
                s.image.set_paintable(Some(&t));
                s.root.set_visible_child_name("pic");
            }
        });
    }
}

pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .valign(gtk::Align::Center)
        .css_classes(["flat", "circular"])
        .build()
}

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(classes.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        .build()
}

pub fn pill(text: &str, icon: &str, suggested: bool) -> gtk::Button {
    let content = adw::ButtonContent::builder()
        .label(text)
        .icon_name(icon)
        .build();
    let b = gtk::Button::builder()
        .child(&content)
        .css_classes(["pill"])
        .valign(gtk::Align::Center)
        .build();
    if suggested {
        b.add_css_class("suggested-action");
    }
    b
}

pub fn set_heart(btn: &gtk::Button, fav: bool) {
    if btn.icon_name().is_some() && btn.has_css_class("liked") == fav {
        return;
    }
    btn.set_icon_name(if fav {
        "umusic-heart-filled-symbolic"
    } else {
        "umusic-heart-outline-symbolic"
    });
    btn.set_tooltip_text(Some(if fav {
        "Remove from Favorites"
    } else {
        "Add to Favorites"
    }));
    if fav {
        btn.add_css_class("liked");
    } else {
        btn.remove_css_class("liked");
    }
}

pub fn pop(widget: &impl IsA<gtk::Widget>) {
    let w = widget.as_ref().clone();
    w.remove_css_class("pop");
    w.add_css_class("pop");
    glib::timeout_add_local_once(Duration::from_millis(450), move || {
        w.remove_css_class("pop");
    });
}

pub fn playing_indicator() -> gtk::Box {
    let b = gtk::Box::builder()
        .spacing(2)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["playing-indicator"])
        .build();
    for i in 0..3 {
        let bar = gtk::Box::builder()
            .valign(gtk::Align::End)
            .css_classes(["eq-bar", &format!("eq-bar-{i}")])
            .build();
        b.append(&bar);
    }
    b
}

pub fn section_header(title: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .css_classes(["section-title"])
        .build()
}

pub fn clear_box(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

pub struct SeekBar {
    pub root: gtk::Box,
    scale: gtk::Scale,
    elapsed: gtk::Label,
    total: gtk::Label,
    dragging: Cell<bool>,
    generation: Cell<u64>,
    last_secs: Cell<i64>,
    last_total: Cell<i64>,
    tick: RefCell<Option<gtk::TickCallbackId>>,
}

impl SeekBar {
    pub fn new(ctx: &Rc<Ctx>, compact: bool) -> Rc<Self> {
        let scale = gtk::Scale::builder()
            .orientation(gtk::Orientation::Horizontal)
            .hexpand(true)
            .draw_value(false)
            .css_classes(["seek"])
            .build();
        scale.set_range(0.0, 1.0);
        let elapsed = gtk::Label::builder()
            .label("0:00")
            .css_classes(["numeric", "caption", "dim-label"])
            .width_chars(5)
            .build();
        let total = gtk::Label::builder()
            .label("0:00")
            .css_classes(["numeric", "caption", "dim-label"])
            .width_chars(5)
            .build();
        let root = if compact {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            elapsed.set_xalign(1.0);
            total.set_xalign(0.0);
            b.append(&elapsed);
            b.append(&scale);
            b.append(&total);
            b
        } else {
            let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            elapsed.set_xalign(0.0);
            total.set_xalign(1.0);
            elapsed.set_hexpand(true);
            row.append(&elapsed);
            row.append(&total);
            row.set_margin_start(10);
            row.set_margin_end(10);
            b.append(&scale);
            b.append(&row);
            b
        };
        root.add_css_class("seek-bar");
        let bar = Rc::new(Self {
            root,
            scale,
            elapsed,
            total,
            dragging: Cell::new(false),
            generation: Cell::new(0),
            last_secs: Cell::new(-1),
            last_total: Cell::new(-1),
            tick: RefCell::new(None),
        });

        let weak = Rc::downgrade(&bar);
        let c = ctx.clone();
        bar.scale.connect_change_value(move |_, _, value| {
            let Some(b) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            b.dragging.set(true);
            let g = b.generation.get() + 1;
            b.generation.set(g);
            b.show_elapsed(value);
            let w1 = Rc::downgrade(&b);
            let c1 = c.clone();
            glib::timeout_add_local_once(Duration::from_millis(80), move || {
                if let Some(b) = w1.upgrade()
                    && b.generation.get() == g
                {
                    c1.player.seek(value);
                }
            });
            let w2 = Rc::downgrade(&b);
            glib::timeout_add_local_once(Duration::from_millis(420), move || {
                if let Some(b) = w2.upgrade()
                    && b.generation.get() == g
                {
                    b.dragging.set(false);
                }
            });
            glib::Propagation::Proceed
        });

        bar.sync_tick(ctx);
        let weak = Rc::downgrade(&bar);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(b) = weak.upgrade() else { return false };
            match e {
                Event::Player(PlayerEvent::TrackChanged | PlayerEvent::StateChanged) => {
                    b.last_total.set(-1);
                    b.sync_tick(&c);
                }
                Event::Player(PlayerEvent::Seeked | PlayerEvent::EffectsChanged) => {
                    b.last_total.set(-1);
                    let w = Rc::downgrade(&b);
                    let c2 = c.clone();
                    glib::timeout_add_local_once(Duration::from_millis(60), move || {
                        if let Some(b) = w.upgrade() {
                            b.update(&c2);
                        }
                    });
                }
                _ => {}
            }
            true
        });
        bar
    }

    fn sync_tick(self: &Rc<Self>, ctx: &Rc<Ctx>) {
        if ctx.player.state() == PlayState::Playing {
            if self.tick.borrow().is_none() {
                let weak = Rc::downgrade(self);
                let c = ctx.clone();
                let id = self.scale.add_tick_callback(move |_, _| {
                    let Some(b) = weak.upgrade() else {
                        return glib::ControlFlow::Break;
                    };
                    b.update(&c);
                    glib::ControlFlow::Continue
                });
                *self.tick.borrow_mut() = Some(id);
            }
        } else if let Some(id) = self.tick.borrow_mut().take() {
            id.remove();
        }
        self.update(ctx);
    }

    fn show_elapsed(&self, v: f64) {
        let s = v.max(0.0) as i64;
        if s != self.last_secs.get() {
            self.last_secs.set(s);
            self.elapsed.set_label(&util::fmt_time(v));
        }
    }

    fn update(&self, ctx: &Ctx) {
        let p = &ctx.player;
        let dur = p.duration().unwrap_or(0.0);
        let total = dur.round() as i64;
        if total != self.last_total.get() {
            self.last_total.set(total);
            self.scale.set_range(0.0, dur.max(1.0));
            self.total.set_label(&util::fmt_time(dur));
        }
        if self.dragging.get() {
            return;
        }
        let pos = if p.state() == PlayState::Stopped {
            0.0
        } else {
            p.position().unwrap_or(0.0)
        };
        if (self.scale.value() - pos).abs() > 0.004 {
            self.scale.set_value(pos);
        }
        self.show_elapsed(pos);
    }
}
