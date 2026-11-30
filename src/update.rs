//! Sözlük updating itself on macOS: the toolkit's `updater` with this application's names, the
//! transport, and what the Settings tab says about it.
//!
//! The toolkit does the work (`mdshared_app::updater` and `bundle`): it reads the release's
//! `sozluk-update-macos.txt`, downloads the zipped bundle, checks its size, SHA-256, signature and
//! identifier, and swaps it in. Only macOS updates itself: on Windows the owner's Hub installs
//! new versions from `hub.txt`, and on Linux nothing does, so [`Updater::detect`] answers `None`
//! there and nothing of this runs. The logic still compiles, and is tested, on every system.

use std::path::PathBuf;
use std::time::Duration;

use mdshared_app::bundle::{self, Blocker};
use mdshared_app::relaunch;
use mdshared_app::updater::{self, App, Files, Offer, Stage, Updates};

use crate::lang::tl;
use crate::tf;

/// Sözlük as the updater knows it.
pub const APP: App = App {
    name: "Sözlük",
    version: env!("CARGO_PKG_VERSION"),
    // A macOS build reads `sozluk-update-macos.txt` beside this name (`App::manifest_url`).
    manifest_url: "https://github.com/Kaan88/tdk-sozluk-rs/releases/latest/download/sozluk-update.txt",
    manifest_env: "SOZLUK_UPDATE_MANIFEST",
    engine: None,
    extras: &[],
    uninstall_key: None,
};

/// One GET for the updater (https only): the system's libcurl.
#[cfg(target_os = "macos")]
pub fn fetch(url: &str, max_bytes: usize, timeout: Duration) -> Result<Vec<u8>, String> {
    const AGENT: &str = concat!("Sozluk/", env!("CARGO_PKG_VERSION"));
    mdshared_fetch::fetch_file(AGENT, url, max_bytes, timeout)
}

/// Nothing is fetched elsewhere: only macOS updates itself.
#[cfg(not(target_os = "macos"))]
pub fn fetch(_url: &str, _max_bytes: usize, _timeout: Duration) -> Result<Vec<u8>, String> {
    Err("only the macOS application updates itself".to_string())
}

/// Where this copy of the application is, as far as updating goes.
#[derive(Clone, Debug)]
pub enum Place {
    /// A bundle that can be replaced.
    Installed(Files),
    /// A bundle that cannot be replaced where it is.
    Blocked(Blocker),
}

/// What the last look or installation came to, beside the toolkit's stage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Note {
    #[default]
    None,
    /// A look the user asked for is running.
    Checking,
    UpToDate,
    CheckFailed(String),
    InstallFailed(String),
}

/// The update as the window has it.
#[derive(Clone, Debug)]
pub struct Updater {
    pub place: Place,
    updates: Updates,
    note: Note,
}

