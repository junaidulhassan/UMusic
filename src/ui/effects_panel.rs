use adw::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::config::{Effects, EqPreset};
use crate::ctx::{Ctx, Event};
use crate::player::PlayerEvent;
use crate::player::effects::{self, EQ_LABELS, MOODS};
use crate::ui::dialogs;
use crate::ui::widgets;

struct Slider {
    scale: gtk::Scale,
    value: gtk::Label,
    fmt: fn(f64) -> String,
}

pub struct EffectsPanel {
    pub root: gtk::ScrolledWindow,
    moods: Vec<(String, gtk::ToggleButton)>,
    speed: Slider,
    pitch: Slider,
    reverb: Slider,
    room: Slider,
    smooth: Slider,
    bass: Slider,
    pan8d: gtk::Switch,
    bands: Vec<(gtk::Scale, gtk::Label)>,
    presets: gtk::DropDown,
    preset_names: RefCell<Vec<String>>,
    updating: Cell<bool>,
    pending: Cell<Option<bool>>,
    ctx: Rc<Ctx>,
}

fn slider_row(title: &str, min: f64, max: f64, step: f64, mark: Option<f64>, fmt: fn(f64) -> String) -> (gtk::Box, Slider) {
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .css_classes(["fx-row"])
        .build();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let t = widgets::label(title, &["fx-title"]);
    t.set_hexpand(true);
    let value = gtk::Label::builder()
        .css_classes(["numeric", "dim-label", "caption", "fx-value"])
        .xalign(1.0)
        .build();
    head.append(&t);
    head.append(&value);
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    if let Some(m) = mark {
        scale.add_mark(m, gtk::PositionType::Bottom, None);
    }
    row.append(&head);
    row.append(&scale);
    (row, Slider { scale, value, fmt })
}

fn card(title: &str, rows: &[&gtk::Widget]) -> gtk::Box {
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();
    b.append(&widgets::label(title, &["heading", "fx-heading"]));
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .css_classes(["card", "fx-card"])
        .build();
    for r in rows {
        inner.append(*r);
    }
    b.append(&inner);
    b
}

