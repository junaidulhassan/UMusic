use adw::prelude::*;
use gtk::gio;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use crate::ctx::Ctx;
use crate::library::drives;
use crate::ui::widgets;
use crate::util;

pub fn drive_subtitle(d: &drives::Drive) -> String {
    let mut parts = vec![d.mount.to_string_lossy().into_owned()];
    if d.total > 0 {
        parts.push(format!(
            "{} free of {}",
            util::fmt_size(d.free),
            util::fmt_size(d.total)
        ));
    }
    parts.push(d.kind_label().to_string());
    parts.join(" · ")
}

pub fn pick_folder(ctx: &Rc<Ctx>, title: &str, on_pick: impl Fn(PathBuf) + 'static) {
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    let win = ctx.window();
    dialog.select_folder(win.as_ref(), None::<&gio::Cancellable>, move |res| {
        if let Ok(f) = res
            && let Some(p) = f.path()
        {
            on_pick(p);
        }
    });
}

pub fn build(ctx: &Rc<Ctx>, on_done: impl Fn() + 'static) -> gtk::Widget {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .css_classes(["welcome"])
        .build();
    let icon = gtk::Image::builder()
        .icon_name(util::APP_ID)
        .pixel_size(128)
        .css_classes(["welcome-icon"])
        .build();
    content.append(&icon);
    let title = gtk::Label::builder()
        .label("Welcome to UMusic")
        .css_classes(["title-1"])
        .build();
    let body = gtk::Label::builder()
        .label("Choose where UMusic should look for music. It will find every song on the drives you pick and keep your library up to date automatically.")
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["dim-label", "body"])
        .build();
    let texts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();
    texts.append(&title);
    texts.append(&body);
    content.append(&texts);

    let selected: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    let drives_group = adw::PreferencesGroup::builder()
        .title("Drives")
        .description("Turn off any drive you don't want scanned")
        .build();
    for d in drives::list_drives() {
        let row = adw::SwitchRow::builder()
            .title(&d.label)
            .subtitle(drive_subtitle(&d))
            .active(true)
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(d.icon()));
        selected.borrow_mut().push(d.mount.clone());
        let sel = selected.clone();
        let mount = d.mount.clone();
        row.connect_active_notify(move |r| {
            let mut s = sel.borrow_mut();
            s.retain(|p| *p != mount);
            if r.is_active() {
                s.push(mount.clone());
            }
        });
        drives_group.add(&row);
    }
    content.append(&drives_group);

    let folders: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    let folders_group = adw::PreferencesGroup::builder()
        .title("Other Folders")
        .description("Add folders on network shares or anywhere else")
        .build();
    let add = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text("Add Folder")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    folders_group.set_header_suffix(Some(&add));
    let c = ctx.clone();
    let fg = folders_group.clone();
    let fl = folders.clone();
    add.connect_clicked(move |_| {
        let fg = fg.clone();
        let fl = fl.clone();
        pick_folder(&c, "Add Music Folder", move |p| {
            if fl.borrow().contains(&p) {
                return;
            }
            fl.borrow_mut().push(p.clone());
            let row = adw::ActionRow::builder()
                .title(p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
                .subtitle(p.to_string_lossy())
                .build();
            row.add_prefix(&gtk::Image::from_icon_name("folder-music-symbolic"));
            let remove = widgets::icon_button("user-trash-symbolic", "Remove");
            let fl2 = fl.clone();
            let fg2 = fg.clone();
            let r2 = row.clone();
            remove.connect_clicked(move |_| {
                fl2.borrow_mut().retain(|x| *x != p);
                fg2.remove(&r2);
            });
            row.add_suffix(&remove);
            fg.add(&row);
        });
    });
    content.append(&folders_group);

    let start = gtk::Button::builder()
        .label("Start Listening")
        .halign(gtk::Align::Center)
        .css_classes(["pill", "suggested-action", "welcome-start"])
        .build();
    let c = ctx.clone();
    start.connect_clicked(move |_| {
        let mut roots = selected.borrow().clone();
        for f in folders.borrow().iter() {
            if !roots.iter().any(|r| f.starts_with(r)) {
                roots.push(f.clone());
            }
        }
        if roots.is_empty() {
            c.toast("Pick at least one drive or folder");
            return;
        }
        c.update_settings(|s| {
            s.roots = roots;
            s.first_run_done = true;
        });
        c.rescan(false);
        on_done();
    });
    content.append(&start);

    let clamp = adw::Clamp::builder()
        .maximum_size(600)
        .child(&content)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .child(&clamp)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(
        &adw::HeaderBar::builder()
            .show_title(false)
            .css_classes(["flat"])
            .build(),
    );
    view.set_content(Some(&scroller));
    view.upcast()
}