impl Updater {
    /// For the copy that is running: `None` on other systems than macOS, and for a macOS process
    /// that is not in a bundle (a cargo build), which has no update to offer.
    pub fn detect() -> Option<Updater> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        match updater::installed_files(&APP) {
            Some(files) => Some(Updater::new(Place::Installed(files))),
            None => bundle::running_blocker().map(|b| Updater::new(Place::Blocked(b))),
        }
    }

    pub fn new(place: Place) -> Updater {
        Updater {
            place,
            updates: Updates::default(),
            note: Note::None,
        }
    }

    /// The bundle to replace, if this copy can be updated.
    pub fn files(&self) -> Option<&Files> {
        match &self.place {
            Place::Installed(files) => Some(files),
            Place::Blocked(_) => None,
        }
    }

    /// Whether "Check for updates" can be pressed.
    pub fn can_check(&self) -> bool {
        self.files().is_some()
            && self.note != Note::Checking
            && matches!(self.updates.stage(), Stage::None | Stage::Available(_))
    }

    /// Whether there is a version to install now.
    pub fn can_install(&self) -> bool {
        self.files().is_some() && matches!(self.updates.stage(), Stage::Available(_))
    }

    /// A look the user asked for is starting; false when none should.
    pub fn begin_check(&mut self) -> bool {
        let go = self.can_check();
        if go {
            self.note = Note::Checking;
        }
        go
    }

    /// A look finished. Gives the version to announce: one an automatic look has just found. A
    /// failed automatic look says nothing.
    pub fn checked(
        &mut self,
        manual: bool,
        result: Result<Option<Offer>, String>,
    ) -> Option<String> {
        match result {
            Ok(Some(offer)) => {
                let version = offer.version.to_string();
                let fresh = matches!(self.updates.stage(), Stage::None);
                // The toolkit's own messages are English; only its stage is used.
                let _ = self.updates.checked(&APP, manual, Ok(Some(offer)));
                // An installation that failed keeps saying so until the user looks again.
                if manual || !matches!(self.note, Note::InstallFailed(_)) {
                    self.note = Note::None;
                }
                (fresh && !manual).then_some(version)
            }
            Ok(None) => {
                if manual {
                    self.note = Note::UpToDate;
                }
                None
            }
            Err(why) => {
                if manual {
                    self.note = Note::CheckFailed(why);
                }
                None
            }
        }
    }

    /// The user chose to update: what to install, once.
    pub fn begin_install(&mut self) -> Option<(Offer, Files)> {
        let files = self.files()?.clone();
        let offer = self.updates.begin()?;
        self.updates.set_relaunch(relaunch::target(Some(&files)));
        self.note = Note::None;
        Some((offer, files))
    }

    /// The installation ended. Gives the bundle to start once this process has closed its window;
    /// a failure offers the version again.
    pub fn installed(&mut self, result: Result<(), String>) -> Option<PathBuf> {
        let why = result.as_ref().err().cloned();
        let _ = self.updates.finished(&APP, result);
        if let Some(why) = why {
            self.note = Note::InstallFailed(why);
        }
        self.updates.relaunch_target().map(PathBuf::from)
    }

    /// The line (or lines) the Settings card shows, and whether it is a warning.
    pub fn status(&self) -> (String, bool) {
        if let Place::Blocked(blocker) = &self.place {
            return (blocker_text(*blocker).to_string(), true);
        }
        let current = APP.version;
        match (self.updates.stage(), &self.note) {
            (Stage::Installing(offer), _) => {
                let v = offer.version.to_string();
                (
                    tf!(
                        "Sözlük {v} indiriliyor ve kuruluyor…",
                        "Downloading and installing Sözlük {v}…"
                    ),
                    false,
                )
            }
            (Stage::Installed(version), _) => {
                let v = version.to_string();
                (
                    tf!(
                        "Sözlük {v} kuruldu; bir sonraki açılışta çalışır.",
                        "Sözlük {v} is installed; it starts the next time you open it."
                    ),
                    false,
                )
            }
            (Stage::Available(_), Note::InstallFailed(why)) => (
                tf!(
                    "Güncelleme kurulamadı, Sözlük olduğu gibi kaldı: {why}",
                    "The update could not be installed, Sözlük is as it was: {why}"
                ),
                true,
            ),
            (Stage::Available(offer), _) => {
                let v = offer.version.to_string();
                (
                    tf!(
                        "Yeni sürüm: {v} (yüklü olan {current}). Güncelle indirir, kurar ve Sözlük'ü yeniden başlatır.",
                        "New version: {v} (installed: {current}). Update downloads it, installs it and restarts Sözlük."
                    ),
                    false,
                )
            }
            (Stage::None, Note::Checking) => (tl("Denetleniyor…", "Checking…").to_string(), false),
            (Stage::None, Note::UpToDate) => (
                tf!(
                    "En yeni sürümü kullanıyorsunuz: {current}",
                    "You have the newest version: {current}"
                ),
                false,
            ),
            (Stage::None, Note::CheckFailed(why)) => {
                let why = crate::lang::plain_error(why);
                (tf!("Denetlenemedi: {why}", "Could not check: {why}"), true)
            }
            (Stage::None, _) => (
                tf!("Yüklü sürüm: {current}", "Installed version: {current}"),
                false,
            ),
        }
    }
}

