//! What the app keeps between runs, in `settings.ini` in the app's data folder
//! (`mdshared_app::settings::data_dir`; `%LOCALAPPDATA%\sozluk` on Windows).

use std::path::PathBuf;

use mdshared_app::settings::{self, Writer, escape, unescape};

use mdshared_app::backdrop::Backdrop;

use crate::lang::Lang;
use crate::theme::Mode;
use crate::turkish::{is_word_char, lower};

pub const APP: &str = "sozluk";

/// `--demo`: settings are neither read nor written (for screenshots and trials).
pub static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Debug)]
pub struct Prefs {
    pub mode: Mode,
    /// The interface language (Turkish unless English is chosen).
    pub lang: Lang,
    /// Mica or Acrylic behind the chrome (Windows 11).
    pub backdrop: Backdrop,
    pub full: bool,
    pub on_top: bool,
    /// Ask sozluk.gov.tr for an entry that is not downloaded yet.
    pub live: bool,
    /// Check what is copied to the clipboard.
    pub watch_clipboard: bool,
    /// Check for a newer offline dictionary once a day, and download it.
    pub auto_dict: bool,
    /// Search TDK's other dictionaries too (on unless turned off; off in `--demo`, whose
    /// screenshots ask for it with their own flag).
    pub ozel: bool,
    pub ozel_mask: u16,
    /// Show how an entry used to read (needs `history.sqlite`).
    pub history_notes: bool,
    /// Look for a newer Sözlük at launch (only the macOS application updates itself).
    pub update_check: bool,
    /// When the offline dictionary was last checked (seconds since 1970).
    pub dict_checked: u64,
    /// When an automatic check was last started (not shown): after a failed one the next waits.
    pub dict_tried: u64,
    /// The window's close hides it to the tray instead of quitting.
    pub tray_close: bool,
    /// The window's minimise hides it to the tray instead of the taskbar.
    pub tray_min: bool,
    /// Ctrl+Alt+K looks up the word selected in any application (Windows).
    pub lookup_key: bool,
    pub pinned: Vec<String>,
    pub history: Vec<String>,
    /// Words the line check takes as names.
    pub ignore: Vec<String>,
    pub last: Option<String>,
    /// Where the window was (its outer top left, physical pixels), in either view.
    pub pos: Option<(i32, i32)>,
    /// The Full view's size (logical pixels) as last left; the compact view keeps its own size.
    pub full_size: Option<(f32, f32)>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            mode: Mode::Light,
            lang: Lang::Tr,
            backdrop: Backdrop::Off,
            full: false,
            on_top: false,
            live: true,
            watch_clipboard: false,
            auto_dict: true,
            ozel: true,
            ozel_mask: crate::ozel::Dict::DEFAULT,
            history_notes: true,
            update_check: true,
            dict_checked: 0,
            dict_tried: 0,
            tray_close: false,
            tray_min: false,
            lookup_key: false,
            pinned: Vec::new(),
            history: Vec::new(),
            ignore: Vec::new(),
            last: None,
            pos: None,
            full_size: None,
        }
    }
}

const SEP: char = '\u{1f}';

#[derive(Debug, PartialEq, Eq)]
pub enum NameError {
    NotAWord,
    Duplicate,
    Missing,
}

