use adw::prelude::*;
use std::rc::Rc;

use crate::ctx::Ctx;
use crate::library::Track;
use crate::util;

pub fn prompt(ctx: &Rc<Ctx>, title: &str, initial: &str, confirm: &str, on_ok: impl Fn(String) + 'static) {
    let dialog = adw::AlertDialog::new(Some(title), None);
    let entry = gtk::Entry::builder()
        .text(initial)
        .placeholder_text("Name")
        .activates_default(true)
        .build();
    dialog.set_extra_child(Some(&entry));
    dialog.add_responses(&[("cancel", "_Cancel"), ("ok", confirm)]);
    dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("ok"));
    dialog.set_close_response("cancel");
    dialog.set_response_enabled("ok", !initial.trim().is_empty());
    let d = dialog.clone();
    entry.connect_changed(move |e| {
        d.set_response_enabled("ok", !e.text().trim().is_empty());
    });
    let e = entry.clone();
    dialog.connect_response(None, move |_, resp| {
        if resp == "ok" {
            let name = e.text().trim().to_string();
            if !name.is_empty() {
                on_ok(name);
            }
        }
    });
    dialog.present(ctx.window().as_ref());
    entry.grab_focus();
}

pub fn confirm(
    ctx: &Rc<Ctx>,
    heading: &str,
    body: &str,
    action: &str,
    on_ok: impl Fn() + 'static,
) {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_responses(&[("cancel", "_Cancel"), ("ok", action)]);
    dialog.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(None, move |_, resp| {
        if resp == "ok" {
            on_ok();
        }
    });
    dialog.present(ctx.window().as_ref());
}

pub fn confirm_trash(ctx: &Rc<Ctx>, tracks: Vec<Rc<Track>>) {
    if tracks.is_empty() {
        return;
    }
    let heading = if tracks.len() == 1 {
        "Move Song to Trash?".to_string()
    } else {
        format!("Move {} Songs to Trash?", tracks.len())
    };
    let body = if tracks.len() == 1 {
        format!(
            "“{}” will be moved to the Trash and removed from your library. You can restore it from the Trash later.",
            tracks[0].title
        )
    } else {
        "The selected files will be moved to the Trash and removed from your library. You can restore them from the Trash later.".to_string()
    };
    let c = ctx.clone();
    confirm(ctx, &heading, &body, "_Move to Trash", move || {
        c.trash_tracks(tracks.clone());
    });
}

fn prop_row(title: &str, value: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .title(title)
        .subtitle(if value.is_empty() { "—" } else { value })
        .subtitle_selectable(true)
        .css_classes(["property"])
        .build()
}

