pub mod effects;
pub mod mpris;
pub mod queue;

use gst::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use crate::config::{Effects, Repeat, Settings};
use crate::library::{Library, Track};
use crate::util;
use effects::EffectsChain;
use queue::Queue;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Debug)]
pub enum PlayerEvent {
    TrackChanged,
    StateChanged,
    QueueChanged,
    ModeChanged,
    VolumeChanged,
    EffectsChanged,
    Seeked,
    Played(i64),
    Error(String),
}

type Listener = Rc<dyn Fn(&PlayerEvent)>;

/// How far the 8D effect swings the sound between the speakers.
const PAN_DEPTH: f64 = 0.92;
/// Glide time when switching to a different mood (or resetting).
const MOOD_FADE: f64 = 2.2;
/// Glide time when picking a different equalizer preset.
const PRESET_FADE: f64 = 1.0;
/// Short de-zippering glide for slider tweaks, so they stay responsive.
const TWEAK_FADE: f64 = 0.18;
/// Interval between morph steps.
const MORPH_TICK_MS: u64 = 20;
/// How long before the end of a song the next one is loaded (paused) on the
/// idle deck, so it can start the instant the current one finishes.
const PRELOAD_AHEAD: f64 = 6.0;
/// If the position stops moving for this long while playing, the song is
/// treated as finished so playback never gets stuck.
const STALL_SECS: f64 = 5.0;

struct Deck {
    playbin: gst::Element,
    fx: RefCell<EffectsChain>,
    fade: Cell<f64>,
    _bus: gst::bus::BusWatchGuard,
}

pub struct Player {
    decks: RefCell<Vec<Deck>>,
    active: Cell<usize>,
    state: Cell<PlayState>,
    pub queue: RefCell<Queue>,
    library: Rc<Library>,
    current: RefCell<Option<Rc<Track>>>,
    volume: Cell<f64>,
    muted: Cell<bool>,
    shuffle: Cell<bool>,
    repeat: Cell<Repeat>,
    gapless: Cell<bool>,
    crossfade: Cell<u32>,
    replaygain: Cell<bool>,
    rg_dirty: Cell<bool>,
    /// The effects the user asked for (what the UI shows and what is saved).
    effects: RefCell<Effects>,
    /// The effects currently heard; glides towards `effects` after a change.
    live: RefCell<Effects>,
    morph_source: RefCell<Option<glib::SourceId>>,
    /// Current 8D swing depth, faded in and out instead of switched.
    pan_depth: Rc<Cell<f64>>,
    listeners: RefCell<Vec<Listener>>,
    spectrum: RefCell<VecDeque<(Instant, Vec<f32>)>>,
    latency: Cell<f64>,
    spectrum_on: Cell<bool>,
    fading: Cell<bool>,
    fade_source: RefCell<Option<glib::SourceId>>,
    counted: Cell<bool>,
    errors: Cell<u32>,
    pan_phase: Cell<f64>,
    pan_source: RefCell<Option<glib::SourceId>>,
    basis: Cell<(f64, f64, f64)>,
    /// The song (id, queue index) waiting, paused, on the idle deck.
    preloaded: RefCell<Option<(i64, usize)>>,
    /// Last seen position and when it last changed, to detect stalls.
    stall: Cell<Option<(f64, Instant)>>,
}

fn make_playbin() -> gst::Element {
    let pb = gst::ElementFactory::make("playbin3")
        .build()
        .or_else(|_| gst::ElementFactory::make("playbin").build())
        .expect("GStreamer playbin is not available");
    pb.set_property_from_str("flags", "audio+soft-volume");
    pb
}

