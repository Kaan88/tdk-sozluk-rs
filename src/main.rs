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
mod reverse;
mod theme;
mod turkish;
mod update;
mod widgets;

use mdshared_ui::desktop_entry;
use mdshared_ui::host::{self, Config};

/// The window's Wayland app id and X11 class, which the desktop entry's file name, icon name and
/// `StartupWMClass` repeat, so the launcher and the task bar match the window to its entry.
const APP_ID: &str = "sozluk";

/// What an AppImage writes about itself under the user's data folder on a launch
/// ([`desktop_entry::ensure`]): `applications/sozluk.desktop` and the 256 px icon, so Sözlük is in
/// the application menu with its icon. The same names, icon and categories as the entry inside the
/// image (`tools/package-appimage.sh`). No file types: Sözlük opens no files from a file manager.
const DESKTOP_ENTRY: desktop_entry::Spec = desktop_entry::Spec {
    name: APP_ID,
    display_name: "Sözlük",
    comment: "Offline TDK Turkish dictionary",
    icon_png: include_bytes!("../assets/icon-256.png"),
    mime_types: &[],
    categories: &["Office", "Dictionary"],
};

/// The rest of the packaged entry's texts: its generic name and keywords, and the Turkish ones.
const DESKTOP_EXTRA: desktop_entry::Extra = desktop_entry::Extra {
    generic_name: "Dictionary",
    keywords: &["dictionary", "turkish", "tdk", "sözlük"],
    translations: &[desktop_entry::Translation {
        locale: "tr",
        name: "",
        comment: "Çevrim dışı TDK Güncel Türkçe Sözlük",
        generic_name: "Sözlük",
        keywords: &[],
    }],
};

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
    // Only from an AppImage (`$APPIMAGE`), on a thread of its own, and never for a trial run.
    // Nothing on Windows; on macOS there is no `$APPIMAGE`.
    if !launch.demo {
        desktop_entry::ensure_with(DESKTOP_ENTRY, DESKTOP_EXTRA);
    }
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
        .min_size(prefs::MIN_SIZE.0, prefs::MIN_SIZE.1)
        .app_id(APP_ID)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_entry_names_the_window_class_and_the_packaged_entry() {
        assert_eq!(DESKTOP_ENTRY.name, APP_ID);
        let package = include_str!("../tools/package-appimage.sh");
        assert!(package.contains("sozluk.desktop"));
        assert!(package.contains("Icon=sozluk\n"));
        assert!(package.contains(&format!("StartupWMClass={APP_ID}\n")));
        assert!(package.contains("Categories=Office;Dictionary;"));
    }

    /// The entry written at run time says what the packaged one says, in Turkish too.
    #[test]
    fn the_written_entry_has_the_packaged_entrys_texts() {
        let package = include_str!("../tools/package-appimage.sh");
        let list = |items: &[&str]| items.iter().map(|i| format!("{i};")).collect::<String>();
        let tr = &DESKTOP_EXTRA.translations[0];
        for line in [
            format!("Name={}", DESKTOP_ENTRY.display_name),
            format!("Comment={}", DESKTOP_ENTRY.comment),
            format!("GenericName={}", DESKTOP_EXTRA.generic_name),
            format!("Keywords={}", list(DESKTOP_EXTRA.keywords)),
            format!("GenericName[tr]={}", tr.generic_name),
            format!("Comment[tr]={}", tr.comment),
        ] {
            assert!(package.lines().any(|l| l == line), "{line}");
        }
        assert_eq!(tr.locale, "tr");
    }

    #[test]
    fn the_desktop_entry_icon_is_a_256_px_png_and_no_file_type_is_claimed() {
        let (_, w, h) = mdshared_text::decode_png_rgba(DESKTOP_ENTRY.icon_png).expect("a PNG");
        assert_eq!((w, h), (256, 256));
        assert!(DESKTOP_ENTRY.mime_types.is_empty());
    }
}
