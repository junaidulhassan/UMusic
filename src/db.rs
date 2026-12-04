use rusqlite::{Connection, params, params_from_iter};
use std::collections::HashMap;

use crate::util;

#[derive(Clone, Debug, Default)]
pub struct TrackMeta {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub year: u32,
    pub track_no: u32,
    pub disc_no: u32,
    pub duration: f64,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub bit_depth: u32,
    pub format: String,
    pub size: i64,
    pub mtime: i64,
    pub cover: String,
}

#[derive(Clone, Debug, Default)]
pub struct TrackRecord {
    pub id: i64,
    pub meta: TrackMeta,
    pub added_at: i64,
    pub play_count: u32,
    pub last_played: i64,
    pub favorite: bool,
}

#[derive(Clone, Debug)]
pub struct PlaylistRecord {
    pub id: i64,
    pub name: String,
    pub tracks: Vec<i64>,
}

const SCHEMA: &str = "
PRAGMA journal_mode=WAL;
PRAGMA synchronous=NORMAL;
PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS tracks (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    album TEXT NOT NULL,
    album_artist TEXT NOT NULL,
    genre TEXT NOT NULL,
    year INTEGER NOT NULL DEFAULT 0,
    track_no INTEGER NOT NULL DEFAULT 0,
    disc_no INTEGER NOT NULL DEFAULT 0,
    duration REAL NOT NULL DEFAULT 0,
    bitrate INTEGER NOT NULL DEFAULT 0,
    sample_rate INTEGER NOT NULL DEFAULT 0,
    channels INTEGER NOT NULL DEFAULT 0,
    bit_depth INTEGER NOT NULL DEFAULT 0,
    format TEXT NOT NULL DEFAULT '',
    size INTEGER NOT NULL DEFAULT 0,
    mtime INTEGER NOT NULL DEFAULT 0,
    added_at INTEGER NOT NULL DEFAULT 0,
    play_count INTEGER NOT NULL DEFAULT 0,
    last_played INTEGER NOT NULL DEFAULT 0,
    favorite INTEGER NOT NULL DEFAULT 0,
    hidden INTEGER NOT NULL DEFAULT 0,
    cover TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS covers (key TEXT PRIMARY KEY, color TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS playlists (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_playlist_tracks ON playlist_tracks(playlist_id, position);
";

const TRACK_COLUMNS: &str = "id, path, title, artist, album, album_artist, genre, year, track_no, disc_no, duration, bitrate, sample_rate, channels, bit_depth, format, size, mtime, cover, added_at, play_count, last_played, favorite";

pub fn open() -> rusqlite::Result<Connection> {
    let conn = Connection::open(util::data_dir().join("library.db"))?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    conn.execute_batch(SCHEMA)?;
    Ok(conn)
}

fn row_to_record(row: &rusqlite::Row) -> rusqlite::Result<TrackRecord> {
    Ok(TrackRecord {
        id: row.get(0)?,
        meta: TrackMeta {
            path: row.get(1)?,
            title: row.get(2)?,
            artist: row.get(3)?,
            album: row.get(4)?,
            album_artist: row.get(5)?,
            genre: row.get(6)?,
            year: row.get(7)?,
            track_no: row.get(8)?,
            disc_no: row.get(9)?,
            duration: row.get(10)?,
            bitrate: row.get(11)?,
            sample_rate: row.get(12)?,
            channels: row.get(13)?,
            bit_depth: row.get(14)?,
            format: row.get(15)?,
            size: row.get(16)?,
            mtime: row.get(17)?,
            cover: row.get(18)?,
        },
        added_at: row.get(19)?,
        play_count: row.get(20)?,
        last_played: row.get(21)?,
        favorite: row.get::<_, i64>(22)? != 0,
    })
}

pub fn load_tracks(conn: &Connection) -> rusqlite::Result<Vec<TrackRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {TRACK_COLUMNS} FROM tracks WHERE hidden = 0"
    ))?;
    let rows = stmt.query_map([], row_to_record)?;
    rows.collect()
}

pub fn file_index(conn: &Connection) -> rusqlite::Result<HashMap<String, (i64, i64, i64)>> {
    let mut stmt = conn.prepare("SELECT path, id, mtime, size FROM tracks")?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
    })?;
    rows.collect()
}

