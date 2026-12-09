//! The switch against a folder of the test's own (an XDG autostart folder on every host: the
//! toolkit's plans are pure), and on Linux the real `state` and `set` in a child process whose
//! `HOME` and `XDG_CONFIG_HOME` are a temporary folder. Nothing touches the user's own entry.

use super::*;
use crate::lang::{Lang, hold};
use mdshared_app::autostart::{Target, apply, classify, plan, read};
use std::path::{Path, PathBuf};

const EXE: &str = "/opt/sozluk/sozluk";

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sozluk-autostart-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An XDG autostart folder of the test's own.
struct Folder {
    target: Target,
    id: Identity,
    exe: PathBuf,
}

impl Folder {
    fn new(dir: &Path) -> Folder {
        Folder {
            target: Target::XdgAutostart(dir.join("autostart")),
            id: identity(),
            exe: EXE.into(),
        }
    }
    fn file(&self) -> PathBuf {
        self.target.file(&self.id).unwrap()
    }
}

impl System for Folder {
    fn state(&self) -> State {
        let entry = read(&self.target, &self.id);
        classify(&self.target, entry.as_deref(), false, &self.exe)
    }
    fn set(&self, command: Option<&Command>) -> Result<(), Error> {
        apply(&plan(&self.target, &self.id, command)?)
    }
}

/// A system that refuses every write, as macOS does a cargo build.
struct Refusing;

impl System for Refusing {
    fn state(&self) -> State {
        State::Off
    }
    fn set(&self, _: Option<&Command>) -> Result<(), Error> {
        Err(Error::NotInBundle)
    }
}

