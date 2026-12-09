//! "Oturum açılınca başlat" / "Start at sign-in": the switch in Settings › Tepsi, on the
//! toolkit's `mdshared_app::autostart` (the Windows Run value, a macOS LaunchAgent, a Linux XDG
//! autostart entry).
//!
//! The switch shows what the system has, not a saved setting: [`autostart::state`] is read when
//! the window opens and whenever the settings page is opened, so an entry the user turned off in
//! Task Manager, Login Items or the desktop's own list is shown as off, with a line that says so.
//! The reads and writes run on a worker thread (on macOS they ask `launchctl`, which can take
//! seconds); the switch shows the last known state meanwhile. Another copy's entry is replaced
//! only on a second press, after the line under the switch has named it ([`Switch::press`]).
//! The entry starts Sözlük with [`TRAY_ARG`], which hides the window to the tray at once
//! ([`crate::launch::Launch::tray`]); where there is no tray, or the window cannot be hidden
//! (Wayland), it opens as usual.
//!
//! In a `--demo` run nothing is read or written: the switch only flips in memory.

use std::path::PathBuf;

use mdshared_app::autostart::{self, Command, Error, Identity, State};

use crate::lang::tl;
use crate::tf;

/// The argument the entry starts Sözlük with: start hidden in the tray.
pub const TRAY_ARG: &str = "--tray";

/// The name the system shows (the Run value's name, the desktop entry's `Name=`).
pub const NAME: &str = "Sözlük";

/// The id of the LaunchAgent and of the desktop entry's file: the macOS bundle's identifier.
pub const ID: &str = "com.kaan88.sozluk";

/// Sözlük as the system's list of what starts at sign-in knows it.
pub fn identity() -> Identity {
    Identity::new(NAME, ID).expect("the name and id are valid")
}

/// The command the entry starts: this program, hidden in the tray.
pub fn command(exe: PathBuf) -> Command {
    Command::new(exe).arg(TRAY_ARG)
}

/// Why the last turn of the switch did not take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// macOS: not run from a `.app` bundle (a cargo build).
    NotInBundle,
    /// macOS: run from the disk image or a translocated copy, which is gone at the next sign-in.
    Bundle,
    /// No place for the entry (no `HOME`), or this system has none.
    NoPlace,
    /// Anything else: the system's or the file's own words.
    Other(String),
}

impl Failure {
    fn of(e: &Error) -> Failure {
        match e {
            Error::NotInBundle => Failure::NotInBundle,
            Error::Bundle(_) => Failure::Bundle,
            Error::NoPlace | Error::Unsupported => Failure::NoPlace,
            e => Failure::Other(e.to_string()),
        }
    }
}

/// Where the switch reads and writes: the real system, or a test's own folder.
pub trait System {
    fn state(&self) -> State;
    fn set(&self, command: Option<&Command>) -> Result<(), Error>;
}

/// The real system, through `autostart::state` and `autostart::set`.
#[derive(Clone)]
pub struct Real {
    id: Identity,
    exe: PathBuf,
}

impl Real {
    /// `None` when this program's path cannot be told.
    pub fn new() -> Option<Real> {
        Some(Real {
            id: identity(),
            exe: autostart::launcher()?,
        })
    }
}

impl System for Real {
    fn state(&self) -> State {
        autostart::state(&self.id, &self.exe)
    }
    fn set(&self, command: Option<&Command>) -> Result<(), Error> {
        autostart::set(&self.id, command)
    }
}

/// What the worker thread brings back to the window.
pub enum Done {
    /// The entry as the system has it now.
    Read(State),
    /// The switch after a turn: what took, and why not.
    Turned(Switch),
}

/// The switch: what the system said last, and why the last turn failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub state: State,
    pub failed: Option<Failure>,
    /// The first press on a switch that would replace another copy's entry: the line under it
    /// asks for a second.
    pub confirm: bool,
}

impl Default for Switch {
    fn default() -> Switch {
        Switch {
            state: State::Off,
            failed: None,
            confirm: false,
        }
    }
}

impl Switch {
    /// Reads the system again, on the caller's thread (the tests'; the window reads on a worker
    /// and hands the answer to [`Switch::read`]). A failure said before stays until the next turn.
    #[cfg(test)]
    pub fn refresh(&mut self, sys: &dyn System) {
        self.read(sys.state());
    }