/// What to do about a bundle that cannot be updated where it is.
fn blocker_text(blocker: Blocker) -> &'static str {
    match blocker {
        Blocker::Translocated | Blocker::ReadOnlyVolume => tl(
            "Güncelleyebilmek için Sözlük'ü önce Uygulamalar klasörüne taşıyın, sonra oradan açın.",
            "To update, first move Sözlük to the Applications folder, then open it from there.",
        ),
        _ => tl(
            "Sözlük'ün bulunduğu klasöre yazılamıyor, bu yüzden kendini güncelleyemiyor.",
            "The folder Sözlük is in cannot be written to, so it cannot update itself.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{self, Lang};

    fn offer() -> Offer {
        let mut manifest = String::from("manifest: 1\nversion: 99.0.0\n");
        for p in [
            "windows-x86_64",
            "linux-x86_64",
            "macos-aarch64",
            "macos-x86_64",
        ] {
            let sha = "0".repeat(64);
            manifest += &format!(
                "{p}.asset: a.zip\n{p}.url: https://example.com/a.zip\n{p}.sha256: {sha}\n"
            );
        }
        updater::offer(&APP, manifest.as_bytes(), &APP.current_version())
            .expect("a readable manifest")
            .expect("a newer version")
    }

    fn installed() -> Updater {
        Updater::new(Place::Installed(Files {
            app: std::env::current_exe().unwrap(),
            engine: None,
            extras: Vec::new(),
        }))
    }

    #[test]
    fn a_cargo_build_offers_no_update() {
        assert!(Updater::detect().is_none());
    }

    #[test]
    fn a_failed_automatic_look_says_nothing_and_a_manual_one_answers() {
        // Two readings of the status are compared, so the language must not change between them.
        let _lang = lang::hold(Lang::Tr);
        let mut u = installed();
        let quiet = u.status();
        assert_eq!(u.checked(false, Err("offline".into())), None);
        assert_eq!(u.checked(false, Ok(None)), None);
        assert_eq!(u.status(), quiet);
        assert!(u.begin_check());
        assert!(!u.can_check() && !u.begin_check());
        u.checked(true, Err("offline".into()));
        let (text, warn) = u.status();
        assert!(warn && text.contains("offline"), "{text}");
        assert!(u.begin_check());
        u.checked(true, Ok(None));
        assert!(u.status().0.contains(APP.version) && !u.status().1);
        assert!(!u.can_install());
    }

    #[test]
    fn a_new_version_is_announced_once_and_offered() {
        let mut u = installed();
        assert_eq!(u.checked(false, Ok(Some(offer()))), Some("99.0.0".into()));
        assert_eq!(u.checked(false, Ok(Some(offer()))), None);
        assert!(u.can_install() && u.can_check());
        assert!(u.status().0.contains("99.0.0"));
    }

    #[test]
    fn a_failed_installation_offers_the_version_again_and_says_why() {
        let mut u = installed();
        u.checked(true, Ok(Some(offer())));
        let (offered, _) = u.begin_install().expect("something to install");
        assert_eq!(offered.version.to_string(), "99.0.0");
        assert!(u.begin_install().is_none() && !u.can_check() && !u.can_install());
        assert_eq!(u.installed(Err("no space".into())), None);
        let (text, warn) = u.status();
        assert!(warn && text.contains("no space"), "{text}");
        assert!(u.can_install());
        // An automatic look finding it again does not hide what went wrong.
        u.checked(false, Ok(Some(offer())));
        assert!(u.status().1);
    }

    #[test]
    fn a_finished_installation_names_what_to_start() {
        let mut u = installed();
        u.checked(true, Ok(Some(offer())));
        u.begin_install().expect("something to install");
        assert_eq!(u.installed(Ok(())), Some(std::env::current_exe().unwrap()));
        assert!(!u.can_install() && !u.can_check());
        assert!(u.status().0.contains("99.0.0"));
    }

    #[test]
    fn a_copy_that_cannot_be_updated_says_where_to_move_it() {
        let _lang = lang::hold(Lang::Tr);
        for b in [Blocker::Translocated, Blocker::ReadOnlyVolume] {
            let mut u = Updater::new(Place::Blocked(b));
            assert!(u.status().0.contains("Uygulamalar klasörüne taşıyın"));
            assert!(!u.can_check() && !u.can_install() && !u.begin_check());
            assert!(u.begin_install().is_none());
        }
        let u = Updater::new(Place::Blocked(Blocker::FolderNotWritable));
        assert!(u.status().0.contains("yazılamıyor"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_build_reads_its_own_manifest_of_the_latest_release() {
        if std::env::var_os(APP.manifest_env).is_none() {
            assert_eq!(
                APP.manifest_url(),
                "https://github.com/Kaan88/tdk-sozluk-rs/releases/latest/download/sozluk-update-macos.txt"
            );
        }
    }
}
