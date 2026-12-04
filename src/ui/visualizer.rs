//! "Silk ribbon" audio visualizer.
//!
//! A twisting ribbon made of many thin strands flows across the widget. Its
//! colour runs through the rainbow from left (bass) to right (treble), and the
//! live spectrum shapes it: loud frequencies lift the ribbon into hills and
//! widen it, the bass makes it swell, and the overall energy drives how fast
//! the wave travels. Everything is eased frame by frame so the motion stays
//! fluid even though the spectrum only arrives ~30 times per second.

use adw::prelude::*;
use gtk::{cairo, glib};
use std::cell::{Cell, RefCell};
use std::f64::consts::{PI, TAU};
use std::rc::Rc;

use crate::ctx::{Ctx, Event};
use crate::player::{PlayState, PlayerEvent};

/// Frequency columns sampled from the spectrum, low to high.
const COLS: usize = 64;
const BANDS: usize = 512;
const MIN_HZ: f64 = 40.0;
const MAX_HZ: f64 = 14000.0;
const NYQUIST: f64 = 22050.0;

/// Thin lines that make up the main ribbon.
const STRANDS: usize = 30;
/// Lines in the faint trailing "echo" ribbon behind it.
const ECHO_STRANDS: usize = 12;
/// Glowing sparkles riding on the ribbon's edges.
const SPARKS: usize = 9;
/// Horizontal distance between path samples, in pixels.
const STEP_PX: f64 = 3.0;

/// Rainbow stops (position, r, g, b) from red through to magenta.
const RAINBOW: [(f64, f64, f64, f64); 8] = [
    (0.00, 1.00, 0.20, 0.22),
    (0.15, 1.00, 0.52, 0.12),
    (0.29, 1.00, 0.86, 0.16),
    (0.45, 0.42, 0.95, 0.26),
    (0.60, 0.16, 0.92, 0.72),
    (0.74, 0.22, 0.66, 1.00),
    (0.88, 0.60, 0.38, 1.00),
    (1.00, 0.96, 0.26, 0.86),
];

#[derive(Default)]
struct State {
    /// Latest spectrum level per column (0..1).
    targets: Vec<f64>,
    /// Eased levels that follow `targets`.
    levels: Vec<f64>,
    /// `levels` blurred across neighbouring columns, which gives broad hills.
    shape: Vec<f64>,
    energy: f64,
    bass: f64,
    /// Travel phase of the wave, advanced faster when the music is loud.
    phase: f64,
    last_frame: Option<i64>,
    /// Seconds since the last spectrum update arrived.
    stale: f64,
}

pub struct Visualizer {
    pub area: gtk::DrawingArea,
    state: RefCell<State>,
    ranges: Vec<(usize, usize)>,
    active: Cell<bool>,
    ticking: Cell<bool>,
}

/// One sampled point of the ribbon's spine.
#[derive(Clone, Copy)]
struct Sample {
    x: f64,
    xn: f64,
    level: f64,
    center: f64,
    half: f64,
}

/// Snapshot of the animation state used while drawing one frame.
struct Wave<'a> {
    shape: &'a [f64],
    energy: f64,
    bass: f64,
    h: f64,
}

impl Wave<'_> {
    fn level(&self, xn: f64) -> f64 {
        let p = xn.clamp(0.0, 1.0) * (COLS - 1) as f64;
        let i = (p.floor() as usize).min(COLS - 1);
        let f = p - i as f64;
        let f = f * f * (3.0 - 2.0 * f);
        let a = self.shape[i];
        let b = self.shape[(i + 1).min(COLS - 1)];
        a + (b - a) * f
    }

    /// Vertical centre of the ribbon. Loud regions rise into hills; a slower
    /// travelling swell lets some of them dip below the midline.
    fn center(&self, xn: f64, level: f64, t: f64, gain: f64) -> f64 {
        let amp = self.h * 0.34 * gain;
        let swing = 0.35 + 0.65 * (xn * TAU * 1.15 - t * 0.8).sin();
        let drift = (0.10 + 0.22 * self.energy) * (xn * TAU * 2.3 + t * 1.25).sin();
        let taper = 0.55 + 0.45 * (xn * PI).sin();
        self.h * 0.5 - amp * taper * (level * 1.25 * swing + drift)
    }

    /// Signed half-thickness. Its sign flips along the ribbon, so the strands
    /// cross over and the ribbon appears to twist.
    fn half(&self, xn: f64, level: f64, t: f64, gain: f64) -> f64 {
        let base = self.h * (0.05 + 0.14 * level + 0.05 * self.bass) * gain;
        base * (xn * TAU * 1.6 + t * 0.6).cos()
    }

    fn samples(&self, w: f64, t: f64, gain: f64) -> Vec<Sample> {
        let n = ((w / STEP_PX).ceil() as usize).max(8);
        (0..=n)
            .map(|i| {
                let x = w * i as f64 / n as f64;
                let xn = x / w.max(1.0);
                let level = self.level(xn);
                Sample {
                    x,
                    xn,
                    level,
                    center: self.center(xn, level, t, gain),
                    half: self.half(xn, level, t, gain),
                }
            })
            .collect()
    }
}