    /// Takes a state read from the system (on a worker thread). A question about another
    /// copy's entry is dropped when the entry is no longer the one it named.
    pub fn read(&mut self, state: State) {
        if state != self.state {
            self.confirm = false;
        }
        self.state = state;
    }

    /// The person pressed the switch: true when it is to be turned now ([`Switch::flip`]).
    /// Turning it on over another copy's entry first asks, with the line under the switch, and
    /// only a second press replaces it.
    pub fn press(&mut self) -> bool {
        let other = matches!(&self.state, State::Other(p) if !p.is_empty());
        if other && !self.on() && !self.confirm {
            self.confirm = true;
            self.failed = None;
            return false;
        }
        self.confirm = false;
        true
    }

    /// The question is put away without an answer (the settings page was left).
    pub fn forget_question(&mut self) {
        self.confirm = false;
    }

    /// Whether the switch is drawn on: only an entry of this copy that the system will run.
    pub fn on(&self) -> bool {
        self.state.is_on()
    }

    /// The person turned the switch: on writes the entry (taking back a "turned off" left in
    /// the system's settings, replacing another copy's entry), off removes it. The state is read
    /// back from the system afterwards, so the switch shows what took.
    pub fn flip(&mut self, sys: &dyn System, exe: Option<PathBuf>) {
        let result = if self.on() {
            sys.set(None)
        } else {
            match exe {
                Some(exe) => sys.set(Some(&command(exe))),
                None => Err(Error::NoPlace),
            }
        };
        self.failed = result.err().map(|e| Failure::of(&e));
        self.confirm = false;
        self.state = sys.state();
    }

    /// A `--demo` run: the switch flips in memory and nothing is written.
    pub fn flip_demo(&mut self) {
        self.state = if self.on() { State::Off } else { State::Ours };
        self.failed = None;
    }

    /// The line under the switch, in the interface language, and whether it is a warning (a
    /// turn that did not take): why it did not take, the question before another copy's entry
    /// is replaced, or what the system has that the switch alone does not show. `None` when the
    /// switch says it all.
    pub fn note(&self) -> Option<(String, bool)> {
        if let Some(f) = &self.failed {
            let why = match f {
                Failure::NotInBundle => tl(
                    "Yalnızca Uygulamalar klasöründeki Sözlük.app ile olur.",
                    "Only works from Sözlük.app in the Applications folder.",
                )
                .into(),
                Failure::Bundle => tl(
                    "Önce Sözlük'ü Uygulamalar klasörüne taşıyın.",
                    "Move Sözlük to the Applications folder first.",
                )
                .into(),
                Failure::NoPlace => tl(
                    "Bu sistemde açılışta başlatma yeri bulunamadı.",
                    "This system has no place for apps that start at sign-in.",
                )
                .into(),
                Failure::Other(why) => {
                    tf!("Olmadı: {}", "Failed: {}", crate::lang::plain_error(why))
                }
            };
            return Some((why, true));
        }
        if self.confirm
            && let State::Other(program) = &self.state
        {
            return Some((
                tf!(
                    "Başka bir kopya kayıtlı: {}. Yerine koymak için yeniden tıklayın.",
                    "Another copy is registered: {}. Click again to replace it.",
                    program
                ),
                false,
            ));
        }
        let info = match &self.state {
            State::Disabled => Some(
                tl(
                    "Sistem ayarlarında kapatılmış. Açarsanız yeniden açılır.",
                    "Turned off in the system's settings. Turning it on turns it back on.",
                )
                .into(),
            ),
            State::Other(program) if !program.is_empty() => Some(tf!(
                "Açılışta başka bir kopya başlıyor: {}",
                "Another copy starts at sign-in: {}",
                program
            )),
            State::Other(_) => Some(
                tl(
                    "Açılış kaydı okunamadı. Açarsanız yenisi yazılır.",
                    "The sign-in entry cannot be read. Turning it on writes a new one.",
                )
                .into(),
            ),
            _ => None,
        };
        info.map(|text| (text, false))
    }
}

#[cfg(test)]
mod tests;