fn list(v: &str) -> Vec<String> {
    unescape(v)
        .split(SEP)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn join(v: &[String]) -> String {
    escape(&v.join(&SEP.to_string()))
}

impl Prefs {
    pub fn path() -> Option<PathBuf> {
        if DEMO.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        settings::default_settings_path(APP)
    }

    pub fn load() -> Prefs {
        match Prefs::path().and_then(|path| settings::read(&path).ok().flatten()) {
            Some(text) => Prefs::parse(&text),
            None if DEMO.load(std::sync::atomic::Ordering::Relaxed) => Prefs {
                ozel: false,
                ..Prefs::default()
            },
            None => Prefs::default(),
        }
    }

    fn parse(text: &str) -> Prefs {
        let mut p = Prefs::default();
        let (mut x, mut y, mut fw, mut fh) = (None, None, None, None);
        // 0.11.0 and older saved no count: they knew ten dictionaries.
        let mut known = 10;
        let mut mask = None;
        for (k, v) in settings::pairs(text) {
            match k {
                "theme" => p.mode = Mode::from_key(v),
                "lang" => p.lang = Lang::from_key(v),
                "backdrop" => p.backdrop = Backdrop::parse(v).unwrap_or(Backdrop::Off),
                "full" => p.full = v == "1",
                "on_top" => p.on_top = v == "1",
                "live" => p.live = v != "0",
                "watch_clipboard" => p.watch_clipboard = v == "1",
                "auto_dict" => p.auto_dict = v != "0",
                "ozel" => p.ozel = v == "1",
                "ozel_mask" => mask = v.parse().ok(),
                // Only Sözlük writes the count, so one it cannot read is taken as the current one,
                // and never as fewer than the ten every saved mask knew.
                "ozel_dicts" => {
                    known = v
                        .parse::<usize>()
                        .map_or(crate::ozel::Dict::ALL.len(), |n| n.max(10))
                }
                "history_notes" => p.history_notes = v != "0",
                "update_check" => p.update_check = v != "0",
                "dict_checked" => p.dict_checked = v.parse().unwrap_or(0),
                "dict_tried" => p.dict_tried = v.parse().unwrap_or(0),
                "tray_close" => p.tray_close = v == "1",
                "tray_min" => p.tray_min = v == "1",
                "lookup_key" => p.lookup_key = v == "1",
                "pinned" => p.pinned = list(v),
                "history" => p.history = list(v),
                "ignore" => p.ignore = list(v),
                "last" => p.last = Some(unescape(v)).filter(|s| !s.is_empty()),
                "x" => x = v.parse::<i32>().ok(),
                "y" => y = v.parse::<i32>().ok(),
                "full_w" => {
                    fw = v
                        .parse::<f32>()
                        .ok()
                        .filter(|w| (MIN_SIZE.0..=MAX_SIDE).contains(w))
                }
                "full_h" => {
                    fh = v
                        .parse::<f32>()
                        .ok()
                        .filter(|h| (MIN_SIZE.1..=MAX_SIDE).contains(h))
                }
                _ => {}
            }
        }
        p.pos = x.zip(y);
        p.full_size = fw.zip(fh);
        // A mask not saved, or unreadable, is the default; a saved one is widened if older.
        p.ozel_mask = mask.map_or(crate::ozel::Dict::DEFAULT, |m| {
            crate::ozel::Dict::upgrade(m, known)
        });
        p
    }

    pub fn save(&self) {
        let Some(path) = Prefs::path() else { return };
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = settings::write_atomic(&path, &self.render());
    }

    fn render(&self) -> String {
        let b = |x: bool| if x { "1" } else { "0" };
        let mut w = Writer::new("sozluk");
        w.line("theme", self.mode.key());
        w.line("lang", self.lang.key());
        w.line("backdrop", self.prefs_backdrop_key());
        w.line("full", b(self.full));
        w.line("on_top", b(self.on_top));
        w.line("live", b(self.live));
        w.line("watch_clipboard", b(self.watch_clipboard));
        w.line("auto_dict", b(self.auto_dict));
        w.line("ozel", b(self.ozel));
        w.line("ozel_mask", &self.ozel_mask.to_string());
        w.line("ozel_dicts", &crate::ozel::Dict::ALL.len().to_string());
        w.line("history_notes", b(self.history_notes));
        w.line("update_check", b(self.update_check));
        w.line("dict_checked", &self.dict_checked.to_string());
        w.line("dict_tried", &self.dict_tried.to_string());
        w.line("tray_close", b(self.tray_close));
        w.line("tray_min", b(self.tray_min));
        w.line("lookup_key", b(self.lookup_key));
        w.line("pinned", &join(&self.pinned));
        w.line("history", &join(&self.history));
        w.line("ignore", &join(&self.ignore));
        w.line("last", &escape(self.last.as_deref().unwrap_or("")));
        if let Some((x, y)) = self.pos {
            w.line("x", &x.to_string());
            w.line("y", &y.to_string());
        }
        if let Some((fw, fh)) = self.full_size {
            w.line("full_w", &format!("{fw:.0}"));
            w.line("full_h", &format!("{fh:.0}"));
        }
        w.finish()
    }

    /// The window size for the current view: Full as the user left it, compact always the same.
    pub fn window_size(&self) -> (f32, f32) {
        if self.full {
            self.full_size.unwrap_or(crate::app::FULL)
        } else {
            crate::app::COMPACT
        }
    }

    /// [`Prefs::window_size`] made to fit in `area` (logical px, the monitor's work area, when
    /// known): never larger than it, and never smaller than the window's least size.
    pub fn window_size_in(&self, area: Option<(f32, f32)>) -> (f32, f32) {
        fit_size(self.window_size(), area)
    }

    fn prefs_backdrop_key(&self) -> &'static str {
        self.backdrop.key()
    }

    /// Add or rename a single token, using the same casing rules as the checker.
    pub fn set_ignored_name(&mut self, old: Option<&str>, name: &str) -> Result<bool, NameError> {
        let name = name.trim();
        if name.is_empty() || !name.chars().all(is_word_char) {
            return Err(NameError::NotAWord);
        }
        let edit = match old {
            Some(old) => Some(
                self.ignore
                    .iter()
                    .position(|n| n == old)
                    .ok_or(NameError::Missing)?,
            ),
            None => None,
        };
        if old == Some(name) {
            return Ok(false);
        }
        let key = lower(name);
        if self
            .ignore
            .iter()
            .enumerate()
            .any(|(i, saved)| Some(i) != edit && lower(saved) == key)
        {
            return Err(NameError::Duplicate);
        }
        if let Some(i) = edit {
            self.ignore[i] = name.to_string();
        } else {
            self.ignore.push(name.to_string());
        }
        Ok(true)
    }

    pub fn remove_ignored_name(&mut self, name: &str) -> bool {
        let old_len = self.ignore.len();
        // An exact match first: an older file can hold the same name in two cases.
        if let Some(i) = self.ignore.iter().position(|n| n == name) {
            self.ignore.remove(i);
        } else {
            let key = lower(name);
            self.ignore.retain(|n| lower(n) != key);
        }
        self.ignore.len() != old_len
    }

    /// Puts `w` at the front of the history (kept to 50).
    pub fn visited(&mut self, w: &str) {
        self.visited_in(w, crate::ozel::Scope::All);
    }

    pub fn visited_in(&mut self, w: &str, scope: crate::ozel::Scope) {
        let key = crate::ozel::recent_key(w, scope);
        self.history.retain(|h| h != &key);
        self.history.insert(0, key);
        self.history.truncate(50);
        self.last = Some(w.to_string());
    }

    pub fn is_pinned(&self, w: &str) -> bool {
        self.pinned.iter().any(|p| p == w)
    }

    pub fn toggle_pin(&mut self, w: &str) -> bool {
        if self.is_pinned(w) {
            self.pinned.retain(|p| p != w);
            false
        } else {
            self.pinned.insert(0, w.to_string());
            true
        }
    }
}