pub fn upsert_tracks(conn: &mut Connection, metas: &[TrackMeta]) -> rusqlite::Result<Vec<TrackRecord>> {
    let tx = conn.transaction()?;
    let mut out = Vec::with_capacity(metas.len());
    {
        let mut stmt = tx.prepare_cached(&format!(
            "INSERT INTO tracks (path, title, artist, album, album_artist, genre, year, track_no, disc_no, duration, bitrate, sample_rate, channels, bit_depth, format, size, mtime, cover, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
             ON CONFLICT(path) DO UPDATE SET title=excluded.title, artist=excluded.artist, album=excluded.album,
               album_artist=excluded.album_artist, genre=excluded.genre, year=excluded.year, track_no=excluded.track_no,
               disc_no=excluded.disc_no, duration=excluded.duration, bitrate=excluded.bitrate, sample_rate=excluded.sample_rate,
               channels=excluded.channels, bit_depth=excluded.bit_depth, format=excluded.format, size=excluded.size,
               mtime=excluded.mtime, cover=excluded.cover
             RETURNING {TRACK_COLUMNS}, hidden"
        ))?;
        let now = util::now();
        for m in metas {
            let rec = stmt.query_row(
                params![
                    m.path,
                    m.title,
                    m.artist,
                    m.album,
                    m.album_artist,
                    m.genre,
                    m.year,
                    m.track_no,
                    m.disc_no,
                    m.duration,
                    m.bitrate,
                    m.sample_rate,
                    m.channels,
                    m.bit_depth,
                    m.format,
                    m.size,
                    m.mtime,
                    m.cover,
                    now
                ],
                |row| Ok((row_to_record(row)?, row.get::<_, i64>(23)? != 0)),
            )?;
            if !rec.1 {
                out.push(rec.0);
            }
        }
    }
    tx.commit()?;
    Ok(out)
}

pub fn delete_tracks(conn: &mut Connection, ids: &[i64]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?;
        for id in ids {
            stmt.execute([id])?;
        }
    }
    tx.commit()
}

pub fn save_covers(conn: &mut Connection, covers: &[(String, String)]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    {
        let mut stmt =
            tx.prepare_cached("INSERT OR REPLACE INTO covers (key, color) VALUES (?1, ?2)")?;
        for (k, c) in covers {
            stmt.execute(params![k, c])?;
        }
    }
    tx.commit()
}

pub fn load_covers(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare("SELECT key, color FROM covers")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

pub fn set_favorite(conn: &Connection, id: i64, fav: bool) {
    let _ = conn.execute(
        "UPDATE tracks SET favorite = ?2 WHERE id = ?1",
        params![id, fav as i64],
    );
}

pub fn record_play(conn: &Connection, id: i64, at: i64) {
    let _ = conn.execute(
        "UPDATE tracks SET play_count = play_count + 1, last_played = ?2 WHERE id = ?1",
        params![id, at],
    );
}

pub fn hide_tracks(conn: &Connection, ids: &[i64]) {
    if ids.is_empty() {
        return;
    }
    let marks = vec!["?"; ids.len()].join(",");
    let _ = conn.execute(
        &format!("UPDATE tracks SET hidden = 1 WHERE id IN ({marks})"),
        params_from_iter(ids.iter()),
    );
}

pub fn unhide_all(conn: &Connection) -> usize {
    conn.execute("UPDATE tracks SET hidden = 0 WHERE hidden = 1", [])
        .unwrap_or(0)
}

pub fn hidden_count(conn: &Connection) -> usize {
    conn.query_row("SELECT COUNT(*) FROM tracks WHERE hidden = 1", [], |r| {
        r.get::<_, i64>(0)
    })
    .map(|n| n as usize)
    .unwrap_or(0)
}

pub fn delete_track(conn: &Connection, id: i64) {
    let _ = conn.execute("DELETE FROM tracks WHERE id = ?1", [id]);
}

pub fn load_playlists(conn: &Connection) -> rusqlite::Result<Vec<PlaylistRecord>> {
    let mut stmt = conn.prepare("SELECT id, name FROM playlists ORDER BY created_at")?;
    let mut lists: Vec<PlaylistRecord> = stmt
        .query_map([], |r| {
            Ok(PlaylistRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                tracks: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut tstmt = conn.prepare(
        "SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position",
    )?;
    for p in &mut lists {
        p.tracks = tstmt
            .query_map([p.id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(lists)
}

pub fn create_playlist(conn: &Connection, name: &str) -> Option<PlaylistRecord> {
    let now = util::now();
    conn.execute(
        "INSERT INTO playlists (name, created_at) VALUES (?1, ?2)",
        params![name, now],
    )
    .ok()?;
    Some(PlaylistRecord {
        id: conn.last_insert_rowid(),
        name: name.to_string(),
        tracks: Vec::new(),
    })
}

pub fn rename_playlist(conn: &Connection, id: i64, name: &str) {
    let _ = conn.execute(
        "UPDATE playlists SET name = ?2 WHERE id = ?1",
        params![id, name],
    );
}

pub fn delete_playlist(conn: &Connection, id: i64) {
    let _ = conn.execute("DELETE FROM playlists WHERE id = ?1", [id]);
}

pub fn set_playlist_tracks(conn: &mut Connection, id: i64, tracks: &[i64]) {
    let Ok(tx) = conn.transaction() else { return };
    let _ = tx.execute("DELETE FROM playlist_tracks WHERE playlist_id = ?1", [id]);
    if let Ok(mut stmt) = tx.prepare_cached(
        "INSERT INTO playlist_tracks (playlist_id, position, track_id) VALUES (?1, ?2, ?3)",
    ) {
        for (i, t) in tracks.iter().enumerate() {
            let _ = stmt.execute(params![id, i as i64, t]);
        }
    }
    let _ = tx.commit();
}
