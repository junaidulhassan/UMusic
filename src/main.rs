mod app;
mod config;
mod ctx;
mod db;
mod library;
mod player;
mod ui;
mod util;

fn main() -> gtk::glib::ExitCode {
    app::run()
}