/// The largest side a saved size may have, logical px: more is a damaged file.
const MAX_SIDE: f32 = 16384.0;

/// The least content size of the window, logical px.
pub const MIN_SIZE: (f32, f32) = (380.0, 520.0);

/// `want` made to fit in `area` (logical px; `None`: not known), but not below [`MIN_SIZE`].
pub fn fit_size(want: (f32, f32), area: Option<(f32, f32)>) -> (f32, f32) {
    let side = |want: f32, area: Option<f32>, least: f32| {
        let most = area
            .filter(|a| a.is_finite() && *a > 0.0)
            .unwrap_or(f32::MAX);
        want.min(most).max(least)
    };
    (
        side(want.0, area.map(|a| a.0), MIN_SIZE.0),
        side(want.1, area.map(|a| a.1), MIN_SIZE.1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_size_fits_the_work_area_and_a_damaged_one_is_dropped() {
        let mut p = Prefs {
            full: true,
            full_size: Some((2400.0, 1500.0)),
            ..Prefs::default()
        };
        // A smaller monitor than the one it was saved on.
        assert_eq!(p.window_size_in(Some((1280.0, 680.0))), (1280.0, 680.0));
        // Not known (Wayland before the window is shown): as saved.
        assert_eq!(p.window_size_in(None), (2400.0, 1500.0));
        // Never below the least size, even on a tiny or nonsense area.
        assert_eq!(p.window_size_in(Some((200.0, 0.0))), (380.0, 1500.0));
        assert_eq!(p.window_size_in(Some((f32::NAN, 300.0))), (2400.0, 520.0));
        p.full = false;
        assert_eq!(p.window_size_in(Some((1280.0, 600.0))), (420.0, 600.0));
        // An absurd size in the file is not restored.
        let text = Prefs::default().render() + "full_w=99999\nfull_h=800\n";
        assert_eq!(Prefs::parse(&text).full_size, None);
        let text = Prefs::default().render() + "full_w=1300\nfull_h=800\n";
        assert_eq!(Prefs::parse(&text).full_size, Some((1300.0, 800.0)));
    }

    #[test]
    fn the_tray_switches_are_off_by_default() {
        let p = Prefs::default();
        assert!(!p.tray_close && !p.tray_min);
        // A settings file from before them leaves both off.
        let p = Prefs::parse(&Prefs::default().render().replace("tray_close=0", ""));
        assert!(!p.tray_close && !p.tray_min);
    }

    #[test]
    fn the_lookup_shortcut_is_off_by_default_and_survives_a_save() {
        let p = Prefs::default();
        assert!(!p.lookup_key);
        assert!(!Prefs::parse("theme=dark\n").lookup_key);
        let p = Prefs {
            lookup_key: true,
            ..Prefs::default()
        };
        assert!(Prefs::parse(&p.render()).lookup_key);
    }

    #[test]
    fn the_special_dictionaries_are_on_by_default_and_recent_scope_is_not_the_start_scope() {
        use crate::ozel::{Dict, Scope, recent};
        let mut p = Prefs::parse("theme=dark\n");
        assert!(p.ozel);
        assert_eq!(p.ozel_mask, Dict::DEFAULT);
        assert!(p.ozel_mask & Dict::Osmanlica.bit() == 0);
        p.ozel = false;
        p.ozel_mask ^= Dict::Osmanlica.bit();
        p.visited("kalem");
        p.visited_in("kalem", Scope::One(Dict::Ads));
        let loaded = Prefs::parse(&p.render());
        assert!(!loaded.ozel);
        assert!(loaded.ozel_mask & Dict::Osmanlica.bit() != 0);
        assert_eq!(recent(&loaded.history[0]), ("kalem", Scope::One(Dict::Ads)));
        assert_eq!(recent(&loaded.history[1]), ("kalem", Scope::All));
        assert_eq!(loaded.last.as_deref(), Some("kalem"));
        assert_eq!(Scope::default(), Scope::All);
    }

    #[test]
    fn settings_from_ten_dictionaries_get_the_new_three_only_when_all_ten_were_on() {
        use crate::ozel::Dict;
        let new = Dict::Bati.bit() | Dict::Ls.bit() | Dict::Hts.bit();
        assert_eq!(Prefs::parse("ozel_mask=1023\n").ozel_mask, 8191);
        assert_eq!(
            Prefs::parse("ozel_mask=959\n").ozel_mask,
            959,
            "the old default"
        );
        assert_eq!(Prefs::parse("theme=dark\n").ozel_mask, Dict::DEFAULT);
        assert_eq!(Prefs::parse("ozel_mask=x\n").ozel_mask, Dict::DEFAULT);
        let chosen = 959 & !Dict::Ads.bit();
        assert_eq!(
            Prefs::parse(&format!("ozel_mask={chosen}\n")).ozel_mask,
            chosen
        );
        // Once saved with the count, turning the three off sticks.
        let p = Prefs {
            ozel_mask: 1023,
            ..Prefs::default()
        };
        assert!(p.render().contains("ozel_dicts=13"));
        assert_eq!(Prefs::parse(&p.render()).ozel_mask, 1023);
        assert_eq!(Prefs::parse(&p.render()).ozel_mask & new, 0);
        // Saved with the count, a mask is kept as it is, whatever its value.
        assert_eq!(
            Prefs::parse("ozel_mask=959\nozel_dicts=13\n").ozel_mask,
            959
        );
        assert_eq!(
            Prefs::parse("ozel_dicts=13\nozel_mask=8127\n").ozel_mask,
            8127
        );
        // A count it cannot read is the current one; one below ten is ten.
        assert_eq!(
            Prefs::parse("ozel_mask=8127\nozel_dicts=x\n").ozel_mask,
            8127
        );
        assert_eq!(
            Prefs::parse("ozel_mask=1023\nozel_dicts=0\n").ozel_mask,
            8191
        );
        assert_eq!(Prefs::parse("ozel_mask=959\nozel_dicts=3\n").ozel_mask, 959);
    }

    #[test]
    fn the_tray_switches_survive_a_save() {
        let mut p = Prefs {
            tray_close: true,
            ..Prefs::default()
        };
        let back = Prefs::parse(&p.render());
        assert!(back.tray_close && !back.tray_min);
        p.tray_close = false;
        p.tray_min = true;
        let back = Prefs::parse(&p.render());
        assert!(!back.tray_close && back.tray_min);
    }

    #[test]
    fn the_look_for_a_newer_version_is_on_until_switched_off() {
        let p = Prefs::default();
        assert!(p.update_check);
        assert!(Prefs::parse(&p.render().replace("update_check=1", "")).update_check);
        let off = Prefs {
            update_check: false,
            ..p
        };
        assert!(!Prefs::parse(&off.render()).update_check);
    }

    #[test]
    fn ignored_names_are_validated_and_saved() {
        let mut p = Prefs::default();
        assert_eq!(p.set_ignored_name(None, " İpek "), Ok(true));
        assert_eq!(p.set_ignored_name(None, "ipek"), Err(NameError::Duplicate));
        for invalid in [" ", "İpek Su", "İpek'in"] {
            assert_eq!(p.set_ignored_name(None, invalid), Err(NameError::NotAWord));
        }
        assert_eq!(p.set_ignored_name(Some("İpek"), "İpek"), Ok(false));
        assert_eq!(p.set_ignored_name(Some("İpek"), "İPEK"), Ok(true));
        assert_eq!(p.set_ignored_name(None, "Işıl"), Ok(true));
        assert_eq!(
            p.set_ignored_name(Some("İPEK"), "ışıl"),
            Err(NameError::Duplicate)
        );
        assert_eq!(p.set_ignored_name(Some("İPEK"), "Ekin"), Ok(true));
        let mut back = Prefs::parse(&p.render());
        assert_eq!(back.ignore, ["Ekin", "Işıl"]);
        assert!(back.remove_ignored_name("ışıl"));
        assert_eq!(Prefs::parse(&back.render()).ignore, ["Ekin"]);
    }
}
