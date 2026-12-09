//! Sözlük: the TDK Güncel Türkçe Sözlük on the desktop, offline.
#![cfg_attr(not(test), windows_subsystem = "windows")]
// Drawing calls take a rectangle plus its style; grouping them would only hide that.
#![allow(clippy::too_many_arguments)]

mod app;
mod autostart;
mod check;
mod dict;
mod download;
mod draw;
mod history;
mod hotkey;
mod instance;
mod lang;
mod launch;
mod ozel;
mod prefs;
mod theme;
mod turkish;
mod update;
mod widgets;

use mdshared_ui::host::{self, Config};

/// The launch options are in [`launch::Launch`]. Only one Sözlük runs: a second launch hands its
/// command line to the first and ends ([`instance`]). `--install-update` installs a newer version
/// without a window (on macOS, Windows and the Linux AppImage), `--update-failed` is what the Windows
/// setup adds when an update did not finish, and `--update-manifest-env` lets the window's own update
/// check read the manifest named in the environment, as a debug build always does.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Before anything else: no window, no settings, no download of the dictionary, and no hand-over
    // to a Sözlük that is already running.
    if args.iter().any(|a| a == "--install-update") {
        #[cfg(windows)]
        std::process::exit(update::install_and_restart_windows());
        #[cfg(not(windows))]
        std::process::exit(mdshared_app::updater::install_and_restart(
            &update::APP,
            &update::fetch,
        ));
    }
    // A release build ignores a manifest variable that was only left in the environment; whoever
    // tries a release in the window asks for it here. A second launch does not hand this over.
    if args.iter().any(|a| a == "--update-manifest-env") {
        mdshared_app::updater::allow_manifest_env();
    }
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
    app.start_in_tray = launch.tray;
    // Only a first launch: the setup starts this copy again after it did not finish.
    if launch.update_failed
        && let Some(u) = app.updater.as_mut()
    {
        u.setup_failed();
    }
    let (w, h) = app.prefs.window_size();
    let config = Config::new("Sözlük")
        .size(w, h)
        .min_size(380.0, 520.0)
        .app_id("sozluk")
        .background(launch.demo && launch.demo_shot.is_some())
        // Minimised or in the tray, the window gives its drawing buffers and caches back.
        .release_when_hidden(true)
        .dark(app.dark());
    let restart = app.restart.clone();
    if let Err(e) = host::run(config, app) {
        eprintln!("sozluk: {e}");
        std::process::exit(1);
    }
    // After an update: the window is closed and the settings are written, so the new version
    // starts now (on Windows, by running the setup program that installs it).
    if let Some(restart) = restart.take()
        && let Err(e) = restart.run()
    {
        eprintln!("sozluk: could not start the new version: {e}");
    }
}
