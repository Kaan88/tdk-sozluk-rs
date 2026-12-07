//! Sözlük updating itself: the toolkit's `updater` with this application's names, the transport,
//! and what the Settings tab says about it.
//!
//! The toolkit does the work (`mdshared_app::updater` and `bundle`): it reads the release's
//! manifest, downloads the file, checks its size and SHA-256, and puts it in place.
//!
//! - macOS reads `sozluk-update-macos.txt`, downloads the zipped bundle, checks its signature and
//!   identifier too, and swaps it in.
//! - Windows reads `sozluk-update.txt`, whose `windows-x86_64.*` lines name the Inno installer
//!   `Sozluk-Setup-<v>.exe`. The installer is downloaded and checked here ([`download_setup`]),
//!   and started silently once this process has closed its window ([`Restart::Setup`]): it waits
//!   for this process to end, installs over the old version, and starts it again. Only a copy
//!   that the setup installed updates itself.
//! - Linux reads `sozluk-update.txt`, whose `linux-x86_64.*` lines name
//!   `Sozluk-<v>-x86_64.AppImage`; the toolkit verifies the running AppImage and swaps it.
//!
//! Other systems, a cargo build and a `--demo` run offer no update ([`Updater::detect`]). The
//! logic still compiles, and is tested, on every system.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mdshared_app::bundle::{self, Blocker};
use mdshared_app::relaunch;
use mdshared_app::update::{self as mdupdate, Version};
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

/// The page the new versions are downloaded from, for a copy that cannot update itself.
pub const RELEASES: &str = "https://github.com/Kaan88/tdk-sozluk-rs/releases/latest";

/// The most a setup program may weigh.
const MAX_SETUP_BYTES: usize = 128 << 20;
/// How long the download of the setup program may take.
const SETUP_TIMEOUT: Duration = Duration::from_secs(600);

/// One GET for the updater (https only): WinHTTP on Windows, the system's libcurl elsewhere.
pub fn fetch(url: &str, max_bytes: usize, timeout: Duration) -> Result<Vec<u8>, String> {
    const AGENT: &str = concat!("Sozluk/", env!("CARGO_PKG_VERSION"));
    mdshared_fetch::fetch_file(AGENT, url, max_bytes, timeout)
}

/// Why a copy cannot update itself where it is.
#[derive(Clone, Copy, Debug)]
pub enum Why {
    /// A macOS bundle that cannot be replaced where it is.
    Bundle(Blocker),
    /// Linux: the AppImage's folder cannot be written to.
    FolderNotWritable,
    /// Linux: an AppImage whose running file could not be verified.
    Unverified,
    /// Windows: not installed with the setup.
    NotInstalled,
}

/// Where this copy of the application is, as far as updating goes.
#[derive(Clone, Debug)]
pub enum Place {
    /// A copy that can be replaced.
    Installed(Files),
    /// A copy that cannot be replaced where it is.
    Blocked(Why),
}

/// What to start once this process has closed its window, after an update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restart {
    /// The new version's file: start it.
    Start(PathBuf),
    /// Windows: run the downloaded setup program silently over `dir`, where it starts the new
    /// version.
    Setup { installer: PathBuf, dir: PathBuf },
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
    /// A look, automatic or not, is on its way; only a manual one shows in `note`.
    looking: bool,
}

