use gst::prelude::*;

use crate::config::{Effects, EqPreset};

pub const EQ_LABELS: [&str; 10] = ["31", "62", "125", "250", "500", "1K", "2K", "4K", "8K", "16K"];
const BASS_CURVE: [f64; 10] = [1.0, 0.9, 0.6, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];

pub fn builtin_presets() -> Vec<EqPreset> {
    let p = |name: &str, gains: [f64; 10]| EqPreset {
        name: name.to_string(),
        gains,
    };
    vec![
        p("Flat", [0.0; 10]),
        p("Bass Boost", [6.0, 5.0, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
        p("Rock", [4.5, 3.5, 2.0, -0.5, -1.5, -0.5, 1.5, 3.0, 3.5, 3.5]),
        p("Pop", [-1.0, 0.5, 2.5, 3.5, 3.5, 2.0, 0.0, -0.5, -1.0, -1.0]),
        p("Jazz", [3.0, 2.0, 1.0, 1.5, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0]),
        p("Classical", [3.5, 2.5, 1.5, 0.5, -0.5, -0.5, 0.0, 1.5, 2.5, 3.0]),
        p("Vocal", [-2.0, -1.5, -0.5, 1.5, 3.5, 3.5, 2.5, 1.0, 0.0, -1.0]),
        p("Electronic", [4.5, 4.0, 1.5, 0.0, -1.5, 1.5, 1.0, 1.5, 4.0, 4.5]),
        p("Acoustic", [3.0, 2.5, 2.0, 1.0, 1.5, 1.5, 2.5, 3.0, 2.5, 1.5]),
        p("Treble Boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 4.0, 5.0, 6.0]),
    ]
}

pub struct Mood {
    pub name: &'static str,
    pub icon: &'static str,
    pub subtitle: &'static str,
}

pub const MOODS: &[Mood] = &[
    Mood {
        name: "Normal",
        icon: "umusic-note-symbolic",
        subtitle: "Original sound",
    },
    Mood {
        name: "Slowed + Reverb",
        icon: "weather-clear-night-symbolic",
        subtitle: "Dreamy and slow",
    },
    Mood {
        name: "Nightcore",
        icon: "weather-storm-symbolic",
        subtitle: "Fast and bright",
    },
    Mood {
        name: "Lo-fi",
        icon: "weather-overcast-symbolic",
        subtitle: "Warm and muffled",
    },
    Mood {
        name: "Peaceful",
        icon: "weather-few-clouds-night-symbolic",
        subtitle: "Calm and soft",
    },
    Mood {
        name: "Smooth",
        icon: "umusic-wave-symbolic",
        subtitle: "Even and polished",
    },
    Mood {
        name: "8D Audio",
        icon: "audio-speakers-symbolic",
        subtitle: "Circles your head",
    },
];

/// Blend between two effect settings. `t` runs from 0 (`a`) to 1 (`b`).
/// Speed and pitch are blended on a musical (logarithmic) scale so a glide
/// between moods sounds even rather than rushing at one end.
pub fn blend(a: &Effects, b: &Effects, t: f64) -> Effects {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: f64, y: f64| x + (y - x) * t;
    let mut eq = [0.0; 10];
    for (i, g) in eq.iter_mut().enumerate() {
        *g = lerp(a.eq[i], b.eq[i]);
    }
    let (sa, sb) = (a.speed.max(0.1), b.speed.max(0.1));
    Effects {
        eq,
        bass: lerp(a.bass, b.bass),
        speed: sa * (sb / sa).powf(t),
        pitch: lerp(a.pitch, b.pitch),
        reverb: lerp(a.reverb, b.reverb),
        room: lerp(a.room, b.room),
        smooth: lerp(a.smooth, b.smooth),
        ..b.clone()
    }
}

pub fn mood_effects(name: &str) -> Effects {
    let mut fx = Effects {
        mood: name.to_string(),
        eq_preset: "Custom".into(),
        ..Effects::default()
    };
    match name {
        "Slowed + Reverb" => {
            fx.speed = 0.85;
            fx.pitch = -2.8;
            fx.reverb = 0.38;
            fx.room = 0.85;
            fx.bass = 2.0;
        }
        "Nightcore" => {
            fx.speed = 1.25;
            fx.pitch = 3.9;
            fx.eq = [1.0, 1.0, 0.5, 0.0, 0.0, 0.5, 1.0, 2.0, 2.5, 2.5];
        }
        "Lo-fi" => {
            fx.speed = 0.95;
            fx.pitch = -0.9;
            fx.reverb = 0.18;
            fx.room = 0.45;
            fx.smooth = 0.5;
            fx.eq = [2.0, 2.5, 2.0, 1.0, 0.0, -1.0, -3.0, -7.0, -12.0, -16.0];
        }
        "Peaceful" => {
            fx.speed = 0.92;
            fx.pitch = -1.4;
            fx.reverb = 0.3;
            fx.room = 0.75;
            fx.smooth = 0.6;
            fx.eq = [1.0, 1.5, 1.0, 0.5, 0.0, -0.5, -2.0, -4.0, -6.0, -8.0];
        }
        "Smooth" => {
            fx.smooth = 0.7;
            fx.reverb = 0.12;
            fx.room = 0.4;
            fx.eq = [1.5, 1.5, 1.0, 0.5, 0.0, 0.0, -0.5, -1.0, -1.5, -2.0];
        }
        "8D Audio" => {
            fx.pan8d = true;
            fx.reverb = 0.22;
            fx.room = 0.7;
        }
        _ => {
            fx.eq_preset = "Flat".into();
            fx.mood = "Normal".into();
        }
    }
    fx
}

pub struct EffectsChain {
    pub bin: gst::Bin,
    pitch: Option<gst::Element>,
    eq: Option<gst::Element>,
    comp: Option<gst::Element>,
    pan: Option<gst::Element>,
    reverb: Option<gst::Element>,
    limiter: Option<gst::Element>,
    replaygain: bool,
    pub spectrum: Option<gst::Element>,
    applied: std::cell::RefCell<Applied>,
}

#[derive(Default, Clone, PartialEq)]
struct Applied {
    tempo: Option<f32>,
    pitch: Option<f32>,
    bands: [Option<f64>; 10],
    limiter: Option<bool>,
    comp: Option<(f32, f32)>,
    reverb: Option<(f32, f32)>,
    spectrum: Option<bool>,
}

fn make(name: &str) -> Option<gst::Element> {
    gst::ElementFactory::make(name).build().ok()
}

impl EffectsChain {
    pub fn new(replaygain: bool) -> Self {
        let bin = gst::Bin::new();
        let mut chain: Vec<gst::Element> = Vec::new();
        let mut push = |e: Option<gst::Element>| -> Option<gst::Element> {
            let e = e?;
            if let Some(conv) = make("audioconvert") {
                chain.push(conv);
            }
            chain.push(e.clone());
            Some(e)
        };
        if replaygain {
            push(make("rgvolume"));
        }
        let pitch = push(make("pitch"));
        let eq = push(make("equalizer-10bands"));
        let comp = push(make("audiodynamic"));
        let pan = push(make("audiopanorama"));
        let reverb = push(make("freeverb"));
        let limiter = push(make("rglimiter"));
        let spectrum = push(make("spectrum"));
        if let Some(conv) = make("audioconvert") {
            chain.push(conv);
        }
        let refs: Vec<&gst::Element> = chain.iter().collect();
        let _ = bin.add_many(refs.iter().copied());
        let _ = gst::Element::link_many(refs.iter().copied());
        if let (Some(first), Some(last)) = (chain.first(), chain.last())
            && let (Some(sink), Some(src)) = (first.static_pad("sink"), last.static_pad("src"))
        {
            if let Ok(g) = gst::GhostPad::with_target(&sink) {
                let _ = bin.add_pad(&g);
            }
            if let Ok(g) = gst::GhostPad::with_target(&src) {
                let _ = bin.add_pad(&g);
            }
        }
        if let Some(c) = &comp {
            c.set_property_from_str("characteristics", "soft-knee");
            c.set_property_from_str("mode", "compressor");
        }
        if let Some(r) = &reverb {
            r.set_property("level", 0.0f32);
            r.set_property("damping", 0.35f32);
        }
        if let Some(s) = &spectrum {
            s.set_property("bands", 512u32);
            s.set_property("threshold", -80i32);
            s.set_property("interval", 33_333_333u64);
            s.set_property("post-messages", false);
        }
        Self {
            bin,
            pitch,
            eq,
            comp,
            pan,
            reverb,
            limiter,
            replaygain,
            spectrum,
            applied: std::cell::RefCell::new(Applied::default()),
        }
    }

    pub fn apply(&self, fx: &Effects) {
        let mut a = self.applied.borrow_mut();
        if let Some(p) = &self.pitch {
            let tempo = fx.speed.clamp(0.25, 4.0) as f32;
            let pitch = 2f64.powf(fx.pitch / 12.0).clamp(0.25, 4.0) as f32;
            if a.tempo != Some(tempo) {
                p.set_property("tempo", tempo);
                a.tempo = Some(tempo);
            }
            if a.pitch != Some(pitch) {
                p.set_property("pitch", pitch);
                a.pitch = Some(pitch);
            }
        }
        let mut boost = false;
        if let Some(eq) = &self.eq {
            for (i, (gain, curve)) in fx.eq.iter().zip(BASS_CURVE.iter()).enumerate() {
                let g = ((gain + fx.bass * curve) * 10.0).round() / 10.0;
                let g = g.clamp(-24.0, 12.0);
                boost |= g > 0.05;
                if a.bands[i] != Some(g) {
                    eq.set_property(&format!("band{i}"), g);
                    a.bands[i] = Some(g);
                }
            }
        }
        if let Some(l) = &self.limiter {
            let on = boost || self.replaygain || fx.reverb > 0.0;
            if a.limiter != Some(on) {
                l.set_property("enabled", on);
                a.limiter = Some(on);
            }
        }
        if let Some(c) = &self.comp {
            let s = fx.smooth.clamp(0.0, 1.0);
            let v = if s <= 0.0 {
                (1.0f32, 1.0f32)
            } else {
                ((0.55 - 0.3 * s) as f32, (1.0 - 0.65 * s) as f32)
            };
            if a.comp != Some(v) {
                c.set_property("threshold", v.0);
                c.set_property("ratio", v.1);
                a.comp = Some(v);
            }
        }
        if let Some(r) = &self.reverb {
            let v = (
                (fx.reverb.clamp(0.0, 1.0) * 0.85) as f32,
                fx.room.clamp(0.0, 1.0) as f32,
            );
            if a.reverb != Some(v) {
                r.set_property("level", v.0);
                r.set_property("room-size", v.1);
                a.reverb = Some(v);
            }
        }
    }

    pub fn pan_element(&self) -> Option<gst::Element> {
        self.pan.clone()
    }

    pub fn set_pan(&self, v: f64) {
        if let Some(p) = &self.pan {
            p.set_property("panorama", v.clamp(-1.0, 1.0) as f32);
        }
    }

    pub fn set_spectrum(&self, enabled: bool) {
        let mut a = self.applied.borrow_mut();
        if a.spectrum == Some(enabled) {
            return;
        }
        if let Some(s) = &self.spectrum {
            s.set_property("post-messages", enabled);
        }
        a.spectrum = Some(enabled);
    }
}