fn rainbow(w: f64, alpha: f64) -> cairo::LinearGradient {
    let g = cairo::LinearGradient::new(0.0, 0.0, w, 0.0);
    for (i, (pos, r, gr, b)) in RAINBOW.iter().enumerate() {
        // Soften the very ends so the ribbon fades into the frame.
        let edge = if i == 0 || i == RAINBOW.len() - 1 { 0.35 } else { 1.0 };
        g.add_color_stop_rgba(*pos, *r, *gr, *b, alpha * edge);
    }
    g
}

fn trace(cr: &cairo::Context, pts: &[Sample], y: impl Fn(&Sample) -> f64) {
    let mut it = pts.iter();
    if let Some(p) = it.next() {
        cr.move_to(p.x, y(p));
    }
    for p in it {
        cr.line_to(p.x, y(p));
    }
}

fn stroke_with(cr: &cairo::Context, w: f64, alpha: f64, width: f64) {
    if cr.set_source(rainbow(w, alpha)).is_ok() {
        cr.set_line_width(width);
        let _ = cr.stroke();
    } else {
        cr.new_path();
    }
}

impl Visualizer {
    pub fn new(ctx: &Rc<Ctx>, height: i32) -> Rc<Self> {
        let area = gtk::DrawingArea::builder()
            .hexpand(true)
            .content_height(height)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["visualizer"])
            .build();
        let ranges = (0..COLS)
            .map(|i| {
                let f0 = MIN_HZ * (MAX_HZ / MIN_HZ).powf(i as f64 / COLS as f64);
                let f1 = MIN_HZ * (MAX_HZ / MIN_HZ).powf((i + 1) as f64 / COLS as f64);
                let b0 = ((f0 / NYQUIST) * BANDS as f64).floor() as usize;
                let b1 = ((f1 / NYQUIST) * BANDS as f64).ceil() as usize;
                (b0.min(BANDS - 1), b1.max(b0 + 1).min(BANDS))
            })
            .collect();
        let viz = Rc::new(Self {
            area,
            state: RefCell::new(State {
                targets: vec![0.0; COLS],
                levels: vec![0.0; COLS],
                shape: vec![0.0; COLS],
                ..State::default()
            }),
            ranges,
            active: Cell::new(false),
            ticking: Cell::new(false),
        });

        let w = Rc::downgrade(&viz);
        viz.area.set_draw_func(move |_, cr, width, height| {
            if let Some(v) = w.upgrade() {
                v.draw(cr, width as f64, height as f64);
            }
        });

        viz.start(ctx);
        let w = Rc::downgrade(&viz);
        let c = ctx.clone();
        ctx.subscribe(move |e| {
            let Some(v) = w.upgrade() else { return false };
            if let Event::Player(PlayerEvent::StateChanged | PlayerEvent::TrackChanged) = e {
                v.start(&c);
            }
            true
        });

