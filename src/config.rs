use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::util;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn cycle(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
pub enum SongSort {
    #[default]
    Title,
    Artist,
    Album,
    Added,
    Duration,
    Plays,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
pub enum AlbumSort {
    #[default]
    Title,
    Artist,
    Year,
    Added,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Effects {
    pub eq: [f64; 10],
    pub eq_preset: String,
    pub bass: f64,
    pub speed: f64,
    pub pitch: f64,
    pub reverb: f64,
    pub room: f64,
    pub smooth: f64,
    pub pan8d: bool,
    pub mood: String,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            eq: [0.0; 10],
            eq_preset: "Flat".into(),
            bass: 0.0,
            speed: 1.0,
            pitch: 0.0,
            reverb: 0.0,
            room: 0.5,
            smooth: 0.0,
            pan8d: false,
            mood: "Normal".into(),
        }
    }
}

impl Effects {
    pub fn is_neutral(&self) -> bool {
        let d = Effects::default();
        self.eq == d.eq
            && self.bass == d.bass
            && (self.speed - 1.0).abs() < 1e-6
            && self.pitch.abs() < 1e-6
            && self.reverb <= 0.0
            && self.smooth <= 0.0
            && !self.pan8d
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct EqPreset {
    pub name: String,
    pub gains: [f64; 10],
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub first_run_done: bool,
    pub theme: Theme,
    pub dynamic_colors: bool,
    pub visualizer: bool,
    pub notifications: bool,
    pub roots: Vec<PathBuf>,
    pub excluded: Vec<PathBuf>,
    pub min_duration: u32,
    pub replaygain: bool,
    pub gapless: bool,
    pub crossfade: u32,
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub effects: Effects,
    pub custom_presets: Vec<EqPreset>,
    pub queue: Vec<i64>,
    pub queue_index: Option<usize>,
    pub position: f64,
    pub song_sort: SongSort,
    pub song_desc: bool,
    pub album_sort: AlbumSort,
    pub album_desc: bool,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            first_run_done: false,
            theme: Theme::System,
            dynamic_colors: true,
            visualizer: true,
            notifications: true,
            roots: Vec::new(),
            excluded: Vec::new(),
            min_duration: 30,
            replaygain: false,
            gapless: true,
            crossfade: 0,
            volume: 0.8,
            muted: false,
            shuffle: false,
            repeat: Repeat::Off,
            effects: Effects::default(),
            custom_presets: Vec::new(),
            queue: Vec::new(),
            queue_index: None,
            position: 0.0,
            song_sort: SongSort::Title,
            song_desc: false,
            album_sort: AlbumSort::Title,
            album_desc: false,
            width: 1240,
            height: 820,
            maximized: false,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        util::config_dir().join("settings.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        let tmp = path.with_extension("json.tmp");
        if let Ok(data) = serde_json::to_vec(self)
            && std::fs::write(&tmp, data).is_ok()
        {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}