impl EffectsPanel {
    pub fn new(ctx: &Rc<Ctx>) -> Rc<Self> {
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(22)
            .css_classes(["fx-panel"])
            .build();

        let reset = gtk::Button::builder()
            .label("Reset")
            .css_classes(["pill", "small-pill"])
            .valign(gtk::Align::Center)
            .build();

        let mood_box = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(4)
            .min_children_per_line(2)
            .row_spacing(8)
            .column_spacing(8)
            .homogeneous(true)
            .build();
        let mut moods = Vec::new();
        let mut group: Option<gtk::ToggleButton> = None;
        for m in MOODS {
            let inner = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .build();
            let icon = gtk::Image::builder()
                .icon_name(m.icon)
                .pixel_size(22)
                .halign(gtk::Align::Start)
                .build();
            inner.append(&icon);
            inner.append(&widgets::label(m.name, &["mood-name"]));
            inner.append(&widgets::label(m.subtitle, &["caption", "dim-label"]));
            let btn = gtk::ToggleButton::builder()
                .child(&inner)
                .css_classes(["mood-card"])
                .build();
            if let Some(g) = &group {
                btn.set_group(Some(g));
            } else {
                group = Some(btn.clone());
            }
            mood_box.insert(&btn, -1);
            moods.push((m.name.to_string(), btn));
        }
        let mood_section = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .build();
        let mood_head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let mood_title = widgets::label("Mood", &["heading", "fx-heading"]);
        mood_title.set_hexpand(true);
        mood_head.append(&mood_title);
        mood_head.append(&reset);
        mood_section.append(&mood_head);
        mood_section.append(&mood_box);
        content.append(&mood_section);

        let (speed_row, speed) = slider_row("Speed", 0.5, 2.0, 0.01, Some(1.0), |v| format!("{v:.2}×"));
        let (pitch_row, pitch) = slider_row("Pitch", -12.0, 12.0, 0.1, Some(0.0), |v| {
            if v.abs() < 0.05 {
                "0 st".into()
            } else {
                format!("{v:+.1} st")
            }
        });
        content.append(&card("Tempo", &[speed_row.upcast_ref(), pitch_row.upcast_ref()]));

        let (reverb_row, reverb) = slider_row("Reverb", 0.0, 1.0, 0.01, None, |v| format!("{:.0}%", v * 100.0));
        let (room_row, room) = slider_row("Room Size", 0.0, 1.0, 0.01, None, |v| format!("{:.0}%", v * 100.0));
        let (smooth_row, smooth) = slider_row("Smoothness", 0.0, 1.0, 0.01, None, |v| format!("{:.0}%", v * 100.0));
        let (bass_row, bass) = slider_row("Bass Boost", 0.0, 12.0, 0.5, None, |v| format!("+{v:.1} dB"));
        let pan_row = gtk::Box::builder().spacing(8).css_classes(["fx-row"]).build();
        let pan_texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .build();
        pan_texts.append(&widgets::label("8D Audio", &["fx-title"]));
        pan_texts.append(&widgets::label("Sound slowly circles around you", &["caption", "dim-label"]));
        let pan8d = gtk::Switch::builder().valign(gtk::Align::Center).build();
        pan_row.append(&pan_texts);
        pan_row.append(&pan8d);
        content.append(&card(
            "Ambience",
            &[
                reverb_row.upcast_ref(),
                room_row.upcast_ref(),
                smooth_row.upcast_ref(),
                bass_row.upcast_ref(),
                pan_row.upcast_ref(),
            ],
        ));

        let eq_head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let presets = gtk::DropDown::builder().hexpand(true).build();
        let save = widgets::icon_button("document-save-symbolic", "Save as Preset");
        eq_head.append(&presets);
        eq_head.append(&save);
        let bands_box = gtk::Box::builder()
            .homogeneous(true)
            .spacing(2)
            .css_classes(["eq-bands"])
            .build();
        let mut bands = Vec::new();
        for label in EQ_LABELS {
            let col = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .build();
            let db = gtk::Label::builder()
                .label("0")
                .css_classes(["numeric", "caption", "dim-label"])
                .build();
            let s = gtk::Scale::with_range(gtk::Orientation::Vertical, -12.0, 12.0, 0.5);
            s.set_inverted(true);
            s.set_draw_value(false);
            s.set_vexpand(true);
            s.set_halign(gtk::Align::Center);
            s.set_size_request(-1, 150);
            s.add_mark(0.0, gtk::PositionType::Right, None);
            s.add_css_class("eq-scale");
            let f = gtk::Label::builder()
                .label(label)
                .css_classes(["numeric", "caption"])
                .build();
            col.append(&db);
            col.append(&s);
            col.append(&f);
            bands_box.append(&col);
            bands.push((s, db));
        }
        content.append(&card("Equalizer", &[eq_head.upcast_ref(), bands_box.upcast_ref()]));

        let clamp = adw::Clamp::builder()
            .maximum_size(560)
            .child(&content)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();

        let panel = Rc::new(Self {
            root,
            moods,
            speed,
            pitch,
            reverb,
            room,
            smooth,
            bass,
            pan8d,
            bands,
            presets,
            preset_names: RefCell::new(Vec::new()),
            updating: Cell::new(false),
            pending: Cell::new(None),
            ctx: ctx.clone(),
        });
        panel.rebuild_presets();
        panel.refresh();

        for (name, btn) in &panel.moods {
            let w = Rc::downgrade(&panel);
            let name = name.clone();
            btn.connect_toggled(move |b| {
                let Some(p) = w.upgrade() else { return };
                if p.updating.get() || !b.is_active() {
                    return;
                }
                p.ctx.player.set_effects(effects::mood_effects(&name));
                p.ctx.save_settings_soon();
                p.refresh();
            });
        }
        for s in [
            &panel.speed,
            &panel.pitch,
            &panel.reverb,
            &panel.room,
            &panel.smooth,
            &panel.bass,
        ] {
            let w = Rc::downgrade(&panel);
            s.scale.connect_value_changed(move |_| {
                if let Some(p) = w.upgrade() {
                    p.changed(false);
                }
            });
        }
        let w = Rc::downgrade(&panel);
        panel.pan8d.connect_active_notify(move |_| {
            if let Some(p) = w.upgrade() {
                p.changed(false);
            }
        });
        for (s, _) in &panel.bands {
            let w = Rc::downgrade(&panel);
            s.connect_value_changed(move |_| {
                if let Some(p) = w.upgrade() {
                    p.changed(true);
                }
            });
        }
        let w = Rc::downgrade(&panel);
        panel.presets.connect_selected_notify(move |dd| {
            let Some(p) = w.upgrade() else { return };
            if p.updating.get() {
                return;
            }
            let idx = dd.selected() as usize;
            let name = p.preset_names.borrow().get(idx).cloned();
            if let Some(name) = name
                && let Some(preset) = p.all_presets().into_iter().find(|x| x.name == name)
            {
                let mut fx = p.ctx.player.effects();
                fx.eq = preset.gains;
                fx.eq_preset = preset.name;
                p.ctx.player.set_effects(fx);
                p.ctx.save_settings_soon();
                p.refresh();
            }
        });
        let w = Rc::downgrade(&panel);
        reset.connect_clicked(move |_| {
            if let Some(p) = w.upgrade() {
                p.ctx.player.set_effects(Effects::default());
                p.ctx.save_settings_soon();
                p.refresh();
            }
        });
        let w = Rc::downgrade(&panel);
        let c = ctx.clone();
        save.connect_clicked(move |_| {
            let w2 = w.clone();
            let c2 = c.clone();
            dialogs::prompt(&c, "Save Equalizer Preset", "", "Save", move |name| {
                let gains = c2.player.effects().eq;
                c2.update_settings(|s| {
                    s.custom_presets.retain(|p| p.name != name);
                    s.custom_presets.push(EqPreset {
                        name: name.clone(),
                        gains,
                    });
                });
                let mut fx = c2.player.effects();
                fx.eq_preset = name.clone();
                c2.player.set_effects(fx);
                c2.save_settings_soon();
                if let Some(p) = w2.upgrade() {
                    p.rebuild_presets();
                    p.refresh();
                }
            });
        });

        let w = Rc::downgrade(&panel);
        ctx.subscribe(move |e| {
            let Some(p) = w.upgrade() else { return false };
            match e {
                Event::Player(PlayerEvent::EffectsChanged) => p.refresh(),
                Event::SettingsChanged => {
                    p.rebuild_presets();
                    p.refresh();
                }
                _ => {}
            }
            true
        });
        panel
    }