        let w = Rc::downgrade(&viz);
        let c = ctx.clone();
        viz.area.connect_map(move |_| {
            if let Some(v) = w.upgrade() {
                v.active.set(true);
                c.player.set_spectrum_enabled(c.settings.borrow().visualizer);
                v.start(&c);
            }
        });
        let w = Rc::downgrade(&viz);
        let c = ctx.clone();
        viz.area.connect_unmap(move |_| {
            if let Some(v) = w.upgrade() {
                v.active.set(false);
                c.player.set_spectrum_enabled(false);
            }
        });
        viz
    }

    fn start(self: &Rc<Self>, ctx: &Rc<Ctx>) {
        if self.ticking.replace(true) {
            return;
        }
        self.state.borrow_mut().last_frame = None;
        let w = Rc::downgrade(self);
        let c = ctx.clone();
        self.area.add_tick_callback(move |area, clock| {
            let Some(v) = w.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let alive = v.step(&c, clock.frame_time());
            area.queue_draw();
            if alive {
                glib::ControlFlow::Continue
            } else {
                v.ticking.set(false);
                glib::ControlFlow::Break
            }
        });
    }

    fn step(&self, ctx: &Ctx, frame_us: i64) -> bool {
        let mut guard = self.state.borrow_mut();
        let st: &mut State = &mut guard;
        let dt = st
            .last_frame
            .map(|l| ((frame_us - l) as f64 / 1e6).clamp(0.0, 0.1))
            .unwrap_or(1.0 / 60.0);
        st.last_frame = Some(frame_us);

        let playing = ctx.player.state() == PlayState::Playing;
        let fresh = if playing { ctx.player.spectrum_now() } else { None };
        if let Some(mags) = fresh {
            st.stale = 0.0;
            for (i, (b0, b1)) in self.ranges.iter().enumerate() {
                let end = (*b1).min(mags.len());
                let start = (*b0).min(end);
                let m = mags[start..end].iter().fold(-80f32, |acc, v| acc.max(*v));
                let norm = ((m as f64 + 72.0) / 66.0).clamp(0.0, 1.0);
                let tilt = 0.85 + 0.35 * (i as f64 / COLS as f64);
                st.targets[i] = (norm.powf(1.5) * tilt).min(1.0);
            }
        } else {
            st.stale += dt;
            if !playing || st.stale > 0.25 {
                let decay = (-dt * 3.5).exp();
                for t in st.targets.iter_mut() {
                    *t *= decay;
                }
            }
        }

        // Frame-rate independent easing: quick to rise, slow to settle.
        let rise = 1.0 - (-dt * 16.0).exp();
        let fall = 1.0 - (-dt * 4.5).exp();
        for i in 0..COLS {
            let k = if st.targets[i] > st.levels[i] { rise } else { fall };
            st.levels[i] += (st.targets[i] - st.levels[i]) * k;
        }
        // Two passes of a small blur turn spiky bins into smooth hills.
        const KERNEL: [f64; 5] = [0.1, 0.2, 0.4, 0.2, 0.1];
        let mut tmp = st.levels.clone();
        for _ in 0..2 {
            for i in 0..COLS {
                st.shape[i] = KERNEL
                    .iter()
                    .enumerate()
                    .map(|(k, wt)| {
                        let j = (i as isize + k as isize - 2).clamp(0, COLS as isize - 1) as usize;
                        tmp[j] * wt
                    })
                    .sum();
            }
            tmp.copy_from_slice(&st.shape);
        }

        let energy = st.levels.iter().sum::<f64>() / COLS as f64;
        let bass = st.levels[..8].iter().sum::<f64>() / 8.0;
        let ease = 1.0 - (-dt * 6.0).exp();
        st.energy += (energy - st.energy) * ease;
        st.bass += (bass - st.bass) * (1.0 - (-dt * 10.0).exp());
        let speed = if playing { 0.55 + 1.9 * st.energy } else { 0.35 * st.energy.min(1.0) + 0.1 };
        st.phase = (st.phase + dt * speed) % (TAU * 100.0);

        playing || st.levels.iter().any(|v| *v > 0.002) || st.energy > 0.002
    }

    fn draw(&self, cr: &cairo::Context, w: f64, h: f64) {
        if w < 4.0 || h < 4.0 {
            return;
        }
        let st = self.state.borrow();
        let wave = Wave {
            shape: &st.shape,
            energy: st.energy,
            bass: st.bass,
            h,
        };
        let t = st.phase;
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        // Additive blending makes overlapping strands glow like light.
        cr.set_operator(cairo::Operator::Add);

        // Faint echo trailing behind the main ribbon.
        let echo = wave.samples(w, t - 0.9, 0.72);
        for j in 0..ECHO_STRANDS {
            let v = j as f64 / (ECHO_STRANDS - 1) as f64 * 2.0 - 1.0;
            trace(cr, &echo, |p| p.center + v * p.half);
            stroke_with(cr, w, 0.07, 0.8);
        }

        let main = wave.samples(w, t, 1.0);

        // Soft glow along the spine.
        for (width, alpha) in [(h * 0.26, 0.035), (h * 0.14, 0.05), (h * 0.06, 0.08)] {
            trace(cr, &main, |p| p.center);
            stroke_with(cr, w, alpha, width);
        }

        // The strands themselves: bright edges, finer and dimmer inside.
        for j in 0..STRANDS {
            let v = j as f64 / (STRANDS - 1) as f64 * 2.0 - 1.0;
            let edge = v.abs();
            let inner = 1.0 - v * v;
            let jf = j as f64;
            trace(cr, &main, |p| {
                let ripple = h * 0.016 * (0.3 + p.level) * inner
                    * (p.xn * TAU * 3.1 + t * 1.4 + jf * 0.45).sin();
                (p.center + v * p.half + ripple).clamp(1.0, h - 1.0)
            });
            stroke_with(cr, w, 0.22 + 0.6 * edge.powi(3), 0.75 + 0.55 * edge.powi(4));
        }

        // Sparkles riding the ribbon's outer edges.
        for k in 0..SPARKS {
            let kf = k as f64;
            let xn = ((kf + 0.5) / SPARKS as f64 + 0.025 * (t * 0.4 + kf * 1.3).sin()).clamp(0.02, 0.98);
            let level = wave.level(xn);
            let c = wave.center(xn, level, t, 1.0);
            let half = wave.half(xn, level, t, 1.0).abs();
            let y = if k % 2 == 0 { c - half } else { c + half };
            let twinkle = 0.6 + 0.4 * (t * 2.6 + kf * 1.7).sin();
            let bright = ((0.18 + 0.95 * level) * twinkle).min(1.0);
            let r = 3.0 + 7.0 * bright;
            let x = xn * w;
            let glow = cairo::RadialGradient::new(x, y, 0.0, x, y, r);
            glow.add_color_stop_rgba(0.0, 0.85, 0.95, 1.0, 0.85 * bright);
            glow.add_color_stop_rgba(0.35, 0.45, 0.72, 1.0, 0.35 * bright);
            glow.add_color_stop_rgba(1.0, 0.3, 0.5, 1.0, 0.0);
            if cr.set_source(&glow).is_ok() {
                cr.arc(x, y, r, 0.0, TAU);
                let _ = cr.fill();
            }
        }
        cr.set_operator(cairo::Operator::Over);
    }
}
