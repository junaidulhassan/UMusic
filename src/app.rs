use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

use crate::ctx::{Ctx, Event};
use crate::db::TrackRecord;
use crate::library::scanner::{self, ScanCmd, ScanEvent};
use crate::player::mpris;
use crate::ui::window::MainWindow;
use crate::ui::{dialogs, preferences};
use crate::util;

type State = Rc<RefCell<Option<(Rc<Ctx>, Rc<MainWindow>)>>>;

pub fn run() -> glib::ExitCode {
    gio::resources_register_include!("umusic.gresource").expect("failed to register resources");
    let app = adw::Application::builder()
        .application_id(util::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .resource_base_path("/io/github/umusic/UMusic")
        .build();
    let state: State = Rc::default();

    app.connect_startup(|_| {
        let _ = gst::init();
        glib::set_application_name(util::APP_NAME);
        gtk::Window::set_default_icon_name(util::APP_ID);
    });

    let st = state.clone();
    app.connect_activate(move |app| {
        ensure(app, &st);
    });

    let st = state.clone();
    app.connect_open(move |app, files, _| {
        let (ctx, _) = ensure(app, &st);
        open_files(&ctx, files);
    });

    let st = state.clone();
    app.connect_shutdown(move |_| {
        if let Some((ctx, _)) = st.borrow().as_ref() {
            ctx.save_state();
            ctx.player.shutdown();
        }
    });

    app.run()
}

fn ensure(app: &adw::Application, state: &State) -> (Rc<Ctx>, Rc<MainWindow>) {
    if let Some((c, w)) = state.borrow().as_ref() {
        w.present();
        return (c.clone(), w.clone());
    }
    let (tx, rx) = async_channel::unbounded::<ScanEvent>();
    let ctx = Ctx::new(app, tx);
    preferences::apply_theme(ctx.settings.borrow().theme);
    let win = MainWindow::new(&ctx);
    setup_actions(app, &ctx);
    pump_scanner(&ctx, rx);

    let w = Rc::downgrade(&win);
    let a = app.clone();
    mpris::start(
        ctx.player.clone(),
        ctx.library.clone(),
        move || {
            if let Some(w) = w.upgrade() {
                w.present();
            }
        },
        move || a.quit(),
    );

    if ctx.settings.borrow().first_run_done {
        ctx.configure_scanner();
        ctx.scanner.send(ScanCmd::Load);
    } else {
        ctx.library.loaded.set(false);
    }
    win.present();
    *state.borrow_mut() = Some((ctx.clone(), win.clone()));
    (ctx, win)
}

fn pump_scanner(ctx: &Rc<Ctx>, rx: async_channel::Receiver<ScanEvent>) {
    let weak = Rc::downgrade(ctx);
    glib::spawn_future_local(async move {
        let mut restored = false;
        while let Ok(ev) = rx.recv().await {
            let Some(ctx) = weak.upgrade() else { break };
            match ev {
                ScanEvent::Loaded { tracks, covers } => {
                    ctx.library.set_loaded(tracks, covers);
                    if !restored {
                        restored = true;
                        let (queue, index, pos) = {
                            let s = ctx.settings.borrow();
                            (s.queue.clone(), s.queue_index, s.position)
                        };
                        if ctx.player.current().is_none() {
                            ctx.player.restore(queue, index, pos);
                        }
                        ctx.scanner.send(ScanCmd::Scan { force: false });
                    }
                }
                ScanEvent::Progress { text, fraction } => {
                    ctx.scanning.set(true);
                    ctx.library.scanning.set(true);
                    *ctx.scan_text.borrow_mut() = text.clone();
                    ctx.emit(Event::ScanProgress(text, fraction));
                }
                ScanEvent::Upserted(recs) => ctx.library.upsert(recs),
                ScanEvent::Removed(ids) => ctx.library.remove(&ids),
                ScanEvent::Covers(c) => ctx.library.add_colors(c),
                ScanEvent::Finished { added, removed } => {
                    let first = !ctx.library.loaded.get();
                    ctx.scanning.set(false);
                    ctx.library.scanning.set(false);
                    ctx.library.loaded.set(true);
                    ctx.library.schedule();
                    ctx.emit(Event::ScanFinished);
                    if first {
                        let n = ctx.library.tracks.borrow().len();
                        ctx.toast(&format!("Found {} in your library", util::plural(n, "song", "songs")));
                    } else if added > 0 || removed > 0 {
                        let mut parts = Vec::new();
                        if added > 0 {
                            parts.push(format!("{} added", util::plural(added, "song", "songs")));
                        }
                        if removed > 0 {
                            parts.push(format!("{} removed", util::fmt_count(removed)));
                        }
                        ctx.toast(&format!("Library updated · {}", parts.join(", ")));
                    }
                }
            }
        }
    });
}

fn setup_actions(app: &adw::Application, ctx: &Rc<Ctx>) {
    let add = |name: &str, f: Box<dyn Fn()>| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        app.add_action(&a);
    };
    let c = ctx.clone();
    add("preferences", Box::new(move || preferences::show(&c)));
    let c = ctx.clone();
    add("about", Box::new(move || dialogs::about(&c)));
    let c = ctx.clone();
    add("shortcuts", Box::new(move || dialogs::shortcuts(&c)));
    let c = ctx.clone();
    add("rescan", Box::new(move || {
        c.rescan(false);
        c.toast("Scanning your library…");
    }));
    let c = ctx.clone();
    let a = app.clone();
    add("quit", Box::new(move || {
        c.save_state();
        a.quit();
    }));
    app.set_accels_for_action("app.preferences", &["<Ctrl>comma"]);
    app.set_accels_for_action("app.shortcuts", &["<Ctrl>question"]);
    app.set_accels_for_action("app.quit", &["<Ctrl>q"]);
}

pub fn open_files(ctx: &Rc<Ctx>, files: &[gio::File]) {
    let mut ids = Vec::new();
    for f in files {
        let Some(p) = f.path() else { continue };
        if !p.is_file() || !util::is_audio(&p) {
            continue;
        }
        let ps = p.to_string_lossy().into_owned();
        if let Some(t) = ctx.library.track_by_path(&ps) {
            ids.push(t.id);
            continue;
        }
        let (mtime, size) = std::fs::metadata(&p)
            .map(|m| {
                (
                    m.modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0),
                    m.len() as i64,
                )
            })
            .unwrap_or((0, 0));
        let meta = scanner::read_track(&ps, mtime, size, None);
        let t = ctx.library.add_temporary(TrackRecord {
            id: 0,
            meta,
            added_at: util::now(),
            play_count: 0,
            last_played: 0,
            favorite: false,
        });
        ids.push(t.id);
    }
    if !ids.is_empty() {
        ctx.player.play_ids(ids, Some(0));
    }
}