#[test]
fn off_by_default_and_on_writes_an_entry_that_starts_in_the_tray() {
    let dir = temp("on");
    let sys = Folder::new(&dir);
    let mut s = Switch::default();
    s.refresh(&sys);
    assert!(!s.on());
    assert_eq!(s.note(), None);

    s.flip(&sys, Some(EXE.into()));
    assert_eq!(s.failed, None);
    assert!(s.on());
    let entry = std::fs::read_to_string(sys.file()).unwrap();
    assert!(entry.contains(&format!("Exec={EXE} {TRAY_ARG}")), "{entry}");
    assert!(entry.contains("Name=Sözlük"), "{entry}");

    s.flip(&sys, Some(EXE.into()));
    assert!(!s.on());
    assert!(!sys.file().exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_entry_turned_off_by_the_system_shows_off_and_comes_back_on() {
    let _lang = hold(Lang::En);
    let dir = temp("disabled");
    let sys = Folder::new(&dir);
    sys.set(Some(&command(EXE.into()))).unwrap();
    let entry = std::fs::read_to_string(sys.file()).unwrap();
    std::fs::write(sys.file(), format!("{entry}Hidden=true\n")).unwrap();

    let mut s = Switch::default();
    s.refresh(&sys);
    assert_eq!(s.state, State::Disabled);
    assert!(!s.on());
    let (note, warn) = s.note().unwrap();
    assert!(note.contains("Turned off in the system's settings"));
    // Information, not a failure: the muted colour.
    assert!(!warn);

    // Turning it on takes the system's "off" back: the file is written whole.
    s.flip(&sys, Some(EXE.into()));
    assert!(s.on());
    assert!(
        !std::fs::read_to_string(sys.file())
            .unwrap()
            .contains("Hidden")
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_copys_entry_is_replaced_only_on_a_second_press() {
    let _lang = hold(Lang::Tr);
    let dir = temp("other");
    let sys = Folder::new(&dir);
    sys.set(Some(&command("/old/place/sozluk".into()))).unwrap();

    let mut s = Switch::default();
    s.refresh(&sys);
    assert_eq!(s.state, State::Other("/old/place/sozluk".into()));
    assert!(!s.on());
    assert_eq!(
        s.note(),
        Some((
            "Açılışta başka bir kopya başlıyor: /old/place/sozluk".into(),
            false
        ))
    );

    // The first press asks, and writes nothing.
    assert!(!s.press());
    assert!(s.confirm);
    assert_eq!(
        s.note(),
        Some((
            "Başka bir kopya kayıtlı: /old/place/sozluk. Yerine koymak için yeniden tıklayın."
                .into(),
            false
        ))
    );
    assert!(
        std::fs::read_to_string(sys.file())
            .unwrap()
            .contains("/old/place/sozluk")
    );

    // The second replaces it.
    assert!(s.press());
    s.flip(&sys, Some(EXE.into()));
    assert!(s.on());
    assert!(!s.confirm);
    assert_eq!(s.note(), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_question_goes_when_the_entry_changes_or_the_page_is_left() {
    let _lang = hold(Lang::En);
    let mut s = Switch::default();
    s.read(State::Other("/old/sozluk".into()));
    assert!(!s.press());
    assert!(s.note().unwrap().0.contains("Click again"));
    // The same entry read again keeps the question.
    s.read(State::Other("/old/sozluk".into()));
    assert!(s.confirm);
    // The other copy's entry went away meanwhile: the next press is a first press again.
    s.read(State::Off);
    assert!(!s.confirm);
    assert!(s.press());
    // Leaving the page puts the question away.
    s.read(State::Other("/old/sozluk".into()));
    assert!(!s.press());
    s.forget_question();
    assert!(!s.press());
    // Off, our own entry, a turned-off one or an unreadable one do not ask.
    for state in [
        State::Off,
        State::Ours,
        State::Disabled,
        State::Other(String::new()),
    ] {
        let mut s = Switch::default();
        s.read(state);
        assert!(s.press());
    }
}

#[test]
fn a_refused_turn_is_said_and_the_switch_stays_as_the_system_has_it() {
    let _lang = hold(Lang::En);
    let mut s = Switch::default();
    s.flip(&Refusing, Some(EXE.into()));
    assert!(!s.on());
    assert_eq!(s.failed, Some(Failure::NotInBundle));
    let (note, warn) = s.note().unwrap();
    assert!(note.contains("Sözlük.app"));
    // A failure is a warning (`pal.warn`).
    assert!(warn);
    // No program path: nothing is written, and that is said too.
    s.flip(&Refusing, None);
    assert_eq!(s.failed, Some(Failure::NoPlace));
}

#[test]
fn a_demo_run_flips_in_memory() {
    let mut s = Switch::default();
    s.flip_demo();
    assert!(s.on());
    s.flip_demo();
    assert!(!s.on());
}

#[test]
fn the_tray_argument_is_what_launch_reads() {
    let l = crate::launch::Launch::parse(&[TRAY_ARG.to_string()]);
    assert!(l.tray);
}

/// The real `autostart::state` and `set` on Linux, in a child process (the environment is
/// process-wide) whose `HOME` and `XDG_CONFIG_HOME` are a temporary folder.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn the_real_system_layer_in_a_temporary_home() {
    let dir = temp("real");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "autostart::tests::real_system_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("SOZLUK_AUTOSTART_CHILD", &dir)
        .env("HOME", &dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env_remove("APPIMAGE")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("1 passed"), "{text}");
    assert!(
        !dir.join("config/autostart")
            .join(format!("{ID}.desktop"))
            .exists()
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Run only by [`the_real_system_layer_in_a_temporary_home`]; does nothing otherwise.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn real_system_child() {
    let Some(dir) = std::env::var_os("SOZLUK_AUTOSTART_CHILD") else {
        return;
    };
    let dir = PathBuf::from(dir);
    // The guard against the user's own entry: this process's places are the temporary folder.
    assert_eq!(
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        Some(dir.join("config"))
    );
    let file = dir.join("config/autostart").join(format!("{ID}.desktop"));
    let sys = Real::new().unwrap();
    let exe = autostart::launcher().unwrap();
    let mut s = Switch::default();
    s.refresh(&sys);
    assert_eq!(s.state, State::Off);
    s.flip(&sys, Some(exe.clone()));
    assert_eq!(s.failed, None);
    assert!(s.on());
    assert!(file.exists());
    s.flip(&sys, Some(exe));
    assert!(!s.on());
    assert!(!file.exists());
}
