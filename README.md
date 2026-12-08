# UMusic

UMusic is a fast, modern music player for Ubuntu and GNOME, written in Rust with GTK 4, libadwaita and GStreamer. It finds every song on the drives you choose, organizes them into a clean library, and plays them with studio-style sound controls inside a native GNOME interface.

## Features

**Finding your music**
- First-run screen that lists every drive (system, internal SSD/HDD, USB) with its size, so you choose what gets scanned
- Fast parallel scanning of whole drives, skipping system folders and other mounted drives
- Incremental rescans that only read new or changed files, plus live folder watching
- Add extra folders, exclude folders, and hide short clips such as system sounds
- MP3, FLAC, Ogg Vorbis, Opus, M4A/AAC, ALAC, WAV, AIFF, WMA, APE, WavPack and more

**Library**
- Home with recently played, recently added, most played and genre shortcuts
- Songs, Albums, Artists, Genres, Folders, Favorites and Playlists
- Album art and dominant colors extracted from tags or folder images
- Instant search and sorting by title, artist, album, date added, duration or play count
- Smooth with very large libraries thanks to virtualized lists and lazy cover loading

**Playback**
- Gapless playback, optional crossfade and ReplayGain
- Shuffle, repeat all, repeat one and a queue with drag-and-drop reordering
- Resumes the last song, position and queue when you reopen the app

**Sound**
- 10-band equalizer with presets and your own saved presets
- Speed and pitch that work independently
- Reverb, room size, smoothness (soft compression) and bass boost
- One-tap moods: Slowed + Reverb, Nightcore, Lo-fi, Peaceful, Smooth and 8D Audio, with smooth gliding transitions between them
- Every effect applies instantly while the song keeps playing

**Design**
- Native GNOME look with System, Light and Dark styles
- Accent colors that follow the playing album's artwork
- Now Playing screen with large artwork, blurred backdrop and a flowing sound-wave visualizer that takes on the album's colors
- Smooth transitions, animated controls and an adaptive layout for small windows

**Managing music**
- Favorites, playlists, play counts and song details
- Remove songs from the library or move files to the Trash (always recoverable)
- Open the containing folder from any song

**System integration**
- Media keys and GNOME's media controls through MPRIS
- Song change notifications
- "Open With UMusic" for audio files and drag-and-drop from Files

## Install

```bash
sudo apt install ./umusic_1.0.7-1_amd64.deb
```

UMusic then appears in the GNOME app grid. To remove it:

```bash
sudo apt remove umusic
```

## Runtime requirements

- Ubuntu 26.04 LTS or another distribution with GTK 4.20+, libadwaita 1.9+ and GStreamer 1.24+
- GStreamer base, good and bad plugins (installed automatically with the package)
- `gstreamer1.0-libav` is recommended for extra formats such as WMA and ALAC

## Build from source

Install Rust 1.88 or newer from [rustup.rs](https://rustup.rs), then the build dependencies:

```bash
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-plugins-good gstreamer1.0-plugins-bad
```

Build and run:

```bash
cargo build --release
./target/release/umusic
```

Build the Debian package:

```bash
cargo install cargo-deb
cargo deb
```

The package is written to `target/debian/`.

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Play / Pause | Space |
| Next / Previous song | Ctrl + Right / Ctrl + Left |
| Seek forward / backward | Shift + Right / Shift + Left |
| Volume up / down | Ctrl + Up / Ctrl + Down |
| Mute | Ctrl + M |
| Shuffle / Repeat | Ctrl + S / Ctrl + R |
| Add to Favorites | Ctrl + L |
| Search | Ctrl + F |
| Now Playing | Ctrl + P |
| Sound effects | Ctrl + E |
| New playlist | Ctrl + N |
| Preferences | Ctrl + , |
| All shortcuts | Ctrl + ? |

## Where UMusic keeps its data

| What | Location |
| --- | --- |
| Settings | `~/.config/umusic/settings.json` |
| Library database | `~/.local/share/umusic/library.db` |
| Album art cache | `~/.cache/umusic/covers/` |

Deleting these resets UMusic to its first-run state. Your music files are never modified.

## Author

Developed and owned by **Junaid Ul Hassan**.

## License

GPL-3.0-or-later