impl Player {
    pub fn new(library: Rc<Library>, s: &Settings) -> Rc<Self> {
        let player = Rc::new(Self {
            decks: RefCell::new(Vec::new()),
            active: Cell::new(0),
            state: Cell::new(PlayState::Stopped),
            queue: RefCell::new(Queue::default()),
            library,
            current: RefCell::new(None),
            volume: Cell::new(s.volume.clamp(0.0, 1.0)),
            muted: Cell::new(s.muted),
            shuffle: Cell::new(s.shuffle),
            repeat: Cell::new(s.repeat),
            gapless: Cell::new(s.gapless),
            crossfade: Cell::new(s.crossfade),
            replaygain: Cell::new(s.replaygain),
            rg_dirty: Cell::new(false),
            effects: RefCell::new(s.effects.clone()),
            live: RefCell::new(s.effects.clone()),
            morph_source: RefCell::new(None),
            pan_depth: Rc::new(Cell::new(0.0)),
            listeners: RefCell::new(Vec::new()),
            spectrum: RefCell::new(VecDeque::new()),
            latency: Cell::new(0.12),
            spectrum_on: Cell::new(false),
            fading: Cell::new(false),
            fade_source: RefCell::new(None),
            counted: Cell::new(false),
            errors: Cell::new(0),
            pan_phase: Cell::new(0.0),
            pan_source: RefCell::new(None),
            basis: Cell::new((0.0, 0.0, s.effects.speed.max(0.1))),
            preloaded: RefCell::new(None),
            stall: Cell::new(None),
        });
        let decks = (0..2)
            .map(|i| Self::make_deck(&Rc::downgrade(&player), i, s.replaygain))
            .collect();
        *player.decks.borrow_mut() = decks;
        player.apply_effects_to_decks();
        player.apply_volume();
        let weak = Rc::downgrade(&player);
        glib::timeout_add_local(Duration::from_millis(250), move || {
            let Some(p) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            p.tick();
            glib::ControlFlow::Continue
        });
        player
    }

    fn make_deck(weak: &Weak<Player>, idx: usize, replaygain: bool) -> Deck {
        let playbin = make_playbin();
        let fx = EffectsChain::new(replaygain);
        playbin.set_property("audio-filter", &fx.bin);
        let bus = playbin.bus().expect("playbin bus");
        let w = weak.clone();
        let guard = bus
            .add_watch_local(move |_, msg| {
                if let Some(p) = w.upgrade() {
                    p.on_message(idx, msg);
                }
                glib::ControlFlow::Continue
            })
            .expect("bus watch");
        Deck {
            playbin,
            fx: RefCell::new(fx),
            fade: Cell::new(1.0),
            _bus: guard,
        }
    }

