//! Sözlük: the TDK Güncel Türkçe Sözlük on the desktop, offline.
#![cfg_attr(not(test), windows_subsystem = "windows")]
// Drawing calls take a rectangle plus its style; grouping them would only hide that.
#![allow(clippy::too_many_arguments)]

mod app;
mod check;
mod dict;
mod download;
mod draw;
mod history;
mod instance;
mod lang;
mod launch;
mod prefs;
mod theme;
mod turkish;
mod widgets;

use mdshared_ui::host::{self, Config};

/// The launch options are in [`launch::Launch`]. Only one Sözlük runs: a second launch hands its
/// command line to the first and ends ([`instance`]).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let launch = launch::Launch::parse(&args);
    if launch.demo {
        prefs::DEMO.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    // Before `Sozluk::new`, which puts a downloaded dictionary in place.
    let instance = match instance::claim(launch.demo, &args) {
        instance::Claim::First(instance) => instance,
        instance::Claim::HandedOver => return,
    };
    let mut app = app::Sozluk::new();
    app.instance = instance;
    app.apply_launch(&launch);
    app.demo_switch = launch.demo_switch;
    let (w, h) = app.prefs.window_size();
    let config = Config::new("Sözlük")
        .size(w, h)
        .min_size(380.0, 520.0)
        .app_id("sozluk")
        // Minimised or in the tray, the window gives its drawing buffers and caches back.
        .release_when_hidden(true)
        .dark(app.dark());
    if let Err(e) = host::run(config, app) {
        eprintln!("sozluk: {e}");
        std::process::exit(1);
    }
}
