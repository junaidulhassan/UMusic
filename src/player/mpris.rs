use gtk::glib;
use mpris_server::{LoopStatus, Metadata, PlaybackStatus, Player as Mpris, Time, TrackId};
use std::rc::Rc;

use super::{PlayState, Player, PlayerEvent};
use crate::config::Repeat;
use crate::library::Library;
use crate::util;

fn track_id(id: i64) -> TrackId {
    let path = if id >= 0 {
        format!("/io/github/umusic/UMusic/track/{id}")
    } else {
        format!("/io/github/umusic/UMusic/track/t{}", -id)
    };
    TrackId::try_from(path).unwrap_or(TrackId::NO_TRACK)
}

fn metadata(player: &Player, library: &Library) -> Metadata {
    let Some(t) = player.current() else {
        return Metadata::builder().trackid(TrackId::NO_TRACK).build();
    };
    let mut b = Metadata::builder()
        .trackid(track_id(t.id))
        .title(t.title.clone())
        .artist([t.artist.clone()])
        .album(t.album_name().to_string())
        .genre([t.genre.clone()])
        .length(Time::from_micros((player.duration().unwrap_or(t.duration) * 1e6) as i64));
    if !t.album_artist.is_empty() {
        b = b.album_artist([t.album_artist.clone()]);
    }
    if t.track_no > 0 {
        b = b.track_number(t.track_no as i32);
    }
    let cover = library.cover_for(&t);
    if !cover.is_empty() {
        let p = util::cover_path(&cover, true);
        if p.exists() {
            b = b.art_url(util::file_uri(&p.to_string_lossy()));
        }
    }
    b.build()
}

fn status(p: &Player) -> PlaybackStatus {
    match p.state() {
        PlayState::Playing => PlaybackStatus::Playing,
        PlayState::Paused => PlaybackStatus::Paused,
        PlayState::Stopped => PlaybackStatus::Stopped,
    }
}

fn loop_status(r: Repeat) -> LoopStatus {
    match r {
        Repeat::Off => LoopStatus::None,
        Repeat::All => LoopStatus::Playlist,
        Repeat::One => LoopStatus::Track,
    }
}

pub fn start(
    player: Rc<Player>,
    library: Rc<Library>,
    raise: impl Fn() + 'static,
    quit: impl Fn() + 'static,
) {
    glib::spawn_future_local(async move {
        let Ok(mp) = Mpris::builder("umusic")
            .identity(util::APP_NAME)
            .desktop_entry(util::APP_ID)
            .can_play(true)
            .can_pause(true)
            .can_go_next(true)
            .can_go_previous(true)
            .can_seek(true)
            .can_control(true)
            .can_raise(true)
            .can_quit(true)
            .playback_status(status(&player))
            .loop_status(loop_status(player.repeat()))
            .shuffle(player.shuffle())
            .volume(player.volume())
            .metadata(metadata(&player, &library))
            .build()
            .await
        else {
            return;
        };
        let mp = Rc::new(mp);

        let p = player.clone();
        mp.connect_play_pause(move |_| p.toggle());
        let p = player.clone();
        mp.connect_play(move |_| p.play());
        let p = player.clone();
        mp.connect_pause(move |_| p.pause());
        let p = player.clone();
        mp.connect_stop(move |_| p.stop());
        let p = player.clone();
        mp.connect_next(move |_| p.next());
        let p = player.clone();
        mp.connect_previous(move |_| p.previous());
        let p = player.clone();
        mp.connect_seek(move |_, offset| p.seek_by(offset.as_micros() as f64 / 1e6));
        let p = player.clone();
        mp.connect_set_position(move |_, _, pos| p.seek(pos.as_micros() as f64 / 1e6));
        let p = player.clone();
        mp.connect_set_volume(move |_, v| p.set_volume(v));
        let p = player.clone();
        mp.connect_set_shuffle(move |_, s| p.set_shuffle(s));
        let p = player.clone();
        mp.connect_set_loop_status(move |_, l| {
            p.set_repeat(match l {
                LoopStatus::None => Repeat::Off,
                LoopStatus::Playlist => Repeat::All,
                LoopStatus::Track => Repeat::One,
            })
        });
        mp.connect_raise(move |_| raise());
        mp.connect_quit(move |_| quit());

        glib::spawn_future_local(mp.run());

        let weak_player = Rc::downgrade(&player);
        let lib = library.clone();
        let mp2 = mp.clone();
        player.subscribe(move |e| {
            let Some(p) = weak_player.upgrade() else { return };
            let mp = mp2.clone();
            match e {
                PlayerEvent::TrackChanged => {
                    let md = metadata(&p, &lib);
                    glib::spawn_future_local(async move {
                        let _ = mp.set_metadata(md).await;
                    });
                }
                PlayerEvent::StateChanged => {
                    let st = status(&p);
                    let pos = p.position().unwrap_or(0.0);
                    mp.set_position(Time::from_micros((pos * 1e6) as i64));
                    glib::spawn_future_local(async move {
                        let _ = mp.set_playback_status(st).await;
                    });
                }
                PlayerEvent::Seeked => {
                    let pos = p.position().unwrap_or(0.0);
                    let t = Time::from_micros((pos * 1e6) as i64);
                    mp.set_position(t);
                    glib::spawn_future_local(async move {
                        let _ = mp.seeked(t).await;
                    });
                }
                PlayerEvent::ModeChanged => {
                    let (s, r) = (p.shuffle(), loop_status(p.repeat()));
                    glib::spawn_future_local(async move {
                        let _ = mp.set_shuffle(s).await;
                        let _ = mp.set_loop_status(r).await;
                    });
                }
                PlayerEvent::VolumeChanged => {
                    let v = if p.muted() { 0.0 } else { p.volume() };
                    glib::spawn_future_local(async move {
                        let _ = mp.set_volume(v).await;
                    });
                }
                _ => {}
            }
        });

        let weak_player = Rc::downgrade(&player);
        glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
            let Some(p) = weak_player.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if let Some(pos) = p.position() {
                mp.set_position(Time::from_micros((pos * 1e6) as i64));
            }
            glib::ControlFlow::Continue
        });
    });
}