    pub fn subscribe(&self, f: impl Fn(&PlayerEvent) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(f));
    }

    fn emit(&self, e: PlayerEvent) {
        let ls = self.listeners.borrow().clone();
        for l in ls {
            l(&e);
        }
    }

    fn deck_playbin(&self, i: usize) -> gst::Element {
        self.decks.borrow()[i].playbin.clone()
    }

    fn active_playbin(&self) -> gst::Element {
        self.deck_playbin(self.active.get())
    }

    pub fn state(&self) -> PlayState {
        self.state.get()
    }

    pub fn is_playing(&self) -> bool {
        self.state.get() == PlayState::Playing
    }

    pub fn current(&self) -> Option<Rc<Track>> {
        self.current.borrow().clone()
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle.get()
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat.get()
    }

    pub fn volume(&self) -> f64 {
        self.volume.get()
    }

    pub fn muted(&self) -> bool {
        self.muted.get()
    }

    pub fn effects(&self) -> Effects {
        self.effects.borrow().clone()
    }

    pub fn position(&self) -> Option<f64> {
        let raw = self.raw_position()?;
        let (bp, bc, bs) = self.basis.get();
        Some(((bc + (raw - bp) * bs) / self.speed()).max(0.0))
    }

    fn raw_position(&self) -> Option<f64> {
        if self.state.get() == PlayState::Stopped {
            return None;
        }
        self.active_playbin()
            .query_position::<gst::ClockTime>()
            .map(|t| t.seconds_f64())
    }

    pub fn duration(&self) -> Option<f64> {
        let d = self
            .active_playbin()
            .query_duration::<gst::ClockTime>()
            .map(|t| t.seconds_f64())
            .filter(|d| *d > 0.0);
        d.or_else(|| {
            self.current().map(|t| t.duration / self.speed())
        })
    }

    fn set_deck_volume(&self, i: usize) {
        let decks = self.decks.borrow();
        let d = &decks[i];
        let v = if self.muted.get() {
            0.0
        } else {
            self.volume.get().powi(3) * d.fade.get()
        };
        d.playbin.set_property("volume", v.clamp(0.0, 1.0));
    }

    fn apply_volume(&self) {
        for i in 0..2 {
            self.set_deck_volume(i);
        }
    }

    pub fn set_volume(&self, v: f64) {
        self.volume.set(v.clamp(0.0, 1.0));
        if v > 0.0 {
            self.muted.set(false);
        }
        self.apply_volume();
        self.emit(PlayerEvent::VolumeChanged);
    }

    pub fn toggle_mute(&self) {
        self.muted.set(!self.muted.get());
        self.apply_volume();
        self.emit(PlayerEvent::VolumeChanged);
    }

    pub fn set_gapless(&self, on: bool) {
        self.gapless.set(on);
        self.update_next();
    }

    pub fn set_crossfade(&self, secs: u32) {
        self.crossfade.set(secs);
        self.update_next();
    }

    pub fn set_replaygain(&self, on: bool) {
        if self.replaygain.get() != on {
            self.replaygain.set(on);
            self.rg_dirty.set(true);
        }
    }

    /// Jump straight to the requested effects, skipping any glide.
    fn apply_effects_to_decks(&self) {
        self.cancel_morph();
        let fx = self.effects.borrow().clone();
        self.pan_depth.set(if fx.pan8d { PAN_DEPTH } else { 0.0 });
        self.set_live(fx);
        for d in self.decks.borrow().iter() {
            d.fx.borrow().set_spectrum(self.spectrum_on.get());
        }
        self.update_pan_timer(self.pan_depth.get() > 0.0);
    }

    /// Push one set of effect values to both decks, keeping the position
    /// clock in step when the playback speed changes.
    fn set_live(&self, fx: Effects) {
        let old = self.speed();
        let new = fx.speed.max(0.1);
        if (old - new).abs() > 1e-9
            && let Some(raw) = self.raw_position()
        {
            let (bp, bc, bs) = self.basis.get();
            self.basis.set((raw, bc + (raw - bp) * bs, new));
        }
        for d in self.decks.borrow().iter() {
            d.fx.borrow().apply(&fx);
        }
        *self.live.borrow_mut() = fx;
    }

    fn cancel_morph(&self) {
        if let Some(id) = self.morph_source.borrow_mut().take() {
            id.remove();
        }
    }

    /// Glide from what is heard now to the requested effects over `secs`,
    /// so the music keeps flowing while its character changes.
    fn morph_to_target(self: &Rc<Self>, secs: f64) {
        self.cancel_morph();
        let from = self.live.borrow().clone();
        let to = self.effects.borrow().clone();
        let from_depth = self.pan_depth.get();
        let to_depth = if to.pan8d { PAN_DEPTH } else { 0.0 };
        if to_depth > 0.0 {
            self.update_pan_timer(true);
        }
        let start = Instant::now();
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local(Duration::from_millis(MORPH_TICK_MS), move || {
            let Some(p) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let t = (start.elapsed().as_secs_f64() / secs.max(1e-3)).min(1.0);
            // Smootherstep: starts and ends gently with no sudden change in rate.
            let e = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
            p.pan_depth.set(from_depth + (to_depth - from_depth) * e);
            if t >= 1.0 {
                p.set_live(to.clone());
                p.morph_source.borrow_mut().take();
                if to_depth <= 0.0 {
                    p.update_pan_timer(false);
                }
                return glib::ControlFlow::Break;
            }
            p.set_live(effects::blend(&from, &to, e));
            glib::ControlFlow::Continue
        });
        *self.morph_source.borrow_mut() = Some(id);
    }

    /// Playback speed currently heard.
    fn speed(&self) -> f64 {
        self.live.borrow().speed.max(0.1)
    }

    fn reset_basis(&self, pos: f64) {
        let sp = self.speed();
        self.basis.set((pos, pos * sp, sp));
    }

    pub fn set_effects(self: &Rc<Self>, fx: Effects) {
        let secs = {
            let prev = self.effects.borrow();
            if fx.mood != prev.mood && fx.mood != "Custom" {
                MOOD_FADE
            } else if fx.eq_preset != prev.eq_preset && fx.eq_preset != "Custom" {
                PRESET_FADE
            } else {
                TWEAK_FADE
            }
        };
        *self.effects.borrow_mut() = fx;
        self.morph_to_target(secs);
        self.emit(PlayerEvent::EffectsChanged);
    }

    fn update_pan_timer(&self, on: bool) {
        if on {
            if self.pan_source.borrow().is_some() {
                return;
            }
            let pans: Vec<gst::Element> = self
                .decks
                .borrow()
                .iter()
                .filter_map(|d| d.fx.borrow().pan_element())
                .collect();
            let phase = Rc::new(Cell::new(self.pan_phase.get()));
            let depth = self.pan_depth.clone();
            let id = glib::timeout_add_local(Duration::from_millis(30), move || {
                let p = phase.get() + std::f64::consts::TAU * 0.03 / 7.0;
                phase.set(p);
                let v = (p.sin() * depth.get()) as f32;
                for e in &pans {
                    e.set_property("panorama", v);
                }
                glib::ControlFlow::Continue
            });
            *self.pan_source.borrow_mut() = Some(id);
        } else if let Some(id) = self.pan_source.borrow_mut().take() {
            id.remove();
            for d in self.decks.borrow().iter() {
                d.fx.borrow().set_pan(0.0);
            }
        }
    }

    pub fn set_spectrum_enabled(&self, on: bool) {
        self.spectrum_on.set(on);
        for d in self.decks.borrow().iter() {
            d.fx.borrow().set_spectrum(on);
        }
        if !on {
            self.spectrum.borrow_mut().clear();
        }
    }

    pub fn spectrum_now(&self) -> Option<Vec<f32>> {
        let now = Instant::now();
        let mut q = self.spectrum.borrow_mut();
        let mut latest = None;
        while let Some((t, _)) = q.front() {
            if *t <= now {
                latest = q.pop_front().map(|(_, v)| v);
            } else {
                break;
            }
        }
        if q.len() > 90 {
            let extra = q.len() - 30;
            q.drain(..extra);
        }
        latest
    }

    fn running_time(&self) -> Option<u64> {
        let pb = self.active_playbin();
        let clock = pb.clock()?;
        let base = pb.base_time()?;
        Some(clock.time().checked_sub(base)?.nseconds())
    }

    pub fn set_shuffle(&self, on: bool) {
        self.shuffle.set(on);
        {
            let mut q = self.queue.borrow_mut();
            if on {
                q.shuffle();
            } else {
                q.unshuffle();
            }
        }
        self.update_next();
        self.emit(PlayerEvent::ModeChanged);
        self.emit(PlayerEvent::QueueChanged);
    }

    pub fn set_repeat(&self, r: Repeat) {
        self.repeat.set(r);
        self.update_next();
        self.emit(PlayerEvent::ModeChanged);
    }

    pub fn cycle_repeat(&self) {
        self.set_repeat(self.repeat.get().cycle());
    }

    /// The song that should follow the current one, if gapless is in use.
    fn wanted_next(&self) -> Option<(i64, usize)> {
        if !self.gapless.get() || self.crossfade.get() > 0 {
            return None;
        }
        let q = self.queue.borrow();
        let i = q.next_index(self.repeat.get(), false)?;
        Some((*q.items.get(i)?, i))
    }

    /// Drop the preloaded song if it is no longer the one that comes next
    /// (the queue, shuffle, repeat or gapless setting changed).
    fn update_next(&self) {
        if self.fading.get() {
            return;
        }
        let stale = {
            let pre = self.preloaded.borrow();
            pre.is_some() && *pre != self.wanted_next()
        };
        if stale {
            self.drop_preload();
        }
    }

    fn drop_preload(&self) {
        if self.preloaded.borrow_mut().take().is_some() && !self.fading.get() {
            let idle = 1 - self.active.get();
            let _ = self.deck_playbin(idle).set_state(gst::State::Null);
        }
    }

    /// Load the next song on the idle deck and preroll it (paused), so it can
    /// start without a gap. Each song gets a fresh pipeline, which keeps its
    /// clock and position starting from zero.
    fn preload_next(&self) {
        if self.fading.get() || self.preloaded.borrow().is_some() {
            return;
        }
        let Some((id, index)) = self.wanted_next() else {
            return;
        };
        let Some(track) = self.library.track(id) else {
            return;
        };
        let idle = 1 - self.active.get();
        let pb = self.deck_playbin(idle);
        let _ = pb.set_state(gst::State::Null);
        pb.set_property("uri", util::file_uri(&track.path));
        self.decks.borrow()[idle].fade.set(1.0);
        self.set_deck_volume(idle);
        if pb.set_state(gst::State::Paused).is_err() {
            let _ = pb.set_state(gst::State::Null);
            return;
        }
        *self.preloaded.borrow_mut() = Some((id, index));
    }

    /// The current song reached its end: start the next one.
    fn on_track_end(self: &Rc<Self>) {
        self.stall.set(None);
        let pre = self.preloaded.borrow_mut().take();
        if let Some((id, index)) = pre
            && pre == self.wanted_next()
            && let Some(track) = self.library.track(id)
        {
            let old = self.active.get();
            let new = 1 - old;
            let pb = self.deck_playbin(new);
            if pb.set_state(gst::State::Playing).is_ok() {
                let _ = self.deck_playbin(old).set_state(gst::State::Null);
                self.active.set(new);
                self.queue.borrow_mut().index = Some(index);
                self.spectrum.borrow_mut().clear();
                self.state.set(PlayState::Playing);
                self.track_started(track);
                self.emit(PlayerEvent::QueueChanged);
                self.emit(PlayerEvent::StateChanged);
                return;
            }
            let _ = pb.set_state(gst::State::Null);
        } else if pre.is_some() {
            let _ = self.deck_playbin(1 - self.active.get()).set_state(gst::State::Null);
        }
        self.advance();
    }

    fn rebuild_effects(&self) {
        let rg = self.replaygain.get();
        for d in self.decks.borrow().iter() {
            let chain = EffectsChain::new(rg);
            d.playbin.set_property("audio-filter", &chain.bin);
            *d.fx.borrow_mut() = chain;
        }
        self.rg_dirty.set(false);
        if let Some(id) = self.pan_source.borrow_mut().take() {
            id.remove();
        }
        self.apply_effects_to_decks();
    }

    fn cancel_fade(&self) {
        if let Some(id) = self.fade_source.borrow_mut().take() {
            id.remove();
        }
        self.fading.set(false);
    }

    pub fn play_ids(self: &Rc<Self>, ids: Vec<i64>, start: Option<usize>) {
        if ids.is_empty() {
            return;
        }
        self.queue
            .borrow_mut()
            .set(ids, start, self.shuffle.get());
        self.emit(PlayerEvent::QueueChanged);
        if let Some(id) = self.queue.borrow().current() {
            self.load(id, None, true);
        }
    }

    pub fn play_index(self: &Rc<Self>, index: usize) {
        let id = {
            let mut q = self.queue.borrow_mut();
            if index >= q.items.len() {
                return;
            }
            q.index = Some(index);
            q.items[index]
        };
        self.load(id, None, true);
        self.emit(PlayerEvent::QueueChanged);
    }

    pub fn restore(self: &Rc<Self>, ids: Vec<i64>, index: Option<usize>, position: f64) {
        let ids: Vec<i64> = ids
            .into_iter()
            .filter(|id| self.library.track(*id).is_some())
            .collect();
        if ids.is_empty() {
            return;
        }
        {
            let mut q = self.queue.borrow_mut();
            q.items = ids;
            q.index = Some(index.unwrap_or(0).min(q.items.len() - 1));
        }
        self.emit(PlayerEvent::QueueChanged);
        if let Some(id) = self.queue.borrow().current() {
            self.load(id, Some(position), false);
        }
    }

    fn load(self: &Rc<Self>, id: i64, start: Option<f64>, autoplay: bool) {
        let Some(track) = self.library.track(id) else {
            self.emit(PlayerEvent::Error("This song is no longer available".into()));
            return;
        };
        self.cancel_fade();
        self.preloaded.borrow_mut().take();
        self.stall.set(None);
        for d in self.decks.borrow().iter() {
            let _ = d.playbin.set_state(gst::State::Null);
            d.fade.set(1.0);
        }
        if self.rg_dirty.get() {
            self.rebuild_effects();
        }
        self.spectrum.borrow_mut().clear();
        let pb = self.active_playbin();
        pb.set_property("uri", util::file_uri(&track.path));
        self.apply_volume();
        if let Some(pos) = start.filter(|p| *p > 1.0) {
            let _ = pb.set_state(gst::State::Paused);
            let _ = pb.state(gst::ClockTime::from_seconds(3));
            let _ = pb.seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::from_nseconds((pos * 1e9) as u64),
            );
        }
        let target = if autoplay {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        if pb.set_state(target).is_err() {
            self.emit(PlayerEvent::Error(format!("Can't play “{}”", track.title)));
        }
        self.state.set(if autoplay {
            PlayState::Playing
        } else {
            PlayState::Paused
        });
        self.track_started(track);
        if let Some(pos) = start.filter(|p| *p > 1.0) {
            self.reset_basis(pos);
        }
        self.emit(PlayerEvent::StateChanged);
    }

    fn track_started(&self, track: Rc<Track>) {
        self.reset_basis(0.0);
        *self.current.borrow_mut() = Some(track);
        self.counted.set(false);
        self.update_next();
        self.emit(PlayerEvent::TrackChanged);
    }

    pub fn play(self: &Rc<Self>) {
        match self.state.get() {
            PlayState::Playing => {}
            PlayState::Paused => {
                self.stall.set(None);
                for (i, d) in self.decks.borrow().iter().enumerate() {
                    if i == self.active.get() || self.fading.get() {
                        let _ = d.playbin.set_state(gst::State::Playing);
                    }
                }
                self.state.set(PlayState::Playing);
                self.emit(PlayerEvent::StateChanged);
            }
            PlayState::Stopped => {
                let id = self.queue.borrow().current();
                if let Some(id) = id {
                    self.load(id, None, true);
                } else {
                    let ids: Vec<i64> = self.library.visible_tracks().iter().map(|t| t.id).collect();
                    self.play_ids(ids, None);
                }
            }
        }
    }

    pub fn pause(&self) {
        if self.state.get() != PlayState::Playing {
            return;
        }
        for (i, d) in self.decks.borrow().iter().enumerate() {
            if i == self.active.get() || self.fading.get() {
                let _ = d.playbin.set_state(gst::State::Paused);
            }
        }
        self.state.set(PlayState::Paused);
        self.emit(PlayerEvent::StateChanged);
    }

    pub fn toggle(self: &Rc<Self>) {
        if self.is_playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn stop(&self) {
        self.cancel_fade();
        self.preloaded.borrow_mut().take();
        self.stall.set(None);
        for d in self.decks.borrow().iter() {
            let _ = d.playbin.set_state(gst::State::Null);
        }
        self.state.set(PlayState::Stopped);
        self.emit(PlayerEvent::StateChanged);
    }

    pub fn next(self: &Rc<Self>) {
        let idx = self.queue.borrow().next_index(self.repeat.get(), true);
        match idx {
            Some(i) => self.play_index(i),
            None => {
                let len = self.queue.borrow().items.len();
                if len > 0 {
                    self.play_index(0);
                    self.pause();
                }
            }
        }
    }

    pub fn previous(self: &Rc<Self>) {
        if self.position().unwrap_or(0.0) > 3.0 {
            self.seek(0.0);
            return;
        }
        let idx = self.queue.borrow().prev_index(self.repeat.get());
        if let Some(i) = idx {
            self.play_index(i);
        }
    }

    pub fn seek(&self, secs: f64) {
        if self.state.get() == PlayState::Stopped {
            return;
        }
        self.spectrum.borrow_mut().clear();
        self.stall.set(None);
        let secs = secs.max(0.0);
        let _ = self.active_playbin().seek_simple(
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            gst::ClockTime::from_nseconds((secs * 1e9) as u64),
        );
        self.reset_basis(secs);
        self.emit(PlayerEvent::Seeked);
    }

    pub fn seek_by(&self, delta: f64) {
        if let Some(p) = self.position() {
            let d = self.duration().unwrap_or(f64::MAX);
            self.seek((p + delta).clamp(0.0, (d - 0.5).max(0.0)));
        }
    }

    pub fn enqueue_next(&self, ids: &[i64]) {
        self.queue.borrow_mut().play_next(ids);
        self.update_next();
        self.emit(PlayerEvent::QueueChanged);
    }

    pub fn enqueue(&self, ids: &[i64]) {
        self.queue.borrow_mut().add(ids);
        self.update_next();
        self.emit(PlayerEvent::QueueChanged);
    }

    pub fn remove_from_queue(&self, pos: usize) {
        let is_current = self.queue.borrow().index == Some(pos);
        if is_current {
            return;
        }
        self.queue.borrow_mut().remove_at(pos);
        self.update_next();
        self.emit(PlayerEvent::QueueChanged);
    }

    pub fn move_in_queue(&self, from: usize, to: usize) {
        self.queue.borrow_mut().move_item(from, to);
        self.update_next();
        self.emit(PlayerEvent::QueueChanged);
    }

    pub fn clear_queue(&self) {
        self.queue.borrow_mut().clear_upcoming();
        self.update_next();
        self.emit(PlayerEvent::QueueChanged);
    }

    pub fn forget_track(self: &Rc<Self>, id: i64) {
        let was_current = self.current().map(|t| t.id == id).unwrap_or(false);
        self.queue.borrow_mut().remove_id(id);
        if was_current {
            let cur = self.queue.borrow().current();
            match cur {
                Some(next) if self.is_playing() => self.load(next, None, true),
                Some(next) => self.load(next, None, false),
                None => {
                    self.stop();
                    *self.current.borrow_mut() = None;
                    self.emit(PlayerEvent::TrackChanged);
                }
            }
        }
        self.update_next();
        self.emit(PlayerEvent::QueueChanged);
    }

    fn advance(self: &Rc<Self>) {
        let idx = self.queue.borrow().next_index(self.repeat.get(), false);
        match idx {
            Some(i) => self.play_index(i),
            None => self.stop(),
        }
    }

    fn tick(self: &Rc<Self>) {
        if self.state.get() != PlayState::Playing {
            self.stall.set(None);
            return;
        }
        let Some(pos) = self.position() else {
            return;
        };
        // Safety net: if the song stops advancing (a lost end-of-stream or a
        // stuck pipeline), move on instead of sitting there silently.
        if !self.fading.get() {
            match self.stall.get() {
                Some((last, since)) if (pos - last).abs() < 0.05 => {
                    if since.elapsed().as_secs_f64() >= STALL_SECS
                        && self.active_playbin().current_state() == gst::State::Playing
                    {
                        self.on_track_end();
                        return;
                    }
                }
                _ => self.stall.set(Some((pos, Instant::now()))),
            }
        }
        let Some(dur) = self.duration() else {
            return;
        };
        if !self.counted.get() && pos >= 30f64.min(dur * 0.5) {
            self.counted.set(true);
            if let Some(t) = self.current() {
                self.emit(PlayerEvent::Played(t.id));
            }
        }
        if dur - pos <= PRELOAD_AHEAD {
            self.preload_next();
        }
        let cf = self.crossfade.get() as f64;
        if cf > 0.0 && !self.fading.get() && dur > cf * 2.5 && dur - pos <= cf {
            let idx = self.queue.borrow().next_index(self.repeat.get(), false);
            if let Some(i) = idx {
                self.start_crossfade(i, cf);
            }
        }
    }

    fn start_crossfade(self: &Rc<Self>, index: usize, secs: f64) {
        let Some(id) = self.queue.borrow().items.get(index).copied() else {
            return;
        };
        let Some(track) = self.library.track(id) else {
            return;
        };
        self.preloaded.borrow_mut().take();
        let old = self.active.get();
        let new = 1 - old;
        let pb = self.deck_playbin(new);
        let _ = pb.set_state(gst::State::Null);
        pb.set_property("uri", util::file_uri(&track.path));
        self.decks.borrow()[new].fade.set(0.0);
        self.set_deck_volume(new);
        let _ = pb.set_state(gst::State::Playing);
        self.active.set(new);
        self.fading.set(true);
        self.queue.borrow_mut().index = Some(index);
        self.spectrum.borrow_mut().clear();
        self.track_started(track);
        self.emit(PlayerEvent::QueueChanged);
        let weak = Rc::downgrade(self);
        let step = 0.04 / secs;
        let progress = Rc::new(Cell::new(0.0f64));
        let id = glib::timeout_add_local(Duration::from_millis(40), move || {
            let Some(p) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if p.state.get() == PlayState::Paused {
                return glib::ControlFlow::Continue;
            }
            let t = (progress.get() + step).min(1.0);
            progress.set(t);
            let eased = t * t * (3.0 - 2.0 * t);
            {
                let decks = p.decks.borrow();
                decks[new].fade.set(eased);
                decks[old].fade.set(1.0 - eased);
            }
            p.set_deck_volume(new);
            p.set_deck_volume(old);
            if t >= 1.0 {
                let _ = p.deck_playbin(old).set_state(gst::State::Null);
                p.decks.borrow()[old].fade.set(1.0);
                p.fading.set(false);
                p.fade_source.borrow_mut().take();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        *self.fade_source.borrow_mut() = Some(id);
    }

    fn on_message(self: &Rc<Self>, idx: usize, msg: &gst::Message) {
        use gst::MessageView;
        let is_active = idx == self.active.get();
        match msg.view() {
            MessageView::Eos(_) => {
                if is_active && !self.fading.get() {
                    self.on_track_end();
                } else if !is_active {
                    let _ = self.deck_playbin(idx).set_state(gst::State::Null);
                }
            }
            MessageView::Error(err) => {
                if !is_active {
                    // A preloaded song that fails is started again from scratch
                    // when its turn comes, and then reported like any other error.
                    let _ =self.deck_playbin(idx).set_state(gst::State::Null);
                    return;
                }
                let name = self.current().map(|t| t.title.clone()).unwrap_or_default();
                self.emit(PlayerEvent::Error(format!(
                    "Can't play “{}”: {}",
                    name,
                    err.error()
                )));
                let n = self.errors.get() + 1;
                self.errors.set(n);
                if n < 5 {
                    let weak = Rc::downgrade(self);
                    glib::timeout_add_local_once(Duration::from_millis(400), move || {
                        if let Some(p) = weak.upgrade() {
                            p.advance();
                        }
                    });
                } else {
                    self.errors.set(0);
                    self.stop();
                }
            }
            MessageView::StreamStart(_) => {
                if !is_active {
                    return;
                }
                self.errors.set(0);
            }
            MessageView::Element(e) => {
                if !is_active || !self.spectrum_on.get() {
                    return;
                }
                let Some(s) = e.structure() else { return };
                if s.name() != "spectrum" {
                    return;
                }
                let end = s
                    .get::<u64>("running-time")
                    .ok()
                    .filter(|t| *t != u64::MAX)
                    .and_then(|t| t.checked_add(s.get::<u64>("duration").ok().filter(|d| *d != u64::MAX).unwrap_or(0)));
                if (self.speed() - 1.0).abs() < 1e-3
                    && let Some(end) = end
                    && let Some(now) = self.running_time()
                {
                    let ahead = (end as f64 - now as f64) / 1e9;
                    if (0.0..1.5).contains(&ahead) {
                        self.latency.set(self.latency.get() * 0.9 + ahead * 0.1);
                    }
                }
                if let Ok(list) = s.get::<gst::List>("magnitude") {
                    let mags: Vec<f32> = list.iter().filter_map(|v| v.get::<f32>().ok()).collect();
                    let due = Instant::now() + Duration::from_secs_f64(self.latency.get().clamp(0.0, 1.0));
                    self.spectrum.borrow_mut().push_back((due, mags));
                }
            }
            _ => {}
        }
    }

    pub fn shutdown(&self) {
        self.cancel_fade();
        self.cancel_morph();
        for d in self.decks.borrow().iter() {
            let _ = d.playbin.set_state(gst::State::Null);
        }
    }
}