pub fn track_details(ctx: &Rc<Ctx>, t: &Rc<Track>) {
    let page = adw::PreferencesPage::new();
    let info = adw::PreferencesGroup::new();
    info.add(&prop_row("Title", &t.title));
    info.add(&prop_row("Artist", &t.artist));
    info.add(&prop_row("Album", t.album_name()));
    if !t.album_artist.is_empty() {
        info.add(&prop_row("Album Artist", &t.album_artist));
    }
    info.add(&prop_row("Genre", &t.genre));
    if t.year > 0 {
        info.add(&prop_row("Year", &t.year.to_string()));
    }
    if t.track_no > 0 {
        let v = if t.disc_no > 0 {
            format!("{} · Disc {}", t.track_no, t.disc_no)
        } else {
            t.track_no.to_string()
        };
        info.add(&prop_row("Track", &v));
    }
    page.add(&info);

    let tech = adw::PreferencesGroup::builder().title("File").build();
    tech.add(&prop_row("Duration", &util::fmt_time(t.duration)));
    tech.add(&prop_row("Format", &t.format));
    if t.bitrate > 0 {
        tech.add(&prop_row("Bitrate", &format!("{} kbps", t.bitrate)));
    }
    if t.sample_rate > 0 {
        tech.add(&prop_row(
            "Sample Rate",
            &format!("{:.1} kHz", t.sample_rate as f64 / 1000.0),
        ));
    }
    if t.channels > 0 {
        let ch = match t.channels {
            1 => "Mono".to_string(),
            2 => "Stereo".to_string(),
            n => format!("{n} channels"),
        };
        tech.add(&prop_row("Channels", &ch));
    }
    if t.bit_depth > 0 {
        tech.add(&prop_row("Bit Depth", &format!("{} bit", t.bit_depth)));
    }
    tech.add(&prop_row("Size", &util::fmt_size(t.size.max(0) as u64)));
    tech.add(&prop_row("Location", &t.path));
    page.add(&tech);

    let stats = adw::PreferencesGroup::builder().title("Listening").build();
    stats.add(&prop_row("Play Count", &t.play_count.get().to_string()));
    if t.last_played.get() > 0 {
        let s = gtk::glib::DateTime::from_unix_local(t.last_played.get())
            .ok()
            .and_then(|d| d.format("%e %B %Y, %H:%M").ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        stats.add(&prop_row("Last Played", &s));
    }
    if t.added_at > 0 {
        let s = gtk::glib::DateTime::from_unix_local(t.added_at)
            .ok()
            .and_then(|d| d.format("%e %B %Y").ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        stats.add(&prop_row("Added", &s));
    }
    page.add(&stats);

    let open = gtk::Button::builder()
        .label("Open Containing Folder")
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .margin_bottom(12)
        .build();
    let c = ctx.clone();
    let tt = t.clone();
    open.connect_clicked(move |_| c.open_folder(&tt));
    let actions = adw::PreferencesGroup::new();
    actions.add(&open);
    page.add(&actions);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title("Song Details")
        .content_width(480)
        .content_height(640)
        .child(&view)
        .build();
    dialog.present(ctx.window().as_ref());
}

pub fn about(ctx: &Rc<Ctx>) {
    let dialog = adw::AboutDialog::builder()
        .application_name(util::APP_NAME)
        .application_icon(util::APP_ID)
        .developer_name("Junaid Ul Hassan")
        .developers(["Junaid Ul Hassan"])
        .copyright("© 2026 Junaid Ul Hassan")
        .version(env!("CARGO_PKG_VERSION"))
        .comments("A fast, modern music player for GNOME. UMusic finds every song on your drives and plays it with gapless playback, a 10-band equalizer and mood effects.")
        .license_type(gtk::License::Gpl30)
        .website("https://github.com/umusic/umusic")
        .build();
    dialog.present(ctx.window().as_ref());
}

pub fn shortcuts(ctx: &Rc<Ctx>) {
    let dialog = adw::ShortcutsDialog::new();
    let playback = adw::ShortcutsSection::new(Some("Playback"));
    for (t, a) in [
        ("Play / Pause", "space"),
        ("Next Song", "<Ctrl>Right"),
        ("Previous Song", "<Ctrl>Left"),
        ("Seek Forward", "<Shift>Right"),
        ("Seek Backward", "<Shift>Left"),
        ("Volume Up", "<Ctrl>Up"),
        ("Volume Down", "<Ctrl>Down"),
        ("Mute", "<Ctrl>m"),
        ("Toggle Shuffle", "<Ctrl>s"),
        ("Cycle Repeat", "<Ctrl>r"),
        ("Add to Favorites", "<Ctrl>l"),
    ] {
        playback.add(adw::ShortcutsItem::new(t, a));
    }
    dialog.add(playback);
    let general = adw::ShortcutsSection::new(Some("General"));
    for (t, a) in [
        ("Search", "<Ctrl>f"),
        ("Now Playing", "<Ctrl>p"),
        ("Sound Effects", "<Ctrl>e"),
        ("New Playlist", "<Ctrl>n"),
        ("Preferences", "<Ctrl>comma"),
        ("Keyboard Shortcuts", "<Ctrl>question"),
        ("Quit", "<Ctrl>q"),
    ] {
        general.add(adw::ShortcutsItem::new(t, a));
    }
    dialog.add(general);
    dialog.present(ctx.window().as_ref());
}
