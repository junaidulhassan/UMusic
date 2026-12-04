use adw::prelude::*;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::config::Theme;
use crate::ctx::Ctx;
use crate::db;
use crate::library::drives;
use crate::ui::welcome::{drive_subtitle, pick_folder};
use crate::ui::widgets;

pub fn apply_theme(theme: Theme) {
    let sm = adw::StyleManager::default();
    sm.set_color_scheme(match theme {
        Theme::System => adw::ColorScheme::Default,
        Theme::Light => adw::ColorScheme::ForceLight,
        Theme::Dark => adw::ColorScheme::ForceDark,
    });
}

fn folder_row(path: &Path, on_remove: impl Fn() + 'static) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(
            path.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        )
        .subtitle(path.to_string_lossy())
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("folder-symbolic"));
    let remove = widgets::icon_button("user-trash-symbolic", "Remove");
    remove.connect_clicked(move |_| on_remove());
    row.add_suffix(&remove);
    row
}

pub fn show(ctx: &Rc<Ctx>) {
    let dialog = adw::PreferencesDialog::builder()
        .search_enabled(true)
        .build();
    let dirty = Rc::new(Cell::new(false));

    let general = adw::PreferencesPage::builder()
        .title("General")
        .icon_name("preferences-system-symbolic")
        .build();
    let appearance = adw::PreferencesGroup::builder().title("Appearance").build();
    let theme_row = adw::ActionRow::builder().title("Style").build();
    let toggle = adw::ToggleGroup::builder()
        .valign(gtk::Align::Center)
        .homogeneous(true)
        .build();
    for (name, label) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
        toggle.add(adw::Toggle::builder().name(name).label(label).build());
    }
    toggle.set_active_name(Some(match ctx.settings.borrow().theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    }));
    let c = ctx.clone();
    toggle.connect_active_name_notify(move |t| {
        let theme = match t.active_name().as_deref() {
            Some("light") => Theme::Light,
            Some("dark") => Theme::Dark,
            _ => Theme::System,
        };
        apply_theme(theme);
        c.update_settings(|s| s.theme = theme);
    });
    theme_row.add_suffix(&toggle);
    appearance.add(&theme_row);
    let dyn_row = adw::SwitchRow::builder()
        .title("Colors from Album Art")
        .subtitle("Tint the app with the colors of the playing album")
        .active(ctx.settings.borrow().dynamic_colors)
        .build();
    let c = ctx.clone();
    dyn_row.connect_active_notify(move |r| {
        let on = r.is_active();
        c.update_settings(|s| s.dynamic_colors = on);
    });
    appearance.add(&dyn_row);
    let viz_row = adw::SwitchRow::builder()
        .title("Audio Visualizer")
        .subtitle("Show a live sound wave on the Now Playing screen")
        .active(ctx.settings.borrow().visualizer)
        .build();
    let c = ctx.clone();
    viz_row.connect_active_notify(move |r| {
        let on = r.is_active();
        c.update_settings(|s| s.visualizer = on);
    });
    appearance.add(&viz_row);
    general.add(&appearance);
    let notify = adw::PreferencesGroup::builder().title("Notifications").build();
    let notify_row = adw::SwitchRow::builder()
        .title("Song Change Notifications")
        .subtitle("Show a notification when a new song starts while UMusic is in the background")
        .active(ctx.settings.borrow().notifications)
        .build();
    let c = ctx.clone();
    notify_row.connect_active_notify(move |r| {
        let on = r.is_active();
        c.update_settings(|s| s.notifications = on);
    });
    notify.add(&notify_row);
    general.add(&notify);
    dialog.add(&general);

    let library = adw::PreferencesPage::builder()
        .title("Library")
        .icon_name("folder-music-symbolic")
        .build();
    let drives_group = adw::PreferencesGroup::builder()
        .title("Drives")
        .description("UMusic searches the drives you turn on for music")
        .build();
    let roots = ctx.settings.borrow().roots.clone();
    let drive_list = drives::list_drives();
    for d in &drive_list {
        let row = adw::SwitchRow::builder()
            .title(&d.label)
            .subtitle(drive_subtitle(d))
            .active(roots.contains(&d.mount))
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(d.icon()));
        let c = ctx.clone();
        let mount = d.mount.clone();
        let dirty2 = dirty.clone();
        row.connect_active_notify(move |r| {
            let on = r.is_active();
            let m = mount.clone();
            c.update_settings(|s| {
                s.roots.retain(|p| *p != m);
                if on {
                    s.roots.push(m);
                }
            });
            dirty2.set(true);
        });
        drives_group.add(&row);
    }
    library.add(&drives_group);

    let folders_group = adw::PreferencesGroup::builder()
        .title("Folders")
        .description("Extra folders to include")
        .build();
    let add_folder = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text("Add Folder")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    folders_group.set_header_suffix(Some(&add_folder));
    let mounts: Vec<PathBuf> = drive_list.iter().map(|d| d.mount.clone()).collect();
    let extra: Vec<PathBuf> = roots.iter().filter(|r| !mounts.contains(r)).cloned().collect();
    fn add_root_row(ctx: &Rc<Ctx>, group: &adw::PreferencesGroup, p: PathBuf, dirty: Rc<Cell<bool>>) {
        let c = ctx.clone();
        let g = group.clone();
        let p2 = p.clone();
        let row_cell: Rc<std::cell::RefCell<Option<adw::ActionRow>>> = Rc::default();
        let rc = row_cell.clone();
        let row = folder_row(&p, move || {
            let p3 = p2.clone();
            c.update_settings(|s| s.roots.retain(|x| *x != p3));
            dirty.set(true);
            if let Some(r) = rc.borrow().as_ref() {
                g.remove(r);
            }
        });
        *row_cell.borrow_mut() = Some(row.clone());
        group.add(&row);
    }
    for p in extra {
        add_root_row(ctx, &folders_group, p, dirty.clone());
    }
    let c = ctx.clone();
    let fg = folders_group.clone();
    let d2 = dirty.clone();
    add_folder.connect_clicked(move |_| {
        let c2 = c.clone();
        let fg2 = fg.clone();
        let d3 = d2.clone();
        pick_folder(&c, "Add Music Folder", move |p| {
            if c2.settings.borrow().roots.contains(&p) {
                return;
            }
            let p2 = p.clone();
            c2.update_settings(|s| s.roots.push(p2));
            d3.set(true);
            add_root_row(&c2, &fg2, p, d3.clone());
        });
    });
    library.add(&folders_group);

    let excluded_group = adw::PreferencesGroup::builder()
        .title("Excluded Folders")
        .description("Music inside these folders is ignored")
        .build();
    let add_ex = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text("Exclude Folder")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    excluded_group.set_header_suffix(Some(&add_ex));
    fn add_ex_row(ctx: &Rc<Ctx>, group: &adw::PreferencesGroup, p: PathBuf, dirty: Rc<Cell<bool>>) {
        let c = ctx.clone();
        let g = group.clone();
        let p2 = p.clone();
        let row_cell: Rc<std::cell::RefCell<Option<adw::ActionRow>>> = Rc::default();
        let rc = row_cell.clone();
        let row = folder_row(&p, move || {
            let p3 = p2.clone();
            c.update_settings(|s| s.excluded.retain(|x| *x != p3));
            dirty.set(true);
            if let Some(r) = rc.borrow().as_ref() {
                g.remove(r);
            }
        });
        *row_cell.borrow_mut() = Some(row.clone());
        group.add(&row);
    }
    for p in ctx.settings.borrow().excluded.clone() {
        add_ex_row(ctx, &excluded_group, p, dirty.clone());
    }
    let c = ctx.clone();
    let eg = excluded_group.clone();
    let d2 = dirty.clone();
    add_ex.connect_clicked(move |_| {
        let c2 = c.clone();
        let eg2 = eg.clone();
        let d3 = d2.clone();
        pick_folder(&c, "Exclude Folder", move |p| {
            if c2.settings.borrow().excluded.contains(&p) {
                return;
            }
            let p2 = p.clone();
            c2.update_settings(|s| s.excluded.push(p2));
            d3.set(true);
            add_ex_row(&c2, &eg2, p, d3.clone());
        });
    });
    library.add(&excluded_group);

    let filter_group = adw::PreferencesGroup::builder().title("Filtering").build();
    let min_row = adw::SpinRow::builder()
        .title("Ignore Short Clips")
        .subtitle("Hide audio shorter than this many seconds, such as system sounds")
        .adjustment(&gtk::Adjustment::new(
            ctx.settings.borrow().min_duration as f64,
            0.0,
            600.0,
            5.0,
            30.0,
            0.0,
        ))
        .build();
    let c = ctx.clone();
    min_row.connect_value_notify(move |r| {
        let v = r.value() as u32;
        c.update_settings(|s| s.min_duration = v);
        c.library.min_duration.set(v as f64);
        c.library.schedule();
    });
    filter_group.add(&min_row);
    library.add(&filter_group);

    let maint = adw::PreferencesGroup::builder().title("Maintenance").build();
    let rescan = adw::ButtonRow::builder()
        .title("Rescan Library")
        .start_icon_name("view-refresh-symbolic")
        .build();
    let c = ctx.clone();
    let d2 = dirty.clone();
    rescan.connect_activated(move |_| {
        d2.set(false);
        c.rescan(false);
        c.toast("Scanning your library…");
    });
    maint.add(&rescan);
    let reread = adw::ButtonRow::builder()
        .title("Re-read All Song Tags")
        .start_icon_name("document-edit-symbolic")
        .build();
    let c = ctx.clone();
    let d2 = dirty.clone();
    reread.connect_activated(move |_| {
        d2.set(false);
        c.covers.clear();
        c.rescan(true);
        c.toast("Reading all song tags again…");
    });
    maint.add(&reread);
    let hidden = db::hidden_count(&ctx.conn.borrow());
    if hidden > 0 {
        let restore = adw::ButtonRow::builder()
            .title(format!("Restore {} Removed Songs", hidden))
            .start_icon_name("edit-undo-symbolic")
            .build();
        let c = ctx.clone();
        restore.connect_activated(move |r| {
            let n = db::unhide_all(&c.conn.borrow());
            r.set_sensitive(false);
            c.scanner.send(crate::library::scanner::ScanCmd::Load);
            c.toast(&format!("Restored {} songs", n));
        });
        maint.add(&restore);
    }
    library.add(&maint);
    dialog.add(&library);

    let playback = adw::PreferencesPage::builder()
        .title("Playback")
        .icon_name("media-playback-start-symbolic")
        .build();
    let pg = adw::PreferencesGroup::builder().title("Transitions").build();
    let gapless = adw::SwitchRow::builder()
        .title("Gapless Playback")
        .subtitle("Play the next song with no silence in between")
        .active(ctx.settings.borrow().gapless)
        .build();
    let c = ctx.clone();
    gapless.connect_active_notify(move |r| {
        let on = r.is_active();
        c.player.set_gapless(on);
        c.update_settings(|s| s.gapless = on);
    });
    pg.add(&gapless);
    let crossfade = adw::SpinRow::builder()
        .title("Crossfade")
        .subtitle("Seconds to blend songs together, 0 turns it off")
        .adjustment(&gtk::Adjustment::new(
            ctx.settings.borrow().crossfade as f64,
            0.0,
            12.0,
            1.0,
            2.0,
            0.0,
        ))
        .build();
    let c = ctx.clone();
    crossfade.connect_value_notify(move |r| {
        let v = r.value() as u32;
        c.player.set_crossfade(v);
        c.update_settings(|s| s.crossfade = v);
    });
    pg.add(&crossfade);
    playback.add(&pg);
    let vg = adw::PreferencesGroup::builder().title("Volume").build();
    let rg = adw::SwitchRow::builder()
        .title("ReplayGain")
        .subtitle("Even out loudness between songs using ReplayGain tags. Applies from the next song you choose.")
        .active(ctx.settings.borrow().replaygain)
        .build();
    let c = ctx.clone();
    rg.connect_active_notify(move |r| {
        let on = r.is_active();
        c.player.set_replaygain(on);
        c.update_settings(|s| s.replaygain = on);
    });
    vg.add(&rg);
    playback.add(&vg);
    dialog.add(&playback);

    let c = ctx.clone();
    dialog.connect_closed(move |_| {
        if dirty.get() {
            c.rescan(false);
        }
    });
    dialog.present(ctx.window().as_ref());
}
