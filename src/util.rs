use gtk::glib;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const APP_ID: &str = "io.github.umusic.UMusic";
pub const APP_NAME: &str = "UMusic";

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "aac", "alac", "wav", "wave", "aif", "aiff",
    "aifc", "wma", "ape", "wv", "mpc", "spx", "dsf", "dff", "mka", "tta", "ac3",
];

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn ensure(p: PathBuf) -> PathBuf {
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn data_dir() -> PathBuf {
    ensure(glib::user_data_dir().join("umusic"))
}

pub fn config_dir() -> PathBuf {
    ensure(glib::user_config_dir().join("umusic"))
}

pub fn covers_dir() -> PathBuf {
    ensure(glib::user_cache_dir().join("umusic").join("covers"))
}

pub fn cover_path(key: &str, large: bool) -> PathBuf {
    covers_dir().join(format!("{key}-{}.jpg", if large { "l" } else { "s" }))
}

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let e = e.to_ascii_lowercase();
            AUDIO_EXTENSIONS.contains(&e.as_str())
        })
        .unwrap_or(false)
}

pub fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn album_key(album_artist: &str, album: &str, dir: &str) -> String {
    let seed = if album.trim().is_empty() {
        format!("dir\u{1f}{dir}")
    } else if album_artist.trim().is_empty() {
        format!("{}\u{1f}{}", dir, album.trim().to_lowercase())
    } else {
        format!(
            "{}\u{1f}{}",
            album_artist.trim().to_lowercase(),
            album.trim().to_lowercase()
        )
    };
    format!("{:016x}", fnv1a(&seed))
}

pub fn fold_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

pub fn fmt_time(secs: f64) -> String {
    let s = if secs.is_finite() && secs > 0.0 {
        secs.round() as u64
    } else {
        0
    };
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn fmt_long(secs: f64) -> String {
    let total = if secs.is_finite() { secs as u64 } else { 0 };
    let h = total / 3600;
    let m = (total % 3600) / 60;
    if h > 0 {
        format!("{h} hr {m} min")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{} sec", total % 60)
    }
}

pub fn fmt_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 || v >= 100.0 {
        format!("{:.0} {}", v, UNITS[i])
    } else {
        format!("{:.1} {}", v, UNITS[i])
    }
}

pub fn fmt_count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", fmt_count(n), if n == 1 { one } else { many })
}

pub fn color_class(seed: &str) -> String {
    format!("tint-{}", fnv1a(seed) % 12)
}

pub fn file_uri(path: &str) -> String {
    glib::filename_to_uri(path, None)
        .map(|s| s.to_string())
        .unwrap_or_else(|_| format!("file://{path}"))
}

pub fn parent_dir(path: &str) -> String {
    Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn greeting() -> &'static str {
    let hour = glib::DateTime::now_local().map(|d| d.hour()).unwrap_or(12);
    match hour {
        5..=11 => "Good morning",
        12..=16 => "Good afternoon",
        17..=21 => "Good evening",
        _ => "Good night",
    }
}