    fn all_presets(&self) -> Vec<EqPreset> {
        let mut v = effects::builtin_presets();
        v.extend(self.ctx.settings.borrow().custom_presets.iter().cloned());
        v
    }

    fn rebuild_presets(&self) {
        let mut names: Vec<String> = self.all_presets().into_iter().map(|p| p.name).collect();
        names.push("Custom".into());
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        self.updating.set(true);
        self.presets.set_model(Some(&gtk::StringList::new(&refs)));
        self.updating.set(false);
        *self.preset_names.borrow_mut() = names;
    }

    fn set_slider(s: &Slider, v: f64) {
        if (s.scale.value() - v).abs() > 1e-9 {
            s.scale.set_value(v);
        }
        let text = (s.fmt)(v);
        if s.value.label() != text {
            s.value.set_label(&text);
        }
    }

    pub fn refresh(&self) {
        let fx = self.ctx.player.effects();
        self.updating.set(true);
        let mut matched = false;
        for (name, btn) in &self.moods {
            let m = *name == fx.mood && (fx.mood == "Normal" && fx.is_neutral() || effects::mood_effects(name) == fx);
            if btn.is_active() != m {
                btn.set_active(m);
            }
            matched |= m;
        }
        if !matched {
            for (_, btn) in &self.moods {
                if btn.is_active() {
                    btn.set_active(false);
                }
            }
        }
        Self::set_slider(&self.speed, fx.speed);
        Self::set_slider(&self.pitch, fx.pitch);
        Self::set_slider(&self.reverb, fx.reverb);
        Self::set_slider(&self.room, fx.room);
        Self::set_slider(&self.smooth, fx.smooth);
        Self::set_slider(&self.bass, fx.bass);
        if self.pan8d.is_active() != fx.pan8d {
            self.pan8d.set_active(fx.pan8d);
        }
        for (i, (s, l)) in self.bands.iter().enumerate() {
            if (s.value() - fx.eq[i]).abs() > 1e-9 {
                s.set_value(fx.eq[i]);
            }
            let text = if fx.eq[i].abs() < 0.5 {
                "0".to_string()
            } else {
                format!("{:+.0}", fx.eq[i])
            };
            if l.label() != text {
                l.set_label(&text);
            }
        }
        let names = self.preset_names.borrow();
        let idx = names
            .iter()
            .position(|n| *n == fx.eq_preset)
            .unwrap_or(names.len().saturating_sub(1));
        if self.presets.selected() != idx as u32 {
            self.presets.set_selected(idx as u32);
        }
        self.updating.set(false);
    }

    fn changed(self: &Rc<Self>, eq: bool) {
        if self.updating.get() {
            return;
        }
        let prev = self.pending.get();
        self.pending.set(Some(prev.unwrap_or(false) || eq));
        if prev.is_some() {
            return;
        }
        let w = Rc::downgrade(self);
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(33), move || {
            if let Some(p) = w.upgrade()
                && let Some(eq) = p.pending.take()
            {
                p.commit(eq);
            }
        });
    }

    fn commit(&self, eq: bool) {
        let mut fx = self.ctx.player.effects();
        fx.speed = self.speed.scale.value();
        fx.pitch = self.pitch.scale.value();
        fx.reverb = self.reverb.scale.value();
        fx.room = self.room.scale.value();
        fx.smooth = self.smooth.scale.value();
        fx.bass = self.bass.scale.value();
        fx.pan8d = self.pan8d.is_active();
        for (i, (s, _)) in self.bands.iter().enumerate() {
            fx.eq[i] = s.value();
        }
        if eq {
            fx.eq_preset = "Custom".into();
        }
        fx.mood = "Custom".into();
        if fx.is_neutral() {
            fx.mood = "Normal".into();
            fx.eq_preset = "Flat".into();
        }
        self.ctx.player.set_effects(fx);
        self.ctx.save_settings_soon();
        self.refresh();
    }
}