impl Updater {
    /// For the copy that is running: `None` with `--demo`, on a system that has no update, and
    /// for a build that is not a release (a cargo build), which has no update to offer. A copy
    /// that is only blocked answers with the reason.
    pub fn detect() -> Option<Updater> {
        Updater::detect_with(crate::prefs::DEMO.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// [`Updater::detect`] for a given `--demo` state.
    fn detect_with(demo: bool) -> Option<Updater> {
        if demo {
            return None;
        }
        detect_place().map(Updater::new)
    }

    pub fn new(place: Place) -> Updater {
        Updater {
            place,
            updates: Updates::default(),
            note: Note::None,
            looking: false,
        }
    }

    /// The files to replace, if this copy can be updated.
    pub fn files(&self) -> Option<&Files> {
        match &self.place {
            Place::Installed(files) => Some(files),
            Place::Blocked(_) => None,
        }
    }

    /// Whether the Settings card offers the download page: this copy cannot update itself, and
    /// the user can still fetch a new version by hand.
    pub fn download_page(&self) -> bool {
        matches!(
            self.place,
            Place::Blocked(Why::FolderNotWritable | Why::Unverified | Why::NotInstalled)
        )
    }

    /// Whether "Check for updates" can be pressed.
    pub fn can_check(&self) -> bool {
        self.files().is_some()
            && !self.looking
            && self.note != Note::Checking
            && matches!(self.updates.stage(), Stage::None | Stage::Available(_))
    }

    /// Whether there is a version to install now.
    pub fn can_install(&self) -> bool {
        self.files().is_some() && matches!(self.updates.stage(), Stage::Available(_))
    }

    /// A look is starting; false when none should. Only a manual look shows in the status: an
    /// automatic one leaves the note (an installation that failed, say) as it is.
    pub fn begin_check(&mut self, manual: bool) -> bool {
        let go = self.can_check();
        if go {
            self.looking = true;
            if manual {
                self.note = Note::Checking;
            }
        }
        go
    }

    /// A look finished. Gives the version to announce: one an automatic look has just found. A
    /// failed automatic look says nothing. On Windows an offer that is not a setup program is
    /// nothing to offer.
    pub fn checked(
        &mut self,
        manual: bool,
        result: Result<Option<Offer>, String>,
    ) -> Option<String> {
        self.looking = false;
        let result = match result {
            Ok(Some(offer)) if cfg!(windows) && !is_setup_url(&offer.app.url) => Ok(None),
            other => other,
        };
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

    /// The installation ended. Gives what to start once this process has closed its window: the
    /// new file, or on Windows the setup program that installs it. A failure offers the version
    /// again and gives nothing.
    pub fn installed(&mut self, result: Result<(), String>) -> Option<Restart> {
        let why = result.as_ref().err().cloned();
        let _ = self.updates.finished(&APP, result);
        if let Some(why) = why {
            self.note = Note::InstallFailed(why);
            return None;
        }
        if cfg!(windows) {
            let Stage::Installed(version) = self.updates.stage() else {
                return None;
            };
            let dir = self.files()?.app.parent()?.to_path_buf();
            Some(Restart::Setup {
                installer: setup_path(&setup_dir(), version),
                dir,
            })
        } else {
            let target = self.updates.relaunch_target()?;
            Some(Restart::Start(target.to_path_buf()))
        }
    }

    /// The setup program that was started for an update did not finish (the new start says so
    /// with `--update-failed`): the Settings card says what happened and where the log is.
    pub fn setup_failed(&mut self) {
        let why = format!(
            "{}{}",
            tl(
                "kurulum tamamlanmadı; ayrıntılar: ",
                "the installer did not finish; details: "
            ),
            setup_dir().join("setup.log").display()
        );
        self.note = Note::InstallFailed(why);
    }

    /// The line (or lines) the Settings card shows, and whether it is a warning.
    pub fn status(&self) -> (String, bool) {
        if let Place::Blocked(why) = &self.place {
            return (why_text(*why).to_string(), true);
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
            (Stage::Available(_) | Stage::None, Note::InstallFailed(why)) => (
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

impl Restart {
    /// Starts what the update left to start. Call it last, after the window is closed and the
    /// settings are written. A setup program is not waited for: it waits for this process.
    pub fn run(self) -> std::io::Result<()> {
        match self {
            Restart::Start(target) => relaunch::spawn(&target),
            Restart::Setup { installer, dir } => run_setup(&installer, &dir),
        }
    }
}

/// Starts the setup program silently over `dir`. If it cannot be started, the copy in `dir` is
/// started again, so that the user is not left with nothing, and the error is returned.
#[cfg(windows)]
fn run_setup(installer: &Path, dir: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let started = (|| {
        let log = setup_dir().join("setup.log");
        let args = setup_args(&log, dir, std::process::id())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        let mut command = Command::new(installer);
        for arg in &args {
            command.raw_arg(arg);
        }
        if let Some(folder) = installer.parent() {
            command.current_dir(folder);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
    })();
    if let Err(e) = started {
        let _ = relaunch::spawn(&dir.join("sozluk.exe"));
        return Err(e);
    }
    Ok(())
}

/// A setup program is only run on Windows.
#[cfg(not(windows))]
fn run_setup(_installer: &Path, _dir: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

/// What to do about a copy that cannot be updated where it is.
fn why_text(why: Why) -> &'static str {
    match why {
        Why::Bundle(Blocker::Translocated | Blocker::ReadOnlyVolume) => tl(
            "Güncelleyebilmek için Sözlük'ü önce Uygulamalar klasörüne taşıyın, sonra oradan açın.",
            "To update, first move Sözlük to the Applications folder, then open it from there.",
        ),
        Why::Bundle(_) => tl(
            "Sözlük'ün bulunduğu klasöre yazılamıyor, bu yüzden kendini güncelleyemiyor.",
            "The folder Sözlük is in cannot be written to, so it cannot update itself.",
        ),
        Why::FolderNotWritable => tl(
            "Sözlük'ün AppImage dosyasının bulunduğu klasöre yazılamıyor, bu yüzden kendini güncelleyemiyor. Yeni sürümü indirme sayfasından alın.",
            "The folder the Sözlük AppImage is in cannot be written to, so it cannot update itself. Get new versions from the download page.",
        ),
        Why::Unverified => tl(
            "Bu AppImage kendini güncelleyemiyor: çalıştığı dosya doğrulanamadı. Yeni sürümü indirme sayfasından alın.",
            "This AppImage cannot update itself: the file it runs from could not be verified. Get new versions from the download page.",
        ),
        Why::NotInstalled => tl(
            "Bu kopya kurulum paketiyle kurulmadığı için kendini güncelleyemiyor. Yeni sürümü indirme sayfasından alın.",
            "This copy was not installed with the setup, so it cannot update itself. Get new versions from the download page.",
        ),
    }
}

// ---- which copies update -------------------------------------------------------------------------

/// Where the running copy is, ignoring `--demo`.
fn detect_place() -> Option<Place> {
    let files = updater::installed_files(&APP);
    if cfg!(target_os = "macos") {
        match files {
            Some(files) => Some(Place::Installed(files)),
            None => bundle::running_blocker().map(|b| Place::Blocked(Why::Bundle(b))),
        }
    } else if cfg!(windows) {
        windows_place(files)
    } else if cfg!(target_os = "linux") {
        linux_place(files, appimage_hint(), folder_is_writable)
    } else {
        None
    }
}

/// `$APPIMAGE`, when it names an existing file.
#[cfg(not(windows))]
fn appimage_hint() -> Option<PathBuf> {
    mdshared_app::appimage::path()
}

/// There are no AppImages on Windows.
#[cfg(windows)]
fn appimage_hint() -> Option<PathBuf> {
    None
}

/// Whether files can be created in `dir`.
#[cfg(not(windows))]
fn folder_is_writable(dir: &Path) -> bool {
    mdshared_app::appimage::folder_is_writable(dir)
}

/// There are no AppImages on Windows.
#[cfg(windows)]
fn folder_is_writable(_dir: &Path) -> bool {
    false
}

/// Windows: a copy the toolkit found (`files`, none for a cargo build) updates itself when the
/// setup installed it.
fn windows_place(files: Option<Files>) -> Option<Place> {
    let files = files?;
    let installed = files.app.parent().is_some_and(setup_installed);
    Some(if installed {
        Place::Installed(files)
    } else {
        Place::Blocked(Why::NotInstalled)
    })
}

/// Linux: the AppImage the toolkit verified (`files`), else a blocked AppImage of Sözlük's own
/// that `$APPIMAGE` names (`hint`), whose folder is or is not writable. An `$APPIMAGE` that
/// another AppImage left in the environment says nothing.
fn linux_place(
    files: Option<Files>,
    hint: Option<PathBuf>,
    writable: impl Fn(&Path) -> bool,
) -> Option<Place> {
    if let Some(files) = files {
        return Some(Place::Installed(files));
    }
    let image = hint?;
    let ours = image
        .file_name()?
        .to_string_lossy()
        .to_lowercase()
        .starts_with("sozluk");
    if !ours {
        return None;
    }
    let writable = image.parent().is_some_and(writable);
    Some(Place::Blocked(if writable {
        Why::Unverified
    } else {
        Why::FolderNotWritable
    }))
}

/// Whether `dir` holds the Inno setup's uninstaller: the copy was installed by the setup.
fn setup_installed(dir: &Path) -> bool {
    dir.join("unins000.exe").is_file()
}

// ---- the Windows setup program -------------------------------------------------------------------

/// Whether `url` names the setup program: its last path segment is `Sozluk-Setup-*.exe`.
fn is_setup_url(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let name = path.rsplit('/').next().unwrap_or(path);
    name.starts_with("Sozluk-Setup-") && name.ends_with(".exe")
}

/// Where the setup program is downloaded to, and where its log is written.
pub fn setup_dir() -> PathBuf {
    std::env::temp_dir().join("sozluk-update")
}

/// The file the setup program of `version` is downloaded to in `dir`.
fn setup_path(dir: &Path, version: &Version) -> PathBuf {
    dir.join(format!("Sozluk-Setup-{version}.exe"))
}

/// Downloads the setup program `offer` names to `path`, checking the size the manifest states
/// and the SHA-256 before it is written and again after. It is written beside its name and
/// renamed, so that a half-written file never has the name. On an error nothing is left.
pub fn download_setup(offer: &Offer, path: &Path, fetch: updater::Fetch) -> Result<(), String> {
    let result = download_setup_to(offer, path, fetch);
    if result.is_err() {
        let _ = std::fs::remove_file(part_path(path));
        let _ = std::fs::remove_file(path);
    }
    result
}

/// The name the file has while it is being written.
fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".part");
    PathBuf::from(name)
}

fn download_setup_to(offer: &Offer, path: &Path, fetch: updater::Fetch) -> Result<(), String> {
    use std::io::Write;

    let url = &offer.app.url;
    let name = url.rsplit('/').next().unwrap_or(url);
    let bytes = fetch(url, MAX_SETUP_BYTES, SETUP_TIMEOUT)?;
    if let Some(size) = offer.app.size()
        && bytes.len() as u64 != size
    {
        return Err(format!(
            "{name} is {} bytes long, not the {size} the manifest says",
            bytes.len()
        ));
    }
    if !mdupdate::verify_sha256(&bytes, &offer.app.sha256) {
        return Err(format!("{name} does not match the SHA-256 in the manifest"));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let part = part_path(path);
    let written = (|| {
        let mut file = std::fs::File::create(&part)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        std::fs::rename(&part, path)
    })();
    written.map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    match mdupdate::verify_sha256_file(path, &offer.app.sha256) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("{name} does not match the SHA-256 after writing")),
        Err(e) => Err(format!("cannot read {} back: {e}", path.display())),
    }
}

/// The command line of the silent installation, one argument each. The quotes of `/LOG` and
/// `/DIR` are literal: they are passed as they are, not quoted again. The installer waits for
/// process `pid` to end, and starts the installed program at its end. Only Windows runs it;
/// the tests read it everywhere.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn setup_args(log: &Path, dir: &Path, pid: u32) -> Result<Vec<String>, String> {
    for path in [log, dir] {
        if path.to_string_lossy().contains('"') {
            return Err(format!("{} contains a quotation mark", path.display()));
        }
    }
    Ok(vec![
        "/VERYSILENT".to_string(),
        "/SUPPRESSMSGBOXES".to_string(),
        "/NORESTART".to_string(),
        format!("/LOG=\"{}\"", log.display()),
        format!("/DIR=\"{}\"", dir.display()),
        format!("/WAITPID={pid}"),
        "/RELAUNCH=1".to_string(),
    ])
}

/// Removes the setup programs (and half-written ones) an update left in `dir`: regular files
/// named `Sozluk-Setup-*.exe` or `Sozluk-Setup-*.part`, nothing else. Best effort.
pub fn clean_up_setups(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with("Sozluk-Setup-")
            && (name.ends_with(".exe") || name.ends_with(".part"));
        if ours && entry.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Downloads and installs `offer` on a thread of its own and posts how it went. On Windows that
/// is the download of the setup program, which [`Restart::Setup`] then runs; elsewhere it is
/// the toolkit's whole installation.
pub fn spawn_install(offer: Offer, files: Files, post: impl Fn(updater::Event) + Send + 'static) {
    if cfg!(windows) {
        let _ = std::thread::Builder::new()
            .name("sozluk-update".to_string())
            .spawn(move || {
                let path = setup_path(&setup_dir(), &offer.version);
                let result = download_setup(&offer, &path, &fetch);
                post(updater::Event::Installed(result));
            });
    } else {
        updater::spawn_install(APP, offer, files, fetch, post);
    }
}

/// `--install-update` on Windows, without a window: looks for a newer version, downloads its
/// setup program and starts it. The process exit code.
#[cfg(windows)]
pub fn install_and_restart_windows() -> i32 {
    updater::allow_manifest_env();
    let Some(Place::Installed(files)) = detect_place() else {
        eprintln!("{}", updater::NOT_INSTALLED);
        return 1;
    };
    let offer = match updater::check(&APP, &fetch) {
        Ok(Some(offer)) if is_setup_url(&offer.app.url) => offer,
        Ok(_) => {
            eprintln!("{}: nothing newer", APP.name);
            return 0;
        }
        Err(e) => {
            eprintln!("{}: {e}", APP.name);
            return 1;
        }
    };
    let installer = setup_path(&setup_dir(), &offer.version);
    if let Err(e) = download_setup(&offer, &installer, &fetch) {
        eprintln!("{}: {e}", APP.name);
        return 1;
    }
    let Some(dir) = files.app.parent().map(Path::to_path_buf) else {
        return 1;
    };
    match (Restart::Setup { installer, dir }).run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}: could not start the setup: {e}", APP.name);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{self, Lang};
    use mdshared_app::update::Download;

    /// An offer of version 99.0.0 from a manifest with an entry for every system; Windows names a
    /// setup.
    fn offer() -> Offer {
        let mut text = String::from("manifest: 1\nversion: 99.0.0\n");
        for p in [
            "windows-x86_64",
            "linux-x86_64",
            "macos-aarch64",
            "macos-x86_64",
        ] {
            let sha = "0".repeat(64);
            let (asset, url) = if p.starts_with("windows") {
                (
                    "Sozluk-Setup-99.0.0.exe",
                    "https://example.com/Sozluk-Setup-99.0.0.exe",
                )
            } else {
                ("a.zip", "https://example.com/a.zip")
            };
            text += &format!("{p}.asset: {asset}\n{p}.url: {url}\n{p}.sha256: {sha}\n");
        }
        updater::offer(&APP, text.as_bytes(), &APP.current_version())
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

    /// A fresh folder for one test.
    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sozluk-update-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// An offer of `bytes` at a setup URL, stating `size`.
    fn setup_offer(bytes: &[u8], size: Option<u64>) -> Offer {
        Offer {
            version: Version::parse("99.0.0").unwrap(),
            notes: None,
            app: Download::new(
                "https://example.com/Sozluk-Setup-99.0.0.exe",
                mdupdate::sha256_hex(bytes),
            )
            .with_size(size),
            engine: None,
            extras: Vec::new(),
        }
    }

    #[test]
    fn a_cargo_build_offers_no_update() {
        assert!(Updater::detect().is_none());
    }

    #[test]
    fn a_demo_run_offers_no_update() {
        assert!(Updater::detect_with(true).is_none());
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
        assert!(u.begin_check(true));
        assert!(!u.can_check() && !u.begin_check(true));
        u.checked(true, Err("offline".into()));
        let (text, warn) = u.status();
        assert!(warn && text.contains("offline"), "{text}");
        assert!(u.begin_check(true));
        u.checked(true, Ok(None));
        assert!(u.status().0.contains(APP.version) && !u.status().1);
        assert!(!u.can_install());
    }

    #[test]
    fn an_automatic_look_ends_whatever_it_finds_and_leaves_the_note() {
        let _lang = lang::hold(Lang::Tr);
        let mut u = installed();
        u.note = Note::InstallFailed("disk".into());
        let before = u.status();
        for result in [Ok(None), Err("offline".to_string())] {
            assert!(u.begin_check(false));
            assert!(!u.can_check());
            assert_eq!(u.status(), before);
            assert_eq!(u.checked(false, result), None);
            assert!(u.can_check());
            assert_eq!(u.note, Note::InstallFailed("disk".into()));
            assert_eq!(u.status(), before);
        }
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
        let exe = std::env::current_exe().unwrap();
        let restart = u.installed(Ok(())).expect("something to start");
        if cfg!(windows) {
            assert_eq!(
                restart,
                Restart::Setup {
                    installer: setup_dir().join("Sozluk-Setup-99.0.0.exe"),
                    dir: exe.parent().unwrap().to_path_buf(),
                }
            );
        } else {
            assert_eq!(restart, Restart::Start(exe));
        }
        assert!(!u.can_install() && !u.can_check());
        assert!(u.status().0.contains("99.0.0"));
    }

    #[test]
    fn a_windows_copy_restarts_through_its_setup() {
        let dir = temp("restart");
        let mut u = Updater::new(Place::Installed(Files {
            app: dir.join("sozluk.exe"),
            engine: None,
            extras: Vec::new(),
        }));
        u.checked(true, Ok(Some(offer())));
        u.begin_install().expect("something to install");
        let restart = u.installed(Ok(()));
        if cfg!(windows) {
            assert_eq!(
                restart,
                Some(Restart::Setup {
                    installer: setup_dir().join("Sozluk-Setup-99.0.0.exe"),
                    dir: dir.clone(),
                })
            );
        } else {
            // No file at the path: nothing to start.
            assert_eq!(restart, None);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copy_that_cannot_be_updated_says_where_to_move_it() {
        let _lang = lang::hold(Lang::Tr);
        for b in [Blocker::Translocated, Blocker::ReadOnlyVolume] {
            let mut u = Updater::new(Place::Blocked(Why::Bundle(b)));
            assert!(u.status().0.contains("Uygulamalar klasörüne taşıyın"));
            assert!(!u.can_check() && !u.can_install() && !u.begin_check(true));
            assert!(u.begin_install().is_none());
            assert!(!u.download_page());
        }
        let u = Updater::new(Place::Blocked(Why::Bundle(Blocker::FolderNotWritable)));
        assert!(u.status().0.contains("yazılamıyor"));
    }

    #[test]
    fn a_blocked_copy_says_why_and_points_to_the_download_page() {
        let _lang = lang::hold(Lang::En);
        for (why, words) in [
            (Why::FolderNotWritable, "cannot be written to"),
            (Why::Unverified, "could not be verified"),
            (Why::NotInstalled, "not installed with the setup"),
        ] {
            let mut u = Updater::new(Place::Blocked(why));
            let (text, warn) = u.status();
            assert!(
                warn && text.contains(words) && text.contains("download page"),
                "{text}"
            );
            assert!(u.download_page());
            assert!(!u.can_check() && !u.can_install() && !u.begin_check(true));
            assert!(u.begin_install().is_none());
        }
        assert!(!installed().download_page());
        assert!(RELEASES.starts_with("https://github.com/Kaan88/tdk-sozluk-rs/"));
    }

    #[test]
    fn a_failed_setup_shows_the_warning_and_the_log() {
        let _lang = lang::hold(Lang::En);
        let mut u = installed();
        u.setup_failed();
        let (text, warn) = u.status();
        assert!(warn && text.contains("could not be installed"), "{text}");
        assert!(text.contains("setup.log"), "{text}");
        // An automatic look that finds nothing leaves it; one the user asks for clears it.
        u.checked(false, Ok(None));
        assert!(u.status().1);
        assert!(u.begin_check(true));
        u.checked(true, Ok(None));
        assert!(!u.status().1);
    }

    #[test]
    fn the_manifest_of_the_release_gives_this_systems_file() {
        let sha_w = "a".repeat(64);
        let sha_l = "b".repeat(64);
        let text = format!(
            "manifest: 1\nversion: 0.9.0\n\
             windows-x86_64.asset: Sozluk-Setup-0.9.0.exe\n\
             windows-x86_64.url: https://github.com/Kaan88/tdk-sozluk-rs/releases/download/v0.9.0/Sozluk-Setup-0.9.0.exe\n\
             windows-x86_64.sha256: {sha_w}\n\
             windows-x86_64.size: 5510249\n\
             linux-x86_64.asset: Sozluk-0.9.0-x86_64.AppImage\n\
             linux-x86_64.url: https://github.com/Kaan88/tdk-sozluk-rs/releases/download/v0.9.0/Sozluk-0.9.0-x86_64.AppImage\n\
             linux-x86_64.sha256: {sha_l}\n\
             linux-x86_64.size: 6912504\n"
        );
        let old = Version::parse("0.8.4").unwrap();
        let got = updater::offer(&APP, text.as_bytes(), &old).expect("a readable manifest");
        let expected = if cfg!(all(windows, target_arch = "x86_64")) {
            Some(("Sozluk-Setup-0.9.0.exe", sha_w.as_str(), 5_510_249))
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(("Sozluk-0.9.0-x86_64.AppImage", sha_l.as_str(), 6_912_504))
        } else {
            None
        };
        match (got, expected) {
            (Some(offer), Some((file, sha, size))) => {
                assert_eq!(offer.version.to_string(), "0.9.0");
                assert!(offer.app.url.ends_with(&format!("/v0.9.0/{file}")));
                assert_eq!(offer.app.sha256, sha);
                assert_eq!(offer.app.size(), Some(size));
                assert_eq!(is_setup_url(&offer.app.url), cfg!(windows));
            }
            (None, None) => {}
            (got, expected) => panic!("{got:?} against {expected:?}"),
        }
        // The same or an older release is no offer.
        for current in ["0.9.0", "1.0.0"] {
            let current = Version::parse(current).unwrap();
            assert_eq!(updater::offer(&APP, text.as_bytes(), &current), Ok(None));
        }
    }

    #[test]
    fn only_the_setup_program_is_a_setup_url() {
        for url in [
            "https://example.com/v1/Sozluk-Setup-1.0.0.exe",
            "Sozluk-Setup-1.0.0.exe",
            "https://example.com/Sozluk-Setup-1.0.0.exe?x=1",
        ] {
            assert!(is_setup_url(url), "{url}");
        }
        for url in [
            "https://example.com/sozluk.exe",
            "https://example.com/Sozluk-Setup-1.0.0.exe.zip",
            "https://example.com/Sozluk-1.0.0-x86_64.AppImage",
            "https://example.com/Sozluk-Setup-1.0.0.exe/other",
            "",
        ] {
            assert!(!is_setup_url(url), "{url}");
        }
    }

    #[test]
    fn on_windows_an_offer_that_is_not_a_setup_is_nothing() {
        let mut other = offer();
        other.app.url = "https://example.com/sozluk.exe".to_string();
        let mut u = installed();
        let announced = u.checked(false, Ok(Some(other)));
        if cfg!(windows) {
            assert_eq!(announced, None);
            assert!(!u.can_install());
        } else {
            assert_eq!(announced, Some("99.0.0".to_string()));
        }
    }

    #[test]
    fn a_setup_is_written_whole_under_its_name() {
        let dir = temp("download-ok");
        let bytes = b"MZ pretend installer".to_vec();
        let offer = setup_offer(&bytes, Some(bytes.len() as u64));
        let path = dir.join("sub").join("Sozluk-Setup-99.0.0.exe");
        // An older file of that name is replaced.
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"old").unwrap();
        let fetch = |_: &str, max: usize, _: Duration| {
            assert!(max >= bytes.len());
            Ok(bytes.clone())
        };
        download_setup(&offer, &path, &fetch).expect("a good download");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(!part_path(&path).exists());
        // No size stated: the hash alone decides.
        let offer = setup_offer(&bytes, None);
        download_setup(&offer, &path, &fetch).expect("a good download");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_setup_of_the_wrong_size_or_hash_leaves_nothing() {
        let dir = temp("download-bad");
        let bytes = b"MZ pretend installer".to_vec();
        let path = dir.join("Sozluk-Setup-99.0.0.exe");
        let fetch = |_: &str, _: usize, _: Duration| Ok(bytes.clone());

        let wrong_size = setup_offer(&bytes, Some(bytes.len() as u64 + 1));
        let e = download_setup(&wrong_size, &path, &fetch).unwrap_err();
        assert!(e.contains("bytes long, not the"), "{e}");
        assert!(!path.exists() && !part_path(&path).exists());

        let wrong_hash = setup_offer(b"something else", Some(bytes.len() as u64));
        let e = download_setup(&wrong_hash, &path, &fetch).unwrap_err();
        assert!(e.contains("SHA-256"), "{e}");
        assert!(!path.exists() && !part_path(&path).exists());

        let down = |_: &str, _: usize, _: Duration| Err("offline".to_string());
        let good = setup_offer(&bytes, None);
        assert_eq!(download_setup(&good, &path, &down), Err("offline".into()));
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_silent_setup_has_these_arguments() {
        let args = setup_args(
            Path::new("C:\\Temp\\sozluk-update\\setup.log"),
            Path::new("C:\\Users\\A B\\AppData\\Local\\Programs\\Sozluk"),
            4242,
        )
        .unwrap();
        assert_eq!(
            args,
            [
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/LOG=\"C:\\Temp\\sozluk-update\\setup.log\"",
                "/DIR=\"C:\\Users\\A B\\AppData\\Local\\Programs\\Sozluk\"",
                "/WAITPID=4242",
                "/RELAUNCH=1",
            ]
        );
        assert!(setup_args(Path::new("a\"b"), Path::new("c"), 1).is_err());
        assert!(setup_args(Path::new("a"), Path::new("c\"d"), 1).is_err());
    }

    #[test]
    fn a_copy_is_installed_when_the_uninstaller_is_beside_it() {
        let dir = temp("installed");
        assert!(!setup_installed(&dir));
        std::fs::write(dir.join("unins000.exe"), b"").unwrap();
        assert!(setup_installed(&dir));
        let files = Files {
            app: dir.join("sozluk.exe"),
            engine: None,
            extras: Vec::new(),
        };
        assert!(matches!(
            windows_place(Some(files.clone())),
            Some(Place::Installed(_))
        ));
        std::fs::remove_file(dir.join("unins000.exe")).unwrap();
        assert!(matches!(
            windows_place(Some(files)),
            Some(Place::Blocked(Why::NotInstalled))
        ));
        assert!(windows_place(None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_appimage_of_sozluk_that_cannot_update_says_why() {
        let image = PathBuf::from("/home/a/Apps/Sozluk-0.9.0-x86_64.AppImage");
        let files = Files {
            app: image.clone(),
            engine: None,
            extras: Vec::new(),
        };
        assert!(matches!(
            linux_place(Some(files), None, |_| false),
            Some(Place::Installed(_))
        ));
        assert!(matches!(
            linux_place(None, Some(image.clone()), |_| false),
            Some(Place::Blocked(Why::FolderNotWritable))
        ));
        assert!(matches!(
            linux_place(None, Some(image), |_| true),
            Some(Place::Blocked(Why::Unverified))
        ));
        // Another AppImage's variable, and no variable, say nothing.
        let other = PathBuf::from("/home/a/Apps/Other.AppImage");
        assert!(linux_place(None, Some(other), |_| true).is_none());
        assert!(linux_place(None, None, |_| true).is_none());
    }

    #[test]
    fn only_setup_programs_are_cleaned_up() {
        let dir = temp("clean");
        let keep = [
            "setup.log",
            "other.exe",
            "Sozluk-Setup-1.0.0.txt",
            "sozluk.exe",
        ];
        let gone = ["Sozluk-Setup-0.9.0.exe", "Sozluk-Setup-0.9.1.exe.part"];
        for name in keep.iter().chain(&gone) {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        // A folder with a setup's name is not a file and stays.
        std::fs::create_dir(dir.join("Sozluk-Setup-dir.exe")).unwrap();
        clean_up_setups(&dir);
        for name in keep {
            assert!(dir.join(name).exists(), "{name}");
        }
        for name in gone {
            assert!(!dir.join(name).exists(), "{name}");
        }
        assert!(dir.join("Sozluk-Setup-dir.exe").is_dir());
        // A folder that is not there is fine.
        clean_up_setups(&dir.join("missing"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_setup_is_not_run_away_from_windows() {
        let r = Restart::Setup {
            installer: PathBuf::from("x"),
            dir: PathBuf::from("y"),
        }
        .run();
        assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::Unsupported);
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
