//! The window: its state, what input does, and the live-lookup worker.

use crate::lang::tl;
use crate::tf;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use mdshared_ui::gfx::{Face, Gfx};
use mdshared_ui::host::{App, Button, Cx, Event};
use mdshared_ui::keys::KeyName;
use mdshared_ui::menu::Item;
use mdshared_ui::platform;
use mdshared_ui::submenu::Outcome;
use mdshared_ui::textfield::{
    EditLabels, FieldArea, FieldHit, FieldInput, FieldOutcome, TextField,
};
use mdshared_ui::tray::{self, Tray};
use winit::dpi::PhysicalSize;
use winit::window::WindowLevel;

use crate::check::{self, Kind, Token};
use crate::dict::{Index, Lookup, Store, fetch_live};
use crate::download;
use crate::history::{self, History, Note, OldSpelling, Removed, Replaced};
use crate::instance::Instance as SingleInstance;
use crate::launch::Launch;
use crate::ozel::{self, Dict, Scope};
use crate::prefs::{NameError, Prefs};
use crate::reverse;
use crate::theme::{Colors, Mode};
use crate::update::{self, Updater};
use mdshared_app::backdrop::Backdrop;
use mdshared_app::updater;
use std::sync::atomic::Ordering;

pub mod other;
pub mod reverse_tab;
pub mod settings_keys;
pub use reverse_tab::ReverseState;

pub const COMPACT: (f32, f32) = (420.0, 660.0);
pub const FULL: (f32, f32) = (1120.0, 740.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Lookup,
    Check,
    Pinned,
    Reverse,
    Database,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Lookup,
        Tab::Check,
        Tab::Pinned,
        Tab::Reverse,
        Tab::Database,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Tab::Lookup => tl("Ara", "Look up"),
            Tab::Check => tl("Denetle", "Check"),
            Tab::Pinned => tl("Sabitlenen", "Pinned"),
            Tab::Reverse => tl("Anlamdan", "By meaning"),
            Tab::Database => tl("Ayarlar", "Settings"),
        }
    }
    pub fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

/// Everything that can be clicked, as the last frame drew it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Title,
    Min,
    Max,
    Close,
    Theme(usize),
    Backdrop(usize),
    Lang(usize),
    Size(bool),
    OnTop,
    Back,
    Forward,
    Search,
    ClearSearch,
    ScopeMenu,
    ScopeClear,
    Suggestions,
    Tab(Tab),
    Result(usize),
    /// A headword to open (a compound, a variant, a pinned word, a synonym).
    Open(String),
    Recent(String, Scope),
    CopyHead,
    PinHead,
    Unpin(String),
    CheckField,
    ReverseField,
    /// Keep the reverse search to one word type (an index of `reverse::KINDS`), or to none.
    ReverseKind(Option<usize>),
    /// Download the meaning model.
    ModelGet,
    ModelCancel,
    ModelRemove,
    /// Show the meaning model's card in Settings.
    ModelCard,
    CheckPaste,
    CheckClear,
    CheckWatch,
    CheckFixAll,
    /// Apply one finding: the word where the frame drew it, and the text to put in.
    Apply(check::Fix),
    /// Keep a finding as it is.
    Keep(String),
    /// Take a word as a name from now on.
    Ignore(String),
    NameField,
    SaveName,
    EditName(String),
    DeleteName(String),
    CancelName,
    DbLive,
    DbFolder,
    DbRefresh,
    /// The offline dictionary's daily check, on or off.
    DictAuto,
    /// Check for a newer offline dictionary now.
    DictCheck,
    OzelToggle,
    OzelDelete,
    OzelShow(Dict),
    OzelRow(Dict),
    OzelMore(Dict),
    OzelSite,
    OzelAudio(String),
    /// The speaker of the shown entry with this index: its pronunciation (GTS).
    GtsAudio(usize),
    /// The notes on how an entry used to read, on or off.
    DbHistory,
    /// A reworded line of the Changes box (its index): its older wording opens or closes.
    Note(usize),
    /// Look for a newer Sözlük at launch, on or off (where this copy can update itself).
    UpdateAuto,
    /// Look for a newer Sözlük now.
    UpdateCheck,
    /// Download and install the newer version, then restart.
    UpdateGo,
    /// Open the page the new versions are downloaded from (a copy that cannot update itself).
    UpdatePage,
    /// Close hides the window to the tray, on or off.
    TrayClose,
    /// A second control for the same action as the hit inside, so that hovering one does not
    /// light up the other (a synonym chip and the meaning that links the same word, the pane's
    /// copy button and the copy icon).
    Alt(Box<Hit>),
    /// The page's scrollbar: a press jumps there, a drag moves the page.
    Scrollbar,
    /// Minimise hides the window to the tray, on or off.
    TrayMin,
    /// Start at sign-in (hidden in the tray), on or off.
    Autostart,
    /// Ctrl+Alt+K looks up the selected word anywhere, on or off.
    LookupKey,
    Retry,
    /// Shows or hides the technical detail of a failed lookup.
    LiveDetail,
    Content,
}

pub enum Msg {
    Live(String, Result<Option<String>, String>),
    /// From the offline dictionary's worker.
    Dict(download::Event),
    OzelDownload(download::OzelEvent),
    OzelIndex(u64, ozel::Index),
    OzelLive(
        u64,
        String,
        Dict,
        Result<Vec<serde_json::Value>, ozel::LiveError>,
    ),
    OzelAudioFailed,
    /// From the updater's threads.
    Update(updater::Event),
    /// The tray icon has something to say: take it with `Tray::events`.
    Tray,
    /// A second launch handed its command line over: take it with `Instance::take`.
    Handover,
    /// The lookup shortcut was pressed: what it copied.
    LookupKey(crate::hotkey::Grab),
    /// The application was opened again while it runs (macOS: the Dock icon, Finder, `open -a`).
    Reopen,
    /// The window shown in the turn before is on screen: give it the keyboard (macOS).
    Focus,
    /// The start-at-sign-in worker's answer, for the request with this number.
    Autostart(u64, crate::autostart::Done),
    /// The reverse search's index was built (as `reverse.sqlite.new`): the number of meanings.
    ReverseBuilt(Result<usize, String>),
    /// From the meaning model with this number.
    Meaning(u64, reverse::worker::Said),
    /// From the meaning model's download.
    Model(reverse::files::Event),
}

pub struct Toast {
    pub text: String,
    pub until: Instant,
}

pub struct Sozluk {
    pub ix: Index,
    pub store: Store,
    pub data_dir: Option<PathBuf>,
    pub prefs: Prefs,
    pub system_dark: bool,

    pub tab: Tab,
    /// Bumped on every change of page or entry: the content fades and slides in under a new
    /// name.
    pub page_epoch: u64,
    pub page_dir: f32,

    pub search: TextField,
    pub focus: Option<Field>,
    pub results: Vec<String>,
    pub sel: usize,
    /// The query the results are for; the list shows while it differs from the open word.
    pub results_for: String,
    pub other: other::Other,

    pub current: Option<String>,
    pub lookup: Lookup,
    /// `history.sqlite`, when there is one.
    pub history: Option<History>,
    /// What it says of the open word: the box under the entry, and the bar for an old spelling.
    pub notes: Vec<Note>,
    /// The reworded lines whose older wording is open (indices into `notes`).
    pub notes_open: HashSet<usize>,
    pub old_spelling: Option<OldSpelling>,
    /// The entries the server saw TDK replace or remove (`replaced.sqlite`), and, for a word
    /// TDK no longer has, its last entry.
    pub replaced: Option<Replaced>,
    pub removed: Option<Removed>,
    pub back: Vec<(String, Scope)>,
    pub forward: Vec<(String, Scope)>,
    pub live_tx: Option<Sender<String>>,
    pub live_pending: HashSet<String>,
    pub live_error: Option<String>,
    /// Whether the technical detail of `live_error` is shown.
    pub live_detail: bool,
    pub live_blocked_until: Option<Instant>,

    pub check_field: TextField,
    pub check_text: String,
    pub check_tokens: Vec<Token>,
    pub last_clip: Option<String>,

    pub name_field: TextField,
    pub name_editing: Option<String>,

    /// Reverse search: the description, the word type kept to (an index of
    /// [`reverse::KINDS`]), what it found, and the index and meaning model behind it.
    pub reverse_field: TextField,
    /// The description last taken from the search ([`is_description`]).
    reverse_taken: String,
    pub reverse_kind: Option<usize>,
    pub reverse_results: Vec<reverse::Found>,
    pub reverse: Option<reverse::Engine>,
    pub reverse_state: ReverseState,
    /// What the dictionary's worker said last, while the index is built from the old file.
    dict_held: Option<download::Event>,
    pub meaning: reverse_tab::Meaning,
    /// Settings is to scroll to the meaning model's card when it is next drawn.
    pub show_model: bool,

    pub hits: Vec<(Rect, Hit)>,
    pub rows_y: Vec<(Dict, f32)>,
    pub hover: Option<Hit>,
    pub pressed: Option<Hit>,
    pub pointer: (f32, f32),

    pub scroll: [f32; Tab::ALL.len()],
    pub content_h: f32,
    pub view_h: f32,
    /// The scrollbar's track and thumb height as last drawn, while there is more than a page.
    pub scroll_track: Option<(f32, f32, f32)>,
    /// While the scrollbar is dragged: where in the thumb it was taken.
    pub scroll_grab: Option<f32>,
    /// The Settings page's keyboard focus, over the controls it drew last.
    pub settings_keys: settings_keys::SettingsKeys,
    /// Where the page starts in the window (logical px), as last drawn.
    pub page_top: f32,

    pub toast: Option<Toast>,
    /// The fields' text rectangles in window coordinates, from the last frame.
    pub search_area: Rect,
    pub check_area: Rect,
    pub name_area: Rect,
    pub reverse_area: Rect,
    /// The boxes the fields are drawn in (screen px): a press anywhere in one is the field's.
    pub search_frame: Rect,
    pub check_frame: Rect,
    pub name_frame: Rect,
    pub reverse_frame: Rect,
    /// Mouse selection (drag, double and triple click, edge scroll) for each field.
    /// Each field's mouse, edit menu and edge scroll ([`FieldInput`]), by [`Field`].
    pub field_inputs: [FieldInput; Field::ALL.len()],
    /// Measures text for the pointers.
    pub gfx: Gfx,
    /// A field's right-click menu, and which field it is for.
    /// Findings the user chose to keep as they are, this session.
    pub kept: HashSet<String>,
    /// `--demo-switch`: flip the theme once, 1.5 s after start (to watch the transition).
    pub demo_switch: bool,
    demo_shot: Option<PathBuf>,
    demo_action: Option<String>,
    demo_scroll: Option<Dict>,
    take_demo_shot: bool,
    pub blink: Option<Duration>,
    pub counts: Option<(u64, u64, u64)>,
    pub cache_n: u64,
    /// The offline dictionary: what its worker last said, whether one is running, and the
    /// snapshot installed.
    pub dict: Option<download::Event>,
    pub dict_busy: bool,
    pub dict_installed: Option<download::Snapshot>,
    /// How many words the server's crawl covers, as recorded with the installed dictionary.
    pub crawl_words: Option<u64>,
    /// The offline dictionary file the index last took headwords from (path, size, time), so
    /// they are read again only when it changes.
    headwords_from: Option<(PathBuf, u64, Option<std::time::SystemTime>)>,
    /// The tray icon: there only while a tray switch is on or the window is in the tray.
    tray: Option<Tray>,
    /// The window is hidden to the tray.
    in_tray: bool,
    /// There is no tray now: none on this system, or none could be made yet (the switches
    /// cannot be turned on while it is so).
    pub tray_unavailable: bool,
    /// The start-at-sign-in switch, as the system last said ([`crate::autostart`]).
    pub autostart: crate::autostart::Switch,
    /// Where that switch reads and writes; `None` in a `--demo` run (nothing is touched) or
    /// when this program's path cannot be told.
    autostart_sys: Option<crate::autostart::Real>,
    /// Where the autostart worker sends its answers (with `autostart_sys`).
    autostart_proxy: Option<mdshared_ui::host::Proxy<Msg>>,
    /// For the workers started where no `Cx` is at hand (the reverse search's).
    proxy: Option<mdshared_ui::host::Proxy<Msg>>,
    /// The number of the last autostart request: an older answer is dropped.
    autostart_asked: u64,
    /// A turn of the switch is being written: another press, and a read, wait for it.
    autostart_writing: bool,
    /// `--tray`: the window starts hidden in the tray (the start-at-sign-in entry).
    pub start_in_tray: bool,
    /// The wait before the next try at a tray that could not be made, while one is wanted.
    pub tray_retry: Option<Duration>,
    /// The lookup shortcut, while it is registered.
    hotkey: Option<crate::hotkey::Hotkey>,
    /// The claim on being the one running Sözlük, which second launches reach.
    pub instance: SingleInstance,
    /// The application's own update: for a copy that can update itself or says why it cannot (not
    /// with `--demo`, nor a cargo build).
    pub updater: Option<Updater>,
    /// When the application's own update was last looked for (Unix seconds; 0: not yet).
    pub update_looked: u64,
    /// What to start once the window is gone, after an update; `main` takes it.
    pub restart: Rc<Cell<Option<update::Restart>>>,
}

pub use mdshared_ui::gfx::Rect;

/// The window's text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Search,
    Check,
    Name,
    Reverse,
}

impl Field {
    const ALL: [Self; 4] = [Self::Search, Self::Check, Self::Name, Self::Reverse];

    fn from_hit(hit: &Hit) -> Option<Self> {
        match hit {
            Hit::Search => Some(Self::Search),
            Hit::CheckField => Some(Self::Check),
            Hit::NameField => Some(Self::Name),
            Hit::ReverseField => Some(Self::Reverse),
            _ => None,
        }
    }
}

/// Which field has the keyboard after a change of tab. The box at the top is on every tab: it is the
/// description's on "Anlamdan", which takes the keyboard as it opens, and the search's elsewhere,
/// which keeps it. Other fields go with their tab.
fn focus_on(tab: Tab, had: Option<Field>) -> Option<Field> {
    match (tab, had) {
        (Tab::Reverse, _) => Some(Field::Reverse),
        (_, Some(Field::Search | Field::Reverse)) => Some(Field::Search),
        _ => None,
    }
}

/// Whether what stands in the search goes along to "Anlamdan": a description (more than one word)
/// typed there and not opened, once (`taken` is the last that went).
fn is_description(query: &str, not_opened: bool, taken: &str) -> bool {
    not_opened && query.trim().contains(char::is_whitespace) && query != taken
}

/// Whether there is a backdrop (Mica or Acrylic) to choose. Only Windows has one, so elsewhere
/// the Settings tab shows no row for it, the status strip names no key and Ctrl+B does nothing.
/// Windows 10 keeps the row, and says there that it takes Windows 11.
pub const HAS_BACKDROP: bool = cfg!(windows);

const FIELD_SCROLL: &str = "field-scroll";
/// The timer that looks again, now and then, whether the offline dictionary is due.
const DICT_CHECK: &str = "dict-check";
const DICT_LOOK: Duration = Duration::from_secs(3600);
/// The least time between two checks of the offline dictionary.
const DICT_EVERY: u64 = 86_400;
/// The least time between an automatic check that failed and the next automatic one: a failure
/// can come after a long download, and the hourly timer would repeat it every hour.
const DICT_RETRY: u64 = 6 * 3600;
/// The least time between two automatic looks for a newer Sözlük in a window left open; a launch
/// always looks.
const UPDATE_EVERY: u64 = 86_400;
/// macOS: the timers of a minimise on its way to the tray, and of the keyboard for a window on its
/// way out of the Dock. [`DOCK_MOVE`] is longer than the system takes to move a window.
const MINIMISED: &str = "minimised";
const LEAVE_DOCK: &str = "leave-dock";
const FOCUS: &str = "focus";
const DOCK_MOVE: Duration = Duration::from_millis(800);
/// The tray menu's items.
/// The timer of the next try at a tray that could not be made.
const TRAY_RETRY: &str = "tray-retry";
const TRAY_SHOW: u32 = 1;
const TRAY_QUIT: u32 = 2;
/// The timer that takes the keyboard for a window a second launch asked for: one turn of the loop
/// later, when a window shown again is on screen (a hidden one cannot be focused).
const RAISE: &str = "raise";

/// The fields' edit menu, in the interface's language.
fn edit_labels() -> EditLabels {
    EditLabels::new(
        tl("Kes", "Cut"),
        tl("Kopyala", "Copy"),
        tl("Yapıştır", "Paste"),
        tl("Tümünü seç", "Select all"),
    )
}

fn undoable_field() -> TextField {
    let mut field = TextField::new();
    field.set_undo(true);
    field
}

/// Whether a window left open looks for a newer Sözlük now: the launch's rule holds (the switch
/// is on and there is a settings file) and a day has passed since the last look.
fn update_due(enabled: bool, remembers: bool, looked: u64, now: u64) -> bool {
    updater::check_due(enabled, remembers, looked, now)
        && now.saturating_sub(looked) >= UPDATE_EVERY
}

/// Whether the offline dictionary is to be checked now: the switch is on, this is not `--demo`,
/// no check is running, and a day has passed since the last (or `missing`: there is no
/// dictionary at all, which only the start asks about, so that a failing check is not repeated
/// every hour). `tried` is when an automatic check was last started: one that did not end in a
/// check (`tried` after `checked`) is not followed by another for [`DICT_RETRY`].
fn dict_due(
    now: u64,
    checked: u64,
    tried: u64,
    auto: bool,
    demo: bool,
    busy: bool,
    missing: bool,
) -> bool {
    let failed_lately = tried > checked && now.saturating_sub(tried) < DICT_RETRY;
    auto && !demo
        && !busy
        && (missing || (now.saturating_sub(checked) >= DICT_EVERY && !failed_lately))
}
/// The largest file a drop is checked from: a film's subtitles are about 100 KB (twice that in
/// UTF-16); a film, or a text so long the check page would crawl, is not read.
const MAX_DROPPED: u64 = 1 << 20;

impl Sozluk {
    pub fn new() -> Sozluk {
        let data_dir = mdshared_app::settings::data_dir(crate::prefs::APP);
        let prefs = Prefs::load();
        crate::lang::set(prefs.lang);
        let ix = Index::load();
        // A dictionary downloaded last time but not yet put in place goes in before it is opened.
        // Not in a `--demo` run: it shares the data folder with a real Sözlük that may be running,
        // whose files and downloads are its own to put in place or clean.
        if let Some(d) = data_dir
            .as_deref()
            .filter(|_| !crate::prefs::DEMO.load(std::sync::atomic::Ordering::Relaxed))
        {
            ozel::sweep_audio_files();
            download::install_extra_pending(d, &download::GTSY);
            download::install_extra_pending(d, &download::REPLACED);
            download::install_extra_pending(d, &download::HISTORY);
            // What an older version left of the old dictionary, which nothing reads any more.
            download::remove_old(d);
            download::remove_old_beside_program();
            download::clean_startup(d);
            reverse::files::clean(d);
            if prefs.ozel {
                download::install_extra_pending(d, &download::OZEL);
            }
        }
        let store = Store::open(data_dir.as_deref());
        let history = History::open(data_dir.as_deref());
        let replaced = Replaced::open(data_dir.as_deref());
        let mut s = Sozluk {
            ix,
            store,
            data_dir,
            prefs,
            system_dark: platform::system_is_dark(),
            tab: Tab::Lookup,
            page_epoch: 0,
            page_dir: 0.0,
            search: undoable_field(),
            focus: Some(Field::Search),
            results: Vec::new(),
            sel: 0,
            results_for: String::new(),
            other: other::Other::default(),
            current: None,
            lookup: Lookup::Missing,
            history,
            notes: Vec::new(),
            notes_open: HashSet::new(),
            old_spelling: None,
            replaced,
            removed: None,
            back: Vec::new(),
            forward: Vec::new(),
            live_tx: None,
            live_pending: HashSet::new(),
            live_error: None,
            live_detail: false,
            live_blocked_until: None,
            check_field: undoable_field(),
            check_text: String::new(),
            check_tokens: Vec::new(),
            last_clip: None,
            name_field: undoable_field(),
            name_editing: None,
            reverse_field: undoable_field(),
            reverse_taken: String::new(),
            reverse_kind: None,
            reverse_results: Vec::new(),
            reverse: None,
            reverse_state: ReverseState::Idle,
            dict_held: None,
            meaning: Default::default(),
            show_model: false,
            hits: Vec::new(),
            rows_y: Vec::new(),
            hover: None,
            pressed: None,
            pointer: (0.0, 0.0),
            scroll: [0.0; Tab::ALL.len()],
            content_h: 0.0,
            view_h: 0.0,
            scroll_track: None,
            scroll_grab: None,
            settings_keys: Default::default(),
            page_top: 0.0,
            toast: None,
            search_area: Rect::new(0.0, 0.0, 0.0, 0.0),
            check_area: Rect::new(0.0, 0.0, 0.0, 0.0),
            name_area: Rect::new(0.0, 0.0, 0.0, 0.0),
            reverse_area: Rect::new(0.0, 0.0, 0.0, 0.0),
            search_frame: Rect::new(0.0, 0.0, 0.0, 0.0),
            check_frame: Rect::new(0.0, 0.0, 0.0, 0.0),
            name_frame: Rect::new(0.0, 0.0, 0.0, 0.0),
            reverse_frame: Rect::new(0.0, 0.0, 0.0, 0.0),
            field_inputs: std::array::from_fn(|_| FieldInput::new()),
            gfx: Gfx::new(),
            kept: HashSet::new(),
            demo_switch: false,
            demo_shot: None,
            demo_action: None,
            demo_scroll: None,
            take_demo_shot: false,
            blink: None,
            counts: None,
            cache_n: 0,
            dict: None,
            dict_busy: false,
            dict_installed: None,
            crawl_words: None,
            headwords_from: None,
            tray: None,
            in_tray: false,
            tray_unavailable: cfg!(not(any(windows, target_os = "linux", target_os = "macos"))),
            autostart: Default::default(),
            autostart_sys: None,
            autostart_proxy: None,
            proxy: None,
            autostart_asked: 0,
            autostart_writing: false,
            start_in_tray: false,
            tray_retry: None,
            hotkey: None,
            instance: SingleInstance::default(),
            updater: Updater::detect(),
            update_looked: 0,
            restart: Rc::default(),
        };
        if s.prefs.ozel {
            s.other.enabled.store(true, Ordering::Relaxed);
            s.other.load(s.data_dir.as_deref());
        } else {
            s.other.read_snapshot_files(s.data_dir.as_deref());
        }
        s.find_model();
        if let Some(w) = s.prefs.last.clone() {
            s.open_word(&w, false);
        }
        s
    }

    pub fn dark(&self) -> bool {
        self.prefs.mode.dark(self.system_dark)
    }

    pub fn full(&self) -> bool {
        self.prefs.full
    }

    pub fn demo_capture(&self) -> bool {
        self.demo_shot.is_some()
    }

    // ---- navigation ---------------------------------------------------------------------------

    pub fn set_tab(&mut self, t: Tab) {
        if t != self.tab {
            self.page_dir = if t.index() > self.tab.index() {
                1.0
            } else {
                -1.0
            };
            self.tab = t;
            self.page_epoch += 1;
            self.set_focus(focus_on(t, self.focus));
            if t == Tab::Reverse {
                self.open_reverse();
                let typed = self.search.text();
                if is_description(typed, self.showing_results(), &self.reverse_taken) {
                    self.reverse_taken = typed.to_string();
                    self.reverse_field.set_text(&self.reverse_taken);
                    self.field_changed(Field::Reverse);
                }
                // The next description typed replaces it.
                self.reverse_field.select_all();
            }
            if t == Tab::Database {
                self.refresh_counts();
                // The system's list may have changed while the window was open.
                self.refresh_autostart();
            } else {
                self.autostart.forget_question();
            }
        }
    }

    /// Reads the start-at-sign-in entry again on a worker thread (on macOS `launchctl` can take
    /// seconds); the switch shows the last known state until the answer comes
    /// (`Msg::Autostart`). Nothing in a `--demo` run, or while a turn is being written.
    fn refresh_autostart(&mut self) {
        let (Some(sys), Some(proxy)) = (self.autostart_sys.clone(), self.autostart_proxy.clone())
        else {
            return;
        };
        if self.autostart_writing {
            return;
        }
        self.autostart_asked += 1;
        let asked = self.autostart_asked;
        std::thread::spawn(move || {
            use crate::autostart::System;
            proxy.send(Msg::Autostart(
                asked,
                crate::autostart::Done::Read(sys.state()),
            ));
        });
    }

    /// The switch was pressed: written on a worker thread, after asking first when it would
    /// replace another copy's entry ([`crate::autostart::Switch::press`]).
    fn turn_autostart(&mut self) {
        if self.autostart_writing || !self.autostart.press() {
            return;
        }
        match (self.autostart_sys.clone(), self.autostart_proxy.clone()) {
            (Some(sys), Some(proxy)) => {
                self.autostart_writing = true;
                self.autostart_asked += 1;
                let asked = self.autostart_asked;
                let mut switch = self.autostart.clone();
                std::thread::spawn(move || {
                    switch.flip(&sys, mdshared_app::autostart::launcher());
                    proxy.send(Msg::Autostart(
                        asked,
                        crate::autostart::Done::Turned(switch),
                    ));
                });
            }
            _ if crate::prefs::DEMO.load(std::sync::atomic::Ordering::Relaxed) => {
                self.autostart.flip_demo()
            }
            // This program's path cannot be told: nothing is written, and that is said.
            _ => self.autostart.failed = Some(crate::autostart::Failure::NoPlace),
        }
    }

    /// The autostart worker's answer. One for an older request than the last is dropped: a
    /// read that started before a turn does not undo what the turn shows.
    fn autostart_done(&mut self, cx: &mut Cx<'_, Msg>, asked: u64, done: crate::autostart::Done) {
        use crate::autostart::Done;
        if let Done::Turned(_) = &done {
            self.autostart_writing = false;
        }
        if asked != self.autostart_asked {
            return;
        }
        match done {
            Done::Read(state) => self.autostart.read(state),
            Done::Turned(switch) => self.autostart = switch,
        }
        cx.request_redraw_all();
    }

    pub fn refresh_counts(&mut self) {
        self.store = Store::open(self.data_dir.as_deref());
        self.counts = self.store.crawl_counts();
        self.cache_n = self.store.cache_count();
        self.dict_installed = self.data_dir.as_deref().and_then(download::installed);
        self.crawl_words = self
            .data_dir
            .as_deref()
            .and_then(download::gtsy_installed)
            .and_then(|g| g.words);
        self.refresh_headwords();
    }

    /// Takes the headwords TDK added since the built-in list (those the offline dictionary has
    /// entries for), when the dictionary file is another than last time.
    fn refresh_headwords(&mut self) {
        let from = self.store.crawl_file().map(|p| {
            let m = std::fs::metadata(p).ok();
            (
                p.clone(),
                m.as_ref().map_or(0, |m| m.len()),
                m.and_then(|m| m.modified().ok()),
            )
        });
        if from == self.headwords_from {
            return;
        }
        self.headwords_from = from;
        let found = self.store.found_words();
        if self.ix.add_found(found) {
            // Search and the check go by the index: ask them again.
            self.results_for = String::new();
            self.recheck();
        }
    }

    fn dict_is_due(&self, missing: bool) -> bool {
        dict_due(
            unix_now(),
            self.prefs.dict_checked,
            self.prefs.dict_tried,
            self.prefs.auto_dict,
            crate::prefs::DEMO.load(std::sync::atomic::Ordering::Relaxed),
            self.dict_busy,
            missing,
        )
    }

    /// Starts the offline dictionary's worker, unless one is running or there is no data folder.
    fn start_dict(&mut self, cx: &mut Cx<'_, Msg>) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        if self.dict_busy {
            return;
        }
        self.dict_busy = true;
        self.dict = Some(download::Event::Checking);
        let ozel = self.prefs.ozel.then(|| self.other.begin_check()).flatten();
        let proxy = cx.proxy();
        std::thread::spawn(move || {
            let status = download::run(&dir, &|e| proxy.send(Msg::Dict(e)));
            if let Some(enabled) = ozel {
                download::run_ozel(&dir, &enabled, Some(status), &|e| {
                    proxy.send(Msg::OzelDownload(e))
                });
            }
        });
    }

    /// [`Self::start_dict`] for a check nobody asked for: the time is kept, so that a failed one
    /// is not followed by another within [`DICT_RETRY`].
    fn start_dict_auto(&mut self, cx: &mut Cx<'_, Msg>) {
        if !self.dict_busy && self.data_dir.is_some() {
            self.prefs.dict_tried = unix_now();
            self.prefs.save();
        }
        self.start_dict(cx);
    }

    /// What the offline dictionary's worker said. A checked download is put in place at once:
    /// the database is closed, swapped and opened again. While the reverse search's index is
    /// built from it that waits ([`Self::reverse_built`]): Windows does not rename an open file.
    fn dict_event(&mut self, cx: &mut Cx<'_, Msg>, e: download::Event) {
        let ends = matches!(
            e,
            download::Event::Ready(_) | download::Event::UpToDate(_) | download::Event::Failed(_)
        );
        if ends && self.reverse_state == ReverseState::Building {
            self.dict_held = Some(e);
            return;
        }
        match &e {
            download::Event::Ready(_) => {
                // Windows does not rename a file SQLite has open.
                self.store = Store::closed();
                let done = self
                    .data_dir
                    .as_deref()
                    .map(|d| download::install_extra(d, &download::GTSY));
                self.reload_extras();
                self.refresh_counts();
                if let Some(w) = self.current.clone() {
                    self.lookup = self.store.lookup(&w);
                    self.refresh_notes();
                    self.page_epoch += 1;
                }
                self.dict_busy = false;
                self.dict_checked_now();
                match done {
                    Some(Err(why)) => self.dict = Some(download::Event::Failed(why)),
                    _ => {
                        self.dict = Some(e);
                        self.toast(
                            cx,
                            tl(
                                "Çevrim dışı sözlük güncellendi",
                                "Offline dictionary updated",
                            ),
                        );
                    }
                }
                self.maybe_ozel_check(cx);
                self.reverse_source_changed();
                cx.request_redraw_all();
                return;
            }
            download::Event::UpToDate(_) => {
                if self.reload_extras() {
                    self.reverse_source_changed();
                    self.refresh_notes();
                    self.page_epoch += 1;
                }
                self.dict_busy = false;
                self.dict_checked_now();
            }
            download::Event::Failed(_) => {
                self.dict_busy = false;
                // The small databases are fetched even when the dictionary is not.
                if self.reload_extras() {
                    self.reverse_source_changed();
                    self.refresh_notes();
                    self.page_epoch += 1;
                }
            }
            _ => {}
        }
        self.dict = Some(e);
        self.maybe_ozel_check(cx);
        cx.request_redraw_all();
    }

    fn dict_checked_now(&mut self) {
        self.prefs.dict_checked = unix_now();
        self.prefs.save();
    }

    /// At launch, for a copy that can be replaced: clears what an earlier update left beside
    /// it and, when the switch is on, looks for a newer version. Not with `--demo`.
    fn updates_at_launch(&mut self, cx: &mut Cx<'_, Msg>) {
        let Some(files) = self.updater.as_ref().and_then(Updater::files) else {
            return;
        };
        if crate::prefs::DEMO.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        // The setup programs of earlier updates, in the temporary folder.
        if cfg!(windows) {
            update::clean_up_setups(&update::setup_dir());
        }
        let due = updater::check_due(self.prefs.update_check, Prefs::path().is_some(), 0, 0);
        if due {
            self.update_looked = unix_now();
        }
        let proxy = cx.proxy();
        updater::spawn_at_launch(update::APP, files.clone(), due, update::fetch, move |e| {
            proxy.send(Msg::Update(e));
        });
    }

    fn check_for_update(&mut self, cx: &mut Cx<'_, Msg>) {
        self.look_for_update(cx, true);
    }

    /// A look for a newer Sözlük: `manual` from the button, else the hourly timer's daily one.
    fn look_for_update(&mut self, cx: &mut Cx<'_, Msg>, manual: bool) {
        if self.updater.as_mut().is_some_and(|u| u.begin_check(manual)) {
            self.update_looked = unix_now();
            let proxy = cx.proxy();
            updater::spawn_check(update::APP, manual, update::fetch, move |e| {
                proxy.send(Msg::Update(e));
            });
        }
    }

    /// The hourly timer's look for a newer Sözlük, once a day, for a window left open (in the tray
    /// above all), which otherwise only looked when it was started.
    fn update_if_due(&mut self, cx: &mut Cx<'_, Msg>) {
        let demo = crate::prefs::DEMO.load(std::sync::atomic::Ordering::Relaxed);
        if !demo
            && update_due(
                self.prefs.update_check,
                Prefs::path().is_some(),
                self.update_looked,
                unix_now(),
            )
        {
            self.look_for_update(cx, false);
        }
    }

    fn install_update(&mut self, cx: &mut Cx<'_, Msg>) {
        let Some((offer, files)) = self.updater.as_mut().and_then(Updater::begin_install) else {
            return;
        };
        let proxy = cx.proxy();
        update::spawn_install(offer, files, move |e| {
            proxy.send(Msg::Update(e));
        });
    }

    /// What an updater thread said. An installed update closes the window as the close button
    /// does when it quits (the settings are saved), and `main` then starts the new version.
    fn update_event(&mut self, cx: &mut Cx<'_, Msg>, e: updater::Event) {
        let Some(u) = &mut self.updater else {
            return;
        };
        match e {
            updater::Event::Checked { manual, result } => {
                if let Some(v) = u.checked(manual, result) {
                    let text = tf!(
                        "Yeni sürüm {v}: Ayarlar'dan güncelleyin",
                        "New version {v}: update from Settings"
                    );
                    self.toast(cx, &text);
                }
            }
            updater::Event::Installed(result) => {
                if let Some(restart) = u.installed(result) {
                    self.restart.set(Some(restart));
                    return self.quit(cx);
                }
            }
        }
        cx.request_redraw_all();
    }

    /// Opens a headword. `push` keeps the one open now for Back.
    pub fn open_word(&mut self, w: &str, push: bool) {
        self.open_scoped(w, self.scope(), push, push);
    }

    fn open_scoped(&mut self, w: &str, scope: Scope, push: bool, explicit: bool) {
        let scope = scope.effective(self.prefs.ozel, self.prefs.ozel_mask);
        if self.prefs.ozel {
            self.other.scope = scope;
        }
        if self.current.as_deref() == Some(w) && self.other.shown_in == scope {
            self.results_for = self.search.text().to_string();
            self.search.select_all();
            if explicit
                && self.prefs.ozel
                && !self
                    .other
                    .rows
                    .iter()
                    .any(|r| matches!(r.state, other::State::Pending))
                && self
                    .other
                    .rows
                    .iter()
                    .any(|r| matches!(r.state, other::State::Missing | other::State::Failed(_)))
            {
                self.other.reload(Some(w), self.prefs.ozel_mask, true);
            }
            return;
        }
        if push && let Some(c) = self.current.take() {
            self.back.push((c, self.other.shown_in));
            self.forward.clear();
        }
        self.other.shown_in = scope;
        self.current = Some(w.to_string());
        // The existing subtitle tools can still use a local GTS entry. The entry column,
        // suggestions and network queries, however, follow the requested scope.
        self.lookup = self.store.lookup(w);
        self.refresh_notes();
        self.live_error = None;
        self.live_detail = false;
        self.sync_gts_none();
        if scope == Scope::All {
            self.prefs.visited(w);
        } else {
            self.prefs.visited_in(w, scope);
        }
        self.search.set_text(w);
        // Selected, so the next word typed replaces it; End or an arrow edits it instead.
        self.search.select_all();
        self.results_for = w.to_string();
        self.scroll[0] = 0.0;
        self.page_dir = 0.0;
        self.page_epoch += 1;
        if self.prefs.ozel {
            self.other.reload(Some(w), self.prefs.ozel_mask, explicit);
        }
        self.ask_live_if_missing();
    }

    /// Tells the other dictionaries whether the Güncel Türkçe Sözlük has nothing under the open
    /// word: then their rows with matches open by themselves, and close again when an entry
    /// turns up.
    pub fn sync_gts_none(&mut self) {
        let none = matches!(self.shown(), Lookup::Missing | Lookup::NotFound);
        self.other.set_gts_none(none);
    }

    /// What the page shows for the open word: TDK's entry, or, for a word TDK no longer has, the
    /// last entry the server saw (under a notice).
    pub fn shown(&self) -> &Lookup {
        match (&self.lookup, &self.removed) {
            (Lookup::NotFound, Some(r)) => &r.lookup,
            _ => &self.lookup,
        }
    }

    /// Puts downloaded `replaced.sqlite` and `history.sqlite` in place, closing the open ones first.
    /// Whether either was.
    fn reload_extras(&mut self) -> bool {
        let Some(dir) = self.data_dir.clone() else {
            return false;
        };
        let replaced = download::extra_pending(&dir, &download::REPLACED).is_some();
        let history = download::extra_pending(&dir, &download::HISTORY).is_some();
        let gtsy = download::extra_pending(&dir, &download::GTSY).is_some();
        if replaced {
            self.replaced = None;
            let _ = download::install_extra(&dir, &download::REPLACED);
            self.replaced = Replaced::open(Some(&dir));
        }
        if history {
            self.history = None;
            let _ = download::install_extra(&dir, &download::HISTORY);
            self.history = History::open(Some(&dir));
        }
        if gtsy {
            // Windows does not rename a file SQLite has open.
            self.store = Store::closed();
            let _ = download::install_extra(&dir, &download::GTSY);
            self.refresh_counts();
            if let Some(w) = self.current.clone() {
                self.lookup = self.store.lookup(&w);
            }
        }
        replaced || history || gtsy
    }

    /// Reads what the history says of the open word. Done when the lookup changes, not per frame.
    pub fn refresh_notes(&mut self) {
        self.notes.clear();
        self.notes_open.clear();
        self.old_spelling = None;
        self.removed = None;
        if !self.other.shown_in.gts() {
            return;
        }
        let Some(w) = self.current.clone() else {
            return;
        };
        if matches!(self.lookup, Lookup::NotFound) {
            self.removed = self.replaced.as_ref().and_then(|r| r.removed(&w));
        }
        if !self.prefs.history_notes {
            return;
        }
        let lookup = |n: &str| match self.store.lookup(n) {
            Lookup::Found(es) => es,
            _ => Vec::new(),
        };
        let is_headword =
            |n: &str| self.ix.contains_spelling(n) || lookup(n).iter().any(|e| e.headword == n);
        match &self.lookup {
            Lookup::Found(es) => {
                self.notes = history::notes(
                    self.history.as_ref(),
                    self.replaced.as_ref(),
                    &w,
                    es,
                    history::Current {
                        fetched: &self.store.observed_at(&w),
                        is_headword: &is_headword,
                        sibling_names: &|n| {
                            self.ix
                                .exact(n)
                                .into_iter()
                                .chain(self.ix.variants(n))
                                .map(str::to_owned)
                                .collect()
                        },
                        lookup: &lookup,
                    },
                );
            }
            Lookup::NotFound | Lookup::Missing if !self.ix.contains_spelling(&w) => {
                self.old_spelling = self
                    .history
                    .as_ref()
                    .and_then(|h| h.old_spelling(&w, is_headword));
            }
            _ => {}
        }
    }

    /// Whether the speaker of an entry is shown: when TDK gave it a code. Only `/gts-yeni` gives
    /// one; an entry of the old shape (`replaced.sqlite`'s, shown under a removed notice) has none.
    pub fn has_audio(&self, e: &crate::dict::Entry) -> bool {
        !e.audio.is_empty()
    }

    /// A click on an entry's speaker: plays its code.
    fn gts_audio(&mut self, cx: &mut Cx<'_, Msg>, i: usize) {
        let Lookup::Found(es) = self.shown() else {
            return;
        };
        let Some(code) = es.get(i).map(|e| e.audio.clone()) else {
            return;
        };
        self.play_gts(cx, code);
    }

    fn play_gts(&mut self, cx: &mut Cx<'_, Msg>, code: String) {
        if code.is_empty() || crate::prefs::DEMO.load(Ordering::Relaxed) {
            return;
        }
        let proxy = cx.proxy();
        std::thread::spawn(move || {
            if ozel::play_gts(&code).is_err() {
                proxy.send(Msg::OzelAudioFailed);
            }
        });
    }

    pub fn ask_live_if_missing(&mut self) {
        let Some(w) = self.current.clone() else {
            return;
        };
        if !self.other.shown_in.gts() || !matches!(self.lookup, Lookup::Missing) || !self.prefs.live
        {
            return;
        }
        if self.live_blocked_until.is_some_and(|t| t > Instant::now()) {
            self.live_error = Some("429 rate limit".into());
            return;
        }
        if let Some(tx) = &self.live_tx
            && self.live_pending.insert(w.clone())
        {
            let _ = tx.send(w);
        }
    }

    pub fn go_back(&mut self) {
        if let Some((w, scope)) = self.back.pop() {
            if let Some(c) = self.current.take() {
                self.forward.push((c, self.other.shown_in));
            }
            self.open_scoped(&w, scope, false, true);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some((w, scope)) = self.forward.pop() {
            if let Some(c) = self.current.take() {
                self.back.push((c, self.other.shown_in));
            }
            self.open_scoped(&w, scope, false, true);
        }
    }

    pub fn update_results(&mut self) {
        self.rebuild_results();
        if self.tab != Tab::Lookup {
            self.set_tab(Tab::Lookup);
        }
    }

    fn rebuild_results(&mut self) {
        let q = self.search.text().to_string();
        self.results = if self.prefs.ozel {
            self.other.scope = self.scope();
            self.other.suggestions(&self.ix, &q, self.prefs.ozel_mask)
        } else {
            self.ix
                .search(&q, 60)
                .into_iter()
                .map(str::to_string)
                .collect()
        };
        self.sel = 0;
        self.results_for = String::new();
        if self.prefs.ozel {
            self.other.preview_visible(&self.results);
        }
    }

    /// The results list is up while the query is not the open word.
    pub fn showing_results(&self) -> bool {
        !self.search.text().trim().is_empty() && self.results_for != self.search.text()
    }

    pub fn toast(&mut self, cx: &mut Cx<'_, Msg>, text: &str) {
        let until = cx.now() + Duration::from_millis(1600);
        self.toast = Some(Toast {
            text: text.to_string(),
            until,
        });
        cx.wake_at(until);
    }

    pub fn copy(&mut self, cx: &mut Cx<'_, Msg>, text: &str) {
        if platform::set_clipboard_text(text) {
            // Our own copy is not new text for "Check what I copy".
            self.last_clip = Some(text.to_string());
            let t = tf!(
                "Kopyalandı: \u{201c}{text}\u{201d}",
                "Copied \u{201c}{text}\u{201d}"
            );
            self.toast(cx, &t);
        }
    }

    // ---- launch options -----------------------------------------------------------------------

    /// Does what a command line asks, at start or when a second launch hands one over. The demo
    /// options count only at start: a hand-over has them taken off
    /// ([`Launch::without_demo`]), and `--demo-switch` is not read here.
    pub fn apply_launch(&mut self, l: &Launch) {
        if l.demo {
            self.demo_shot.clone_from(&l.demo_shot);
            self.demo_action.clone_from(&l.demo_action);
            if l.demo_shot.is_some() {
                self.prefs.full_size = Some((1120.0, 900.0));
            }
        }
        if l.demo && l.demo_lookup_key {
            self.prefs.lookup_key = true;
        }
        if l.demo && l.demo_ozel {
            self.prefs.ozel = true;
            self.prefs.live = false;
            self.other.enabled.store(true, Ordering::Relaxed);
            self.other.demo_pending = l.demo_ozel_pending;
            if l.demo_ozel_progress {
                self.other.update = Some(download::OzelEvent::Progress(69 << 20, Some(100 << 20)));
            }
            self.other.load(self.data_dir.as_deref());
        }
        if let Some(lang) = l.lang {
            self.prefs.lang = lang;
            crate::lang::set(lang);
        }
        if let Some(mode) = l.theme {
            self.prefs.mode = mode;
        }
        if let Some(full) = l.full {
            self.prefs.full = full;
        }
        if let Some(w) = &l.word {
            self.set_tab(Tab::Lookup);
            // So that the word open already also replaces a query typed since.
            self.search.set_text(w);
            self.open_word(w, true);
            self.set_focus(None);
        }
        if let Some(t) = &l.check {
            self.check_field.set_text(t.lines().next().unwrap_or(""));
            self.set_check_text(t);
            self.scroll[Tab::Check.index()] = 0.0;
        }
        if let Some(tab) = l.tab {
            self.set_tab(tab);
            self.set_focus(None);
        }
        if let Some(q) = &l.search {
            self.search.set_text(q);
            self.update_results();
        }
        if let Some(q) = &l.reverse {
            if l.tab.is_none() {
                self.set_tab(Tab::Reverse);
            }
            self.reverse_field.set_text(q);
            self.reverse_query();
        }
        // The page of the tab chosen above, scrolled down.
        if let Some(y) = l.scroll {
            self.scroll[self.tab.index()] = y as f32;
        }
    }

    /// A second launch while this window runs: it comes forward and does what that command line
    /// asks. A text to check with nothing else that picks a page shows the check page, so that
    /// the launch has something to show.
    fn handed_over(&mut self, cx: &mut Cx<'_, Msg>, args: &[String]) {
        // The demo options belong to the start of a demo run, not to a window already open.
        self.hand_over(cx, Launch::parse(args).without_demo());
    }

    /// What a second launch or the lookup shortcut asks of the window that is open.
    fn hand_over(&mut self, cx: &mut Cx<'_, Msg>, l: Launch) {
        // A start at sign-in while Sözlük already runs leaves the window where it is.
        if !l.tray {
            self.surface(cx);
        }
        if l == (Launch {
            tray: l.tray,
            ..Launch::default()
        }) {
            return;
        }
        self.cancel_pointers(cx);
        self.close_field_menus();
        self.pressed = None;
        let full = self.prefs.full;
        self.apply_launch(&l);
        if l.check.is_some() && l.tab.is_none() && l.word.is_none() && l.search.is_none() {
            self.set_tab(Tab::Check);
        }
        if l.search.is_some() && l.tab.is_none() && l.word.is_none() {
            self.set_focus(Some(Field::Search));
        }
        if l.theme.is_some() {
            cx.set_dark(self.dark());
        }
        if l.lang.is_some() {
            self.tray_menu();
        }
        if self.prefs.full != full {
            self.apply_size(cx);
            self.page_epoch += 1;
        }
        cx.request_redraw_all();
    }

    /// Brings the window to the person: out of the tray, out of the taskbar, to the front.
    fn surface(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.in_tray {
            self.show_from_tray(cx);
        }
        // `None` is a system that cannot tell.
        if cx.window().is_minimized() != Some(false) {
            cx.window().set_minimized(false);
        }
        cx.timer_at(RAISE, cx.now());
        cx.request_redraw_all();
    }

    // ---- check --------------------------------------------------------------------------------

    pub fn set_check_text(&mut self, text: &str) {
        self.check_text = text.replace("\r\n", "\n");
        self.recheck();
    }

    fn recheck(&mut self) {
        self.check_tokens = check::check(&self.ix, &self.check_text, &self.prefs.ignore);
    }

    fn ignored_names_changed(&mut self) {
        self.prefs.save();
        self.recheck();
    }

    fn clear_name_editor(&mut self) {
        self.name_editing = None;
        self.name_field.clear();
        if self.focus == Some(Field::Name) {
            self.set_focus(None);
        }
    }

    fn save_name(&mut self, cx: &mut Cx<'_, Msg>) {
        let adding = self.name_editing.is_none();
        match self
            .prefs
            .set_ignored_name(self.name_editing.as_deref(), self.name_field.text())
        {
            Ok(changed) => {
                if changed {
                    if let Some(old) = &self.name_editing {
                        self.kept.remove(&crate::turkish::lower(old));
                    }
                    self.ignored_names_changed();
                }
                self.clear_name_editor();
                if adding {
                    self.set_focus(Some(Field::Name));
                }
            }
            Err(err) => {
                self.set_focus(Some(Field::Name));
                let message = match err {
                    NameError::NotAWord => tl("Tek bir sözcük girin.", "Enter a single word."),
                    NameError::Duplicate => {
                        tl("Bu ad zaten kayıtlı.", "This name is already saved.")
                    }
                    NameError::Missing => {
                        self.clear_name_editor();
                        tl(
                            "Bu ad artık kayıtlı değil.",
                            "This name is no longer saved.",
                        )
                    }
                };
                self.toast(cx, message);
            }
        }
    }

    pub fn findings(&self) -> Vec<usize> {
        self.check_tokens
            .iter()
            .enumerate()
            .filter(|(_, t)| matches!(t.kind, Kind::Spelling { .. } | Kind::Pair { .. }))
            .filter(|(_, t)| !self.kept.contains(&crate::turkish::lower(&t.word)))
            .map(|(i, _)| i)
            .collect()
    }

    /// Applies a finding, unless the text changed under it since it was drawn (the clipboard
    /// watcher can put in another between the frame and the click).
    fn apply_fix(&mut self, fix: &check::Fix) {
        if let Some(text) = check::apply(&self.check_text, &self.check_tokens, fix) {
            self.set_check_text(&text);
            self.check_field.set_text(text.lines().next().unwrap_or(""));
        }
    }

    fn poll_clipboard(&mut self, cx: &mut Cx<'_, Msg>) {
        if !self.prefs.watch_clipboard {
            return;
        }
        // While the lookup shortcut has the clipboard, what is on it is the shortcut's copy.
        if !crate::hotkey::grabbing()
            && let Some(t) = platform::clipboard_text()
            && self.last_clip.as_deref() != Some(t.as_str())
            && t.chars().count() <= 4000
        {
            self.last_clip = Some(t.clone());
            if !t.trim().is_empty() {
                self.set_check_text(&t);
                cx.request_redraw_all();
            }
        }
        cx.timer_at("clipboard", cx.now() + Duration::from_millis(700));
    }

    // ---- window -------------------------------------------------------------------------------

    /// Asks for the current view's size, made to fit the monitor's work area. The size kept is
    /// the content's (what the person sees); winit's `request_inner_size` takes the surface's,
    /// which on Linux's client-drawn shadow is larger by the margin on each side, so the margin in
    /// force is added back.
    pub fn apply_size(&self, cx: &mut Cx<'_, Msg>) {
        let want = self.prefs.window_size_in(work_area(cx));
        let s = cx.window().inner_size();
        let (w, h) = surface_request(want, (s.width, s.height), cx.size(), cx.scale());
        let _ = cx.window().request_inner_size(PhysicalSize::new(w, h));
    }

    /// At the start, while the window is still hidden: a Full size saved on a larger monitor (or
    /// a damaged one) is made to fit the work area of the monitor the window is on.
    fn fit_to_screen(&self, cx: &mut Cx<'_, Msg>) {
        if self.prefs.window_size_in(work_area(cx)) != self.prefs.window_size() {
            self.apply_size(cx);
        }
    }

    /// Puts the window back where it was, while it is still hidden, if that place is still on a
    /// screen (a monitor unplugged since leaves the system's default place).
    fn restore_position(&self, cx: &mut Cx<'_, Msg>) {
        let Some((x, y)) = self.prefs.pos else { return };
        let w = cx.window();
        // The title row's middle must land on a monitor, so the window can always be dragged.
        let (px, py) = (x + 200, y + 20);
        let on_screen = w.available_monitors().any(|m| {
            let (p, s) = (m.position(), m.size());
            px >= p.x && py >= p.y && px < p.x + s.width as i32 && py < p.y + s.height as i32
        });
        if on_screen {
            w.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }
    }

    pub fn apply_on_top(&self, cx: &mut Cx<'_, Msg>) {
        cx.window().set_window_level(if self.prefs.on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        });
    }

    fn set_mode(&mut self, cx: &mut Cx<'_, Msg>, m: Mode) {
        self.prefs.mode = m;
        cx.set_dark(self.dark());
        self.prefs.save();
        self.toast(cx, m.label());
    }

    fn set_backdrop(&mut self, cx: &mut Cx<'_, Msg>, b: Backdrop) {
        self.prefs.backdrop = b;
        self.prefs.save();
        let label = match b {
            Backdrop::Off => tl("Arka plan kapalı", "Backdrop off"),
            Backdrop::Mica => "Mica",
            Backdrop::Acrylic => tl("Akrilik", "Acrylic"),
        };
        self.toast(cx, label);
        if b != Backdrop::Off && !platform::backdrop_available() {
            self.toast(
                cx,
                tl(
                    "Bu Windows'ta Mica ve Akrilik yok",
                    "This Windows has no Mica or Acrylic",
                ),
            );
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, h)| h.clone())
    }

    fn field_area(&self, f: Field, scale: f32) -> FieldArea {
        let (text, frame) = match f {
            Field::Search => (self.search_area, self.search_frame),
            Field::Check => (self.check_area, self.check_frame),
            Field::Name => (self.name_area, self.name_frame),
            Field::Reverse => (self.reverse_area, self.reverse_frame),
        };
        let hit = FieldHit {
            area: text,
            face: Face::Ui,
            size: 14.0,
            scale,
        };
        FieldArea::new(frame, hit)
    }

    fn field_mut(&mut self, f: Field) -> &mut TextField {
        match f {
            Field::Search => &mut self.search,
            Field::Check => &mut self.check_field,
            Field::Name => &mut self.name_field,
            Field::Reverse => &mut self.reverse_field,
        }
    }

    fn field_io(&mut self, f: Field) -> (&mut TextField, &mut FieldInput, &mut Gfx) {
        let field = match f {
            Field::Search => &mut self.search,
            Field::Check => &mut self.check_field,
            Field::Name => &mut self.name_field,
            Field::Reverse => &mut self.reverse_field,
        };
        (field, &mut self.field_inputs[f as usize], &mut self.gfx)
    }

    /// The field whose edit menu is open, if one is.
    pub fn menu_field(&self) -> Option<Field> {
        Field::ALL
            .into_iter()
            .find(|f| self.field_inputs[*f as usize].menu_open())
    }

    /// Closes any field's edit menu.
    pub fn close_field_menus(&mut self) {
        for input in &mut self.field_inputs {
            input.close_menu();
        }
    }

    /// What a field's input did: draw again, and act on new text as after typing.
    fn field_outcome(&mut self, cx: &mut Cx<'_, Msg>, f: Field, outcome: FieldOutcome) {
        if outcome == FieldOutcome::Edited {
            self.field_changed(f);
        }
        if outcome.redraw() {
            cx.request_redraw_all();
        }
    }

    fn field_key(&mut self, cx: &mut Cx<'_, Msg>, f: Field, event: &Event) -> bool {
        let area = self.field_area(f, cx.scale());
        let focused = self.focus == Some(f);
        let (field, input, gfx) = self.field_io(f);
        input.set_labels(edit_labels());
        let outcome = input.event(cx, field, gfx, area, focused, event);
        if input.menu_open() {
            self.hover = None;
            cx.set_cursor(mdshared_ui::cursor::Cursor::Default);
        }
        if outcome == FieldOutcome::Edited {
            self.field_changed(f);
        }
        self.arm_field_scroll(cx);
        outcome.taken()
    }

    fn move_field_pointers(&mut self, cx: &mut Cx<'_, Msg>, x: f32, y: f32) {
        let (now, scale) = (cx.now(), cx.scale());
        for f in Field::ALL {
            let area = self.field_area(f, scale);
            let (field, input, gfx) = self.field_io(f);
            if input.pointer_move(field, gfx, area, (x, y), now).redraw() {
                cx.request_redraw_all();
            }
        }
    }

    /// Keeps a drag's edge scroll going while the pointer rests past a field's end.
    fn arm_field_scroll(&self, cx: &mut Cx<'_, Msg>) {
        match self
            .field_inputs
            .iter()
            .filter_map(FieldInput::deadline)
            .min()
        {
            Some(at) => cx.timer_at(FIELD_SCROLL, at),
            None => {
                cx.cancel_timer(FIELD_SCROLL);
            }
        }
    }

    /// Ends every field's drag and closes its edit menu.
    fn cancel_pointers(&mut self, cx: &mut Cx<'_, Msg>) {
        for input in &mut self.field_inputs {
            input.cancel();
        }
        self.arm_field_scroll(cx);
    }

    /// The field's text changed: search, check the line again, or leave the name draft unsaved.
    fn field_changed(&mut self, f: Field) {
        match f {
            Field::Search => self.update_results(),
            Field::Check => {
                let t = self.check_field.text().to_string();
                self.set_check_text(&t);
            }
            Field::Name => {}
            Field::Reverse => {
                self.scroll[Tab::Reverse.index()] = 0.0;
                self.reverse_query();
            }
        }
    }

    pub fn set_focus(&mut self, focus: Option<Field>) {
        if self.focus != focus {
            if let Some(old) = self.focus {
                self.field_mut(old).set_preedit(None);
            }
            self.focus = focus;
        }
    }

    fn focus_search(&mut self) {
        self.set_focus(Some(Field::Search));
        self.search.select_all();
    }

    fn activate(&mut self, cx: &mut Cx<'_, Msg>, h: Hit) {
        let h = match h {
            Hit::Alt(h) => *h,
            h => h,
        };
        match h {
            Hit::Close => return self.close(cx),
            Hit::Min => {
                if !self.prefs.tray_min || !self.hide_to_tray(cx) {
                    cx.minimize();
                }
            }
            Hit::Max => cx.toggle_maximize(),
            Hit::Theme(i) => self.set_mode(cx, Mode::ALL[i]),
            Hit::Backdrop(i) => self.set_backdrop(cx, Backdrop::from_index(i)),
            Hit::Lang(i) => {
                let l = crate::lang::Lang::ALL[i];
                self.prefs.lang = l;
                crate::lang::set(l);
                self.prefs.save();
                self.tray_menu();
                self.toast(cx, l.name());
                cx.request_redraw_all();
            }
            Hit::Size(full) => {
                if self.prefs.full != full {
                    self.prefs.full = full;
                    self.apply_size(cx);
                    self.page_epoch += 1;
                    self.prefs.save();
                }
            }
            Hit::OnTop => {
                self.prefs.on_top = !self.prefs.on_top;
                self.apply_on_top(cx);
                self.prefs.save();
                let t = if self.prefs.on_top {
                    tl("Hep üstte", "Stays on top")
                } else {
                    tl("Artık üstte değil", "No longer on top")
                };
                self.toast(cx, t);
            }
            Hit::Back => self.go_back(),
            Hit::Forward => self.go_forward(),
            Hit::ClearSearch if self.tab == Tab::Reverse => {
                self.reverse_field.clear();
                self.field_changed(Field::Reverse);
                self.set_focus(Some(Field::Reverse));
            }
            Hit::ClearSearch => {
                self.search.clear();
                self.results.clear();
                self.set_focus(Some(Field::Search));
            }
            Hit::Tab(t) => self.set_tab(t),
            Hit::Result(i) => {
                if let Some(w) = self.results.get(i).cloned() {
                    self.open_word(&w, true);
                }
            }
            Hit::Open(w) => {
                self.set_tab(Tab::Lookup);
                // So that the word open already also replaces a query typed since.
                self.search.set_text(&w);
                self.open_word(&w, true);
            }
            Hit::Recent(w, scope) => {
                self.set_tab(Tab::Lookup);
                self.open_scoped(&w, scope, true, true);
            }
            Hit::ScopeMenu
            | Hit::ScopeClear
            | Hit::OzelToggle
            | Hit::OzelDelete
            | Hit::OzelShow(_)
            | Hit::OzelRow(_)
            | Hit::OzelMore(_)
            | Hit::OzelSite
            | Hit::OzelAudio(_) => {
                self.activate_ozel(cx, h);
            }
            Hit::LiveDetail => self.live_detail = !self.live_detail,
            Hit::GtsAudio(i) => self.gts_audio(cx, i),
            Hit::CopyHead => {
                if let Some(w) = self.current.clone() {
                    self.copy(cx, &w);
                }
            }
            Hit::PinHead => {
                if let Some(w) = self.current.clone() {
                    let on = self.prefs.toggle_pin(&w);
                    self.prefs.save();
                    self.toast(
                        cx,
                        if on {
                            tl("Sabitlendi", "Pinned")
                        } else {
                            tl("Sabitleme kaldırıldı", "Unpinned")
                        },
                    );
                }
            }
            Hit::Unpin(w) => {
                self.prefs.pinned.retain(|p| *p != w);
                self.prefs.save();
            }
            Hit::CheckPaste => {
                if let Some(t) = platform::clipboard_text() {
                    self.check_field.set_text(t.lines().next().unwrap_or(""));
                    self.set_check_text(&t);
                }
            }
            Hit::CheckClear => {
                self.check_field.clear();
                self.set_check_text("");
                self.set_focus(Some(Field::Check));
            }
            Hit::CheckWatch => {
                self.prefs.watch_clipboard = !self.prefs.watch_clipboard;
                self.prefs.save();
                if self.prefs.watch_clipboard {
                    self.last_clip = platform::clipboard_text();
                    cx.timer_at("clipboard", cx.now() + Duration::from_millis(700));
                }
            }
            Hit::CheckFixAll => {
                let fixed = check::fixed(&self.check_text, &self.check_tokens);
                self.set_check_text(&fixed);
                self.check_field
                    .set_text(fixed.lines().next().unwrap_or(""));
                if platform::set_clipboard_text(&fixed) {
                    self.last_clip = Some(fixed);
                    self.toast(cx, tl("Düzeltilmiş metin kopyalandı", "Fixed text copied"));
                }
            }
            Hit::Apply(fix) => self.apply_fix(&fix),
            Hit::Keep(w) => {
                self.kept.insert(crate::turkish::lower(&w));
            }
            Hit::Ignore(w) => {
                if self.prefs.set_ignored_name(None, &w) == Ok(true) {
                    self.ignored_names_changed();
                }
            }
            Hit::SaveName => self.save_name(cx),
            Hit::EditName(w) => {
                self.name_field.set_text(&w);
                self.name_field.select_all();
                self.name_editing = Some(w);
                self.set_focus(Some(Field::Name));
            }
            Hit::DeleteName(w) => {
                if self.prefs.remove_ignored_name(&w) {
                    let key = crate::turkish::lower(&w);
                    if self
                        .name_editing
                        .as_ref()
                        .is_some_and(|n| crate::turkish::lower(n) == key)
                    {
                        self.clear_name_editor();
                    }
                    self.kept.remove(&key);
                    self.ignored_names_changed();
                }
            }
            Hit::CancelName => self.clear_name_editor(),
            Hit::DbLive => {
                self.prefs.live = !self.prefs.live;
                self.prefs.save();
            }
            Hit::DbFolder => {
                let target = self
                    .store
                    .crawl_file()
                    .cloned()
                    .or_else(|| self.store.cache_path.clone());
                if let Some(p) = target {
                    platform::reveal_in_file_manager(&p);
                }
            }
            Hit::DbRefresh => {
                self.refresh_counts();
                if let Some(w) = self.current.clone() {
                    self.lookup = self.store.lookup(&w);
                    self.refresh_notes();
                }
                self.toast(cx, tl("Veritabanı yeniden okundu", "Database read again"));
            }
            Hit::DictAuto => {
                self.prefs.auto_dict = !self.prefs.auto_dict;
                self.prefs.save();
            }
            Hit::DictCheck => self.start_dict(cx),
            Hit::UpdateAuto => {
                self.prefs.update_check = !self.prefs.update_check;
                self.prefs.save();
            }
            Hit::UpdateCheck => self.check_for_update(cx),
            Hit::UpdateGo => self.install_update(cx),
            Hit::UpdatePage => {
                platform::open_url(update::RELEASES);
            }
            Hit::Note(i) => {
                if !self.notes_open.remove(&i) {
                    self.notes_open.insert(i);
                }
            }
            Hit::DbHistory => {
                self.prefs.history_notes = !self.prefs.history_notes;
                self.prefs.save();
                self.refresh_notes();
            }
            Hit::TrayClose | Hit::TrayMin => {
                let on = if h == Hit::TrayClose {
                    &mut self.prefs.tray_close
                } else {
                    &mut self.prefs.tray_min
                };
                // Without a tray a switch that is on (kept from before) can be turned off, not on.
                if !self.tray_unavailable || *on {
                    *on = !*on;
                    self.sync_tray(cx);
                    self.prefs.save();
                }
            }
            Hit::Autostart => self.turn_autostart(),
            Hit::LookupKey => {
                self.prefs.lookup_key = !self.prefs.lookup_key;
                self.prefs.save();
                self.sync_hotkey(cx, true);
            }
            Hit::Retry => {
                self.live_blocked_until = None;
                self.other.blocked_until = None;
                self.live_error = None;
                if let Some(w) = &self.current {
                    self.live_pending.remove(w);
                }
                self.ask_live_if_missing();
            }
            Hit::Search => self.focus_search(),
            Hit::CheckField => self.set_focus(Some(Field::Check)),
            Hit::NameField => self.set_focus(Some(Field::Name)),
            Hit::ReverseField => self.set_focus(Some(Field::Reverse)),
            Hit::ReverseKind(k) => {
                self.reverse_kind = if self.reverse_kind == k { None } else { k };
                self.scroll[Tab::Reverse.index()] = 0.0;
                self.reverse_query();
            }
            Hit::ModelGet => self.get_model(),
            Hit::ModelCancel => self.cancel_model(),
            Hit::ModelRemove => self.remove_model(cx),
            Hit::ModelCard => {
                self.set_tab(Tab::Database);
                self.show_model = true;
            }
            Hit::Title | Hit::Content | Hit::Suggestions | Hit::Scrollbar | Hit::Alt(_) => {}
        }
        cx.request_redraw_all();
    }

    /// The window's close: quit, or to the tray when that is on and there is a tray.
    fn close(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.prefs.tray_close && self.hide_to_tray(cx) {
            return;
        }
        self.quit(cx);
    }

    fn quit(&mut self, cx: &mut Cx<'_, Msg>) {
        self.prefs.save();
        // A launch from now on starts afresh instead of reaching a window that is going.
        self.instance.release();
        cx.exit();
    }

    /// Hides the window and keeps the tray icon to bring it back. False, with the window as it
    /// was, when there is no tray (or the system cannot hide the window): the caller closes or
    /// minimises as usual, so a hidden window never has no way back.
    fn hide_to_tray(&mut self, cx: &mut Cx<'_, Msg>) -> bool {
        self.in_tray = true;
        self.sync_tray(cx);
        if self.tray.is_none() {
            self.in_tray = false;
            return false;
        }
        // A window the system minimised comes back hidden, not into the taskbar.
        if cx.window().is_minimized().unwrap_or(false) {
            cx.window().set_minimized(false);
        }
        cx.hide_window();
        if !cx.hidden() {
            // Wayland cannot hide a window.
            self.in_tray = false;
            self.sync_tray(cx);
            return false;
        }
        self.prefs.save();
        self.tray_menu();
        self.release_memory();
        true
    }

    /// The window went out of sight (minimised, or into the tray): the databases give their
    /// page caches back. The host does the same with what it draws with
    /// (`Config::release_when_hidden`).
    fn release_memory(&mut self) {
        self.release_reverse();
        self.other.release_memory();
        self.store.release_memory();
        if let Some(h) = &self.history {
            h.release_memory();
        }
        if let Some(r) = &self.replaced {
            r.release_memory();
        }
    }

    /// The application was opened again while it runs: the window comes back from the tray or
    /// the Dock, or only to the front. This takes the place of AppKit's own answer, so it is
    /// needed with the tray switches off too.
    fn reopen(&mut self, cx: &mut Cx<'_, Msg>) {
        if !self.in_tray && cx.window().is_minimized().unwrap_or(false) {
            cx.window().set_minimized(false);
        }
        self.show_from_tray(cx);
    }

    fn show_from_tray(&mut self, cx: &mut Cx<'_, Msg>) {
        self.in_tray = false;
        // macOS: a minimise still on its way to the tray is given up.
        cx.cancel_timer(MINIMISED);
        cx.cancel_timer(LEAVE_DOCK);
        cx.show_window();
        cx.window().focus_window();
        // macOS: the host shows the window after this call, and winit focuses (and activates the
        // application, which a click on the menu bar icon does not) only a window on screen.
        if cfg!(target_os = "macos") {
            cx.proxy().send(Msg::Focus);
        }
        self.sync_tray(cx);
        self.tray_menu();
        cx.request_redraw_all();
    }

    /// Makes the tray icon as the switches and the window ask: there when a switch is on or the
    /// window is in the tray, gone otherwise. A tray that cannot be made is marked unavailable,
    /// and tried again after a wait that grows (`tray_wait`) for as long as one is wanted; the
    /// switches are not touched.
    fn sync_tray(&mut self, cx: &mut Cx<'_, Msg>) {
        // A `--tray` start still waiting for its tray wants one too.
        let want =
            self.prefs.tray_close || self.prefs.tray_min || self.in_tray || self.start_in_tray;
        if !want {
            self.tray = None;
            if self.tray_retry.take().is_some() {
                cx.cancel_timer(TRAY_RETRY);
            }
        } else if self.tray.is_none() && !self.tray_unavailable {
            let proxy = cx.proxy();
            let identity = tray::Identity {
                name: "Sözlük",
                id: "sozluk",
            };
            const SMALL: &[u8] = include_bytes!("../assets/icon-32.rgba");
            let made = mdshared_text::image::Image::new(32, 32, SMALL.to_vec())
                .ok_or_else(|| std::io::Error::other("the icon is damaged"))
                .and_then(|icon| {
                    Tray::new(&identity, &icon, move || {
                        proxy.send(Msg::Tray);
                    })
                });
            match made {
                Ok(mut t) => {
                    let _ = t.set_tooltip("Sözlük");
                    // macOS: the menu bar takes a one-colour glyph, not the red application
                    // icon. If it is refused, the icon of `Tray::new` stays.
                    if cfg!(target_os = "macos") {
                        let sizes: Vec<_> = [18, 36]
                            .into_iter()
                            .filter_map(|side| crate::draw::tray_glyph(&mut self.gfx, side))
                            .collect();
                        let _ = t.set_template_icon(&sizes);
                    }
                    self.tray = Some(t);
                    self.tray_menu();
                    if self.tray_retry.take().is_some() {
                        cx.cancel_timer(TRAY_RETRY);
                    }
                }
                Err(e) => {
                    self.tray_unavailable = true;
                    // A system with no tray at all is not asked again.
                    if e.kind() != std::io::ErrorKind::Unsupported {
                        let wait = tray_wait(self.tray_retry);
                        self.tray_retry = Some(wait);
                        cx.timer_at(TRAY_RETRY, cx.now() + wait);
                    }
                }
            }
        }
        // A tray that cannot be made (at login on Linux the watcher may not be up yet) is only
        // missing until a later try makes it: the switches stay as they were chosen, and close
        // and minimise behave as usual while there is no tray.
    }

    /// The tray's next try is due: one more, unless it is no longer wanted.
    fn retry_tray(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.tray_retry.is_none() || self.tray.is_some() {
            return;
        }
        self.tray_unavailable = false;
        self.sync_tray(cx);
        // Started at sign-in before the desktop's tray was up, and not touched since: the window
        // goes where the entry asked for it now.
        if self.start_in_tray && self.tray.is_some() {
            self.start_in_tray = false;
            self.hide_to_tray(cx);
        }
        cx.request_redraw_all();
    }

    /// The person used the window that a `--tray` start had to leave open: it stays where it is
    /// when the tray comes later.
    fn settle_start(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.start_in_tray {
            self.start_in_tray = false;
            self.sync_tray(cx);
        }
    }

    /// Registers the lookup shortcut when the switch is on and drops it when it is off. A key
    /// another application holds is said once, when the person has just turned it on; the
    /// switch stays as it was chosen. Only `--demo-lookup-key` turns it on in a demo run.
    fn sync_hotkey(&mut self, cx: &mut Cx<'_, Msg>, just_turned_on: bool) {
        if !(self.prefs.lookup_key && crate::hotkey::SUPPORTED) {
            self.hotkey = None;
            return;
        }
        if self.hotkey.is_some() {
            return;
        }
        let proxy = cx.proxy();
        match crate::hotkey::start(move |grab| {
            proxy.send(Msg::LookupKey(grab));
        }) {
            Ok(h) => self.hotkey = Some(h),
            Err(e) => {
                eprintln!("sozluk: lookup shortcut: {e}");
                if just_turned_on {
                    self.toast(
                        cx,
                        tl(
                            "Ctrl+Alt+K başka bir uygulamada kullanılıyor.",
                            "Ctrl+Alt+K is taken by another application.",
                        ),
                    );
                }
            }
        }
    }

    /// The shortcut brought text: the window comes forward with the word (or the text to
    /// check). The shortcut's thread has put the clipboard back already.
    fn looked_up(&mut self, cx: &mut Cx<'_, Msg>, grab: crate::hotkey::Grab) {
        use crate::hotkey::Picked;
        let Some(copied) = grab.text else {
            return self.surface(cx);
        };
        // Neither the copy nor the putting back is new text for "Check what I copy".
        self.last_clip = Some(crate::hotkey::seen(&copied, grab.previous, grab.restored));
        // The launch is made here, not read from arguments: `--check` would turn a `\n` in
        // the text into a line break.
        match crate::hotkey::pick(&copied, |w| self.ix.contains(w)) {
            Picked::Word(w) => self.hand_over(
                cx,
                Launch {
                    word: Some(w),
                    ..Launch::default()
                },
            ),
            Picked::Text(t) => self.hand_over(
                cx,
                Launch {
                    check: Some(t),
                    ..Launch::default()
                },
            ),
            Picked::Nothing => self.surface(cx),
        }
    }

    /// The tray's menu in the interface language: Show or Hide, and Quit.
    fn tray_menu(&mut self) {
        let show = if self.in_tray {
            tl("&Göster", "&Show")
        } else {
            tl("&Gizle", "&Hide")
        };
        if let Some(t) = &mut self.tray {
            let _ = t.set_menu(&[
                Item::new(TRAY_SHOW, show),
                Item::new(TRAY_QUIT, tl("&Çık", "&Quit")).sep(),
            ]);
        }
    }

    /// The keyboard for a window just shown (macOS). winit focuses only a window that is not
    /// minimised, so one still on its way out of the Dock is focused when it has arrived.
    fn focus_shown(&mut self, cx: &mut Cx<'_, Msg>) {
        if cx.window().is_minimized().unwrap_or(false) {
            cx.window().set_minimized(false);
            cx.timer_at(FOCUS, cx.now() + DOCK_MOVE);
        } else {
            cx.window().focus_window();
        }
    }

    /// macOS: the two steps from a minimised window to the tray. A window hidden while it is
    /// minimised, or on its way to or from the Dock, stays in the Dock or comes back on screen.
    /// So it first arrives there, is then taken out again, and only then hidden.
    fn minimise_to_tray_step(&mut self, cx: &mut Cx<'_, Msg>, name: &str) {
        if !self.prefs.tray_min || self.in_tray {
            return;
        }
        let minimized = cx.window().is_minimized().unwrap_or(false);
        if name == MINIMISED && minimized {
            cx.window().set_minimized(false);
            cx.timer_at(LEAVE_DOCK, cx.now() + DOCK_MOVE);
        } else if name == LEAVE_DOCK && !minimized {
            self.hide_to_tray(cx);
        }
    }

    /// What the person did with the tray icon, or what the system did to it.
    fn tray_events(&mut self, cx: &mut Cx<'_, Msg>) {
        // The icon can be lost: Explorer restarted and did not take it back (the toolkit wakes
        // the application for that, with no event). It is dropped, so that the next one is made
        // anew, and a window in the tray, which has no other way back, is shown.
        if self.tray.as_ref().is_some_and(|t| !t.is_shown()) {
            self.tray = None;
            if self.in_tray {
                self.show_from_tray(cx);
            } else {
                self.sync_tray(cx);
                cx.request_redraw_all();
            }
            return;
        }
        let events = self.tray.as_ref().map(Tray::events).unwrap_or_default();
        for e in events {
            match e {
                tray::Event::Clicked | tray::Event::Chosen(TRAY_SHOW) => {
                    if self.in_tray {
                        self.show_from_tray(cx);
                    } else if cx.window().is_minimized().unwrap_or(false) {
                        // Minimised to the taskbar: the click brings it back, not hides it.
                        cx.window().set_minimized(false);
                        self.show_from_tray(cx);
                    } else {
                        self.hide_to_tray(cx);
                    }
                }
                tray::Event::Chosen(TRAY_QUIT) => return self.quit(cx),
                _ => {}
            }
        }
    }

    /// A key on the Settings page (`settings_keys`): true when it was the page's. While a text
    /// field has the keyboard only Tab is, and it leaves the field for the next control.
    fn settings_key(&mut self, cx: &mut Cx<'_, Msg>, name: &KeyName, shift: bool) -> bool {
        use settings_keys::{Act, reveal};
        if let Some(f) = self.focus {
            if *name != KeyName::Tab {
                return false;
            }
            match f {
                Field::Name => self.settings_keys.focus_on(&Hit::NameField),
                _ => self.settings_keys.blur(),
            }
            self.set_focus(None);
        }
        let (mode, backdrop, lang) = (
            self.prefs.mode.index(),
            self.prefs.backdrop.index(),
            self.prefs.lang.index(),
        );
        let choice = |h: &Hit| match h {
            Hit::Theme(_) => Some((mode, Mode::ALL.len())),
            Hit::Backdrop(_) => Some((backdrop, 3)),
            Hit::Lang(_) => Some((lang, crate::lang::Lang::ALL.len())),
            _ => None,
        };
        let Some(act) = self.settings_keys.key(name, shift, choice) else {
            return false;
        };
        match act {
            Act::Moved(stop) => {
                let i = self.tab.index();
                self.scroll[i] = reveal(self.scroll[i], self.page_top, self.view_h, stop.rect);
                if stop.hit == Hit::NameField {
                    self.set_focus(Some(Field::Name));
                }
            }
            Act::Press(h) => self.activate(cx, h),
            Act::Done => {}
        }
        cx.request_redraw_all();
        true
    }

    fn key(&mut self, cx: &mut Cx<'_, Msg>, event: &Event) {
        self.settle_start(cx);
        if let Some(f) = self.menu_field() {
            self.field_key(cx, f, event);
            return;
        }
        let Event::Key(k) = event else {
            if let Some(f) = self.focus {
                self.field_key(cx, f, event);
            }
            return;
        };
        self.cancel_pointers(cx);
        let Some(name) = k.name.clone() else { return };
        let m = k.mods;
        // Shortcuts first.
        match (&name, m.ctrl, m.shift, m.alt) {
            (KeyName::Down, false, false, true)
                if self.prefs.ozel && self.focus == Some(Field::Search) =>
            {
                self.open_scope_menu();
                return;
            }
            (KeyName::Char('k' | 'l'), true, false, false)
            | (KeyName::F(3), false, false, false) => {
                self.set_tab(Tab::Lookup);
                self.focus_search();
                return;
            }
            (KeyName::Char(c @ '1'..='5'), true, false, false) => {
                let i = (*c as usize) - ('1' as usize);
                self.set_tab(Tab::ALL[i]);
                if self.tab == Tab::Check {
                    self.set_focus(Some(Field::Check));
                }
                // Pressed on the tab itself: back to the description.
                if self.tab == Tab::Reverse {
                    self.set_focus(Some(Field::Reverse));
                }
                return;
            }
            (KeyName::Char('m'), true, false, false) => {
                let f = !self.prefs.full;
                self.activate(cx, Hit::Size(f));
                return;
            }
            (KeyName::Char('t'), true, false, false) => {
                let next = self.prefs.mode.next();
                self.set_mode(cx, next);
                return;
            }
            (KeyName::Char('b'), true, false, false) => {
                if HAS_BACKDROP {
                    let next = Backdrop::from_index((self.prefs.backdrop.index() + 1) % 3);
                    self.set_backdrop(cx, next);
                }
                return;
            }
            (KeyName::Char('d'), true, false, false) => {
                self.activate(cx, Hit::PinHead);
                return;
            }
            (KeyName::Char('c'), true, true, false) => {
                self.activate(cx, Hit::CopyHead);
                return;
            }
            (KeyName::Char('v'), true, true, false) => {
                self.set_tab(Tab::Check);
                self.activate(cx, Hit::CheckPaste);
                return;
            }
            (KeyName::Left, false, false, true) => {
                self.go_back();
                return;
            }
            (KeyName::Right, false, false, true) => {
                self.go_forward();
                return;
            }
            (KeyName::Enter, true, false, false) if self.tab == Tab::Check => {
                self.activate(cx, Hit::CheckFixAll);
                return;
            }
            _ => {}
        }
        if self.tab == Tab::Database && !m.ctrl && !m.alt && self.settings_key(cx, &name, m.shift) {
            return;
        }
        if let Some(f) = self.focus {
            if self.field_key(cx, f, event) {
                return;
            }
            if f != Field::Search {
                match (f, name) {
                    (Field::Name, KeyName::Enter) if !m.ctrl && !m.alt => self.save_name(cx),
                    (Field::Name, KeyName::Escape) => self.clear_name_editor(),
                    (Field::Check, KeyName::Escape) => self.set_focus(None),
                    // As in the search: first the text goes, then the window.
                    (Field::Reverse, KeyName::Escape) if !self.reverse_field.is_empty() => {
                        self.reverse_field.clear();
                        self.field_changed(Field::Reverse);
                    }
                    (Field::Reverse, KeyName::Escape) => {
                        self.set_focus(None);
                        self.hide_to_tray(cx);
                    }
                    // The results are under a field of one line.
                    (Field::Reverse, KeyName::PageDown) => self.scroll_by(self.view_h * 0.85),
                    (Field::Reverse, KeyName::PageUp) => self.scroll_by(-self.view_h * 0.85),
                    (Field::Reverse, KeyName::Down) => self.scroll_by(60.0),
                    (Field::Reverse, KeyName::Up) => self.scroll_by(-60.0),
                    (Field::Reverse, KeyName::Enter) if !m.ctrl && !m.alt => {
                        if let Some(f) = self.reverse_results.first() {
                            let w = f.word.clone();
                            self.activate(cx, Hit::Open(w));
                        }
                    }
                    _ => {}
                }
                return;
            }
            match name {
                KeyName::Down if self.showing_results() => {
                    if !self.prefs.ozel || self.other.suggestion_picked {
                        self.sel = (self.sel + 1).min(self.results.len().saturating_sub(1));
                    }
                    self.reveal_suggestion();
                }
                KeyName::Up if self.showing_results() => {
                    self.sel = self.sel.saturating_sub(1);
                    self.reveal_suggestion();
                }
                KeyName::Enter => {
                    if self.prefs.ozel {
                        let selected = self
                            .showing_results()
                            .then(|| self.results.get(self.sel))
                            .flatten()
                            .map(String::as_str);
                        if let Some(w) = self.other.submitted(
                            &self.ix,
                            self.search.text(),
                            selected,
                            self.prefs.ozel_mask,
                        ) {
                            self.set_tab(Tab::Lookup);
                            self.open_word(&w, true);
                        }
                    } else if self.showing_results() {
                        if let Some(w) = self.results.get(self.sel).cloned() {
                            self.open_word(&w, true);
                        }
                    } else if let Some(w) = self.ix.search(self.search.text(), 1).first() {
                        let w = w.to_string();
                        self.open_word(&w, true);
                    }
                }
                KeyName::Escape => {
                    if self.showing_results() {
                        let w = self.current.clone().unwrap_or_default();
                        self.search.set_text(&w);
                        self.results_for = w;
                    } else if !self.search.is_empty() {
                        self.search.clear();
                        self.results.clear();
                    } else {
                        self.set_focus(None);
                        // Nothing left to clear: Escape puts the window away.
                        self.hide_to_tray(cx);
                    }
                }
                KeyName::PageDown => self.scroll_by(self.view_h * 0.85),
                KeyName::PageUp => self.scroll_by(-self.view_h * 0.85),
                _ => {}
            }
            return;
        }
        match name {
            KeyName::PageDown | KeyName::Down => self.scroll_by(if name == KeyName::Down {
                60.0
            } else {
                self.view_h * 0.85
            }),
            KeyName::PageUp | KeyName::Up => self.scroll_by(if name == KeyName::Up {
                -60.0
            } else {
                -self.view_h * 0.85
            }),
            KeyName::Home => self.scroll[self.tab.index()] = 0.0,
            KeyName::Backspace if self.tab == Tab::Lookup => self.go_back(),
            KeyName::Escape => {
                self.hide_to_tray(cx);
            }
            _ => {
                // Type to search: a letter typed with nothing focused starts a search.
                if let Some(t) = k
                    .text
                    .as_deref()
                    .filter(|t| t.chars().all(char::is_alphabetic) && !t.is_empty())
                    && !m.ctrl
                    && !m.alt
                {
                    if self.tab == Tab::Reverse {
                        self.set_focus(Some(Field::Reverse));
                        self.reverse_field.clear();
                        self.reverse_field.insert(t);
                        self.field_changed(Field::Reverse);
                        return;
                    }
                    self.set_tab(Tab::Lookup);
                    self.set_focus(Some(Field::Search));
                    self.search.clear();
                    self.search.insert(t);
                    self.update_results();
                }
            }
        }
    }

    /// The scrollbar is pressed or dragged at `y`: the thumb follows it, held where it was
    /// taken (a press off the thumb takes it by its middle).
    fn scroll_to_pointer(&mut self, y: f32) {
        let (Some((top, h, th)), Some(grab)) = (self.scroll_track, self.scroll_grab) else {
            return;
        };
        let i = self.tab.index();
        let max = (self.content_h - self.view_h).max(0.0);
        let frac = ((y - grab - top) / (h - th).max(1.0)).clamp(0.0, 1.0);
        self.scroll[i] = frac * max;
    }

    pub fn scroll_by(&mut self, dy: f32) {
        let i = self.tab.index();
        let max = (self.content_h - self.view_h).max(0.0);
        self.scroll[i] = (self.scroll[i] + dy).clamp(0.0, max);
    }

    fn reveal_suggestion(&mut self) {
        if self.prefs.ozel {
            self.other.suggestion_picked = true;
            self.other.suggestion_start = self
                .other
                .suggestion_start
                .min(self.sel)
                .max(self.sel.saturating_sub(4));
            self.other.preview_visible(&self.results);
        }
    }
}

/// The window's and the taskbar's icon, from the pixels `tools/make_icon.py` writes.
fn set_icons(cx: &mut Cx<'_, Msg>) {
    use winit::window::Icon;
    const SMALL: &[u8] = include_bytes!("../assets/icon-32.rgba");
    const BIG: &[u8] = include_bytes!("../assets/icon-256.rgba");
    if let Ok(i) = Icon::from_rgba(SMALL.to_vec(), 32, 32) {
        cx.window().set_window_icon(Some(i));
    }
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowExtWindows;
        if let Ok(i) = Icon::from_rgba(BIG.to_vec(), 256, 256) {
            cx.window().set_taskbar_icon(Some(i));
        }
    }
    #[cfg(not(windows))]
    let _ = BIG;
}

/// The work area of the monitor the window is on, logical px (see `place::work_area`); `None`
/// where it is not known, such as on Wayland before the window is shown.
fn work_area(cx: &Cx<'_, Msg>) -> Option<(f32, f32)> {
    let area = mdshared_ui::place::work_area(cx.window())?;
    let scale = cx.scale();
    (scale > 0.0).then(|| (area.w as f32 / scale, area.h as f32 / scale))
}

/// Whether a resize of the Full view is one to keep: the window floats, so its size is the one
/// the person gave it. Not while minimized, maximized, in full screen or tiled (snapped to a
/// screen edge, which winit does not tell apart and the host's shadow does on Linux): the
/// screen's rectangle is not the window's then.
fn size_is_floating(minimized: bool, maximized: bool, fullscreen: bool, tiled: bool) -> bool {
    !(minimized || maximized || fullscreen || tiled)
}

/// The surface size, device px, to request for a content of `want` logical px, given the surface
/// and the content as they are now (`surface` device px, `content` logical px, at `scale`). The
/// difference is the shadow's margin on Linux (zero elsewhere, and while maximized or minimized),
/// which the window keeps around the content.
fn surface_request(
    want: (f32, f32),
    surface: (u32, u32),
    content: (f32, f32),
    scale: f32,
) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let side = |want: f32, surface: u32, content: f32| {
        let content = (content.max(0.0) * scale).round();
        let margins = if content > 0.0 {
            (surface as f32 - content).max(0.0)
        } else {
            0.0
        };
        ((want.max(1.0) * scale).round() + margins) as u32
    };
    (
        side(want.0, surface.0, content.0),
        side(want.1, surface.1, content.1),
    )
}

/// The window events after which a minimise by the system shows in `is_minimized`. macOS sends
/// no resize for one: the window loses the keyboard and, once in the Dock, is reported occluded.
fn may_follow_a_minimise(event: &winit::event::WindowEvent) -> bool {
    use winit::event::WindowEvent as E;
    matches!(event, E::Resized(_))
        || (cfg!(target_os = "macos") && matches!(event, E::Occluded(true) | E::Focused(false)))
}

/// Until when the live endpoint is left alone after an error: 90 s for a rate limit (429).
fn rate_limit_block(error: &str, now: Instant) -> Option<Instant> {
    error.contains("429").then(|| now + Duration::from_secs(90))
}

impl Sozluk {
    /// api.sozluk.gov.tr answered HTTP 429 at `now`: no lookup of either kind (the Güncel Türkçe
    /// Sözlük's or the special dictionaries') asks it again before the wait is over.
    fn block_live(&mut self, now: Instant) {
        let until = rate_limit_block("429", now);
        self.live_blocked_until = until;
        self.other.blocked_until = until;
    }
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn spawn_live(proxy: mdshared_ui::host::Proxy<Msg>) -> Sender<String> {
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        while let Ok(w) = rx.recv() {
            let r = fetch_live(&w);
            if !proxy.send(Msg::Live(w, r)) {
                break;
            }
            // One request at a time, with a pause: never more than about two a second.
            std::thread::sleep(Duration::from_millis(450));
        }
    });
    tx
}

impl App for Sozluk {
    type Message = Msg;

    fn start(&mut self, cx: &mut Cx<'_, Msg>) {
        self.live_tx = Some(spawn_live(cx.proxy()));
        self.other.attach(cx.proxy());
        if self.prefs.ozel {
            self.reload_ozel();
            self.other.resume_at_start(self.current.as_deref());
        }
        let proxy = cx.proxy();
        self.instance.attach(cx.window(), move || {
            proxy.send(Msg::Handover);
        });
        // macOS: a window hidden to the tray comes back when the application is opened again.
        // Elsewhere this does nothing.
        let proxy = cx.proxy();
        mdshared_ui::open_documents::on_reopen(move || {
            proxy.send(Msg::Reopen);
        });
        self.blink = platform::caret_blink_time();
        // The double-click distance is in device px: made for the window's real scale.
        cx.set_dark(self.dark());
        cx.set_backdrop(self.prefs.backdrop, &Colors::of(self.dark()).pal);
        set_icons(cx);
        self.restore_position(cx);
        self.fit_to_screen(cx);
        self.apply_on_top(cx);
        self.ask_live_if_missing();
        if self.prefs.watch_clipboard {
            self.last_clip = platform::clipboard_text();
            cx.timer_at("clipboard", cx.now() + Duration::from_millis(700));
        }
        self.refresh_counts();
        // The offline dictionary: once a day, or now when there is none at all.
        if self.dict_is_due(!self.store.has_crawl()) {
            self.start_dict_auto(cx);
        }
        // An app left open looks again every hour (the day's rule still holds).
        cx.timer_at(DICT_CHECK, cx.now() + DICT_LOOK);
        self.updates_at_launch(cx);
        self.sync_tray(cx);
        self.sync_hotkey(cx, false);
        self.proxy = Some(cx.proxy());
        // A launch that opened the reverse search before there was a proxy for its workers.
        if self.tab == Tab::Reverse {
            self.ensure_reverse();
            self.reverse_query();
        }
        if !crate::prefs::DEMO.load(std::sync::atomic::Ordering::Relaxed) {
            self.autostart_sys = crate::autostart::Real::new();
            self.autostart_proxy = Some(cx.proxy());
        }
        self.refresh_autostart();
        // Started at sign-in: straight to the tray, before the first frame (the host does not
        // show a window hidden here). Without a tray, or where the window cannot be hidden
        // (Wayland), it opens as usual, so it is never out of reach.
        // Where the tray is not up yet it is tried again (`retry_tray`), and the window goes to
        // it when it comes, unless the person has used the window by then.
        if self.start_in_tray {
            self.hide_to_tray(cx);
            if self.tray.is_some() {
                self.start_in_tray = false;
            }
        }
        if self.demo_switch {
            cx.timer_at("demo-switch", cx.now() + Duration::from_millis(1500));
        }
        if self.demo_shot.is_some() {
            cx.timer_at("demo-action", cx.now() + Duration::from_millis(450));
            cx.timer_at("demo-shot", cx.now() + Duration::from_millis(1050));
        }
    }

    fn timer_fired(&mut self, cx: &mut Cx<'_, Msg>, name: &str) {
        if name == FIELD_SCROLL {
            let (now, scale) = (cx.now(), cx.scale());
            for f in Field::ALL {
                let area = self.field_area(f, scale);
                let (field, input, gfx) = self.field_io(f);
                if input.tick(field, gfx, area, now).redraw() {
                    cx.request_redraw_all();
                }
            }
            self.arm_field_scroll(cx);
        }
        if name == DICT_CHECK {
            if self.dict_is_due(false) {
                self.start_dict_auto(cx);
            }
            self.update_if_due(cx);
            cx.timer_at(DICT_CHECK, cx.now() + DICT_LOOK);
        }
        if name == MINIMISED || name == LEAVE_DOCK {
            self.minimise_to_tray_step(cx, name);
        }
        if name == FOCUS {
            cx.window().focus_window();
        }
        if name == TRAY_RETRY {
            self.retry_tray(cx);
        }
        if name == "clipboard" {
            self.poll_clipboard(cx);
        }
        if name == crate::draw::FULL_SCREEN_LOOK {
            // Still in full screen: look again later. Left: the title row is drawn again, for
            // the system's buttons that came back over it.
            if cx.window().fullscreen().is_some() {
                cx.timer_at(
                    crate::draw::FULL_SCREEN_LOOK,
                    cx.now() + crate::draw::FULL_SCREEN_EVERY,
                );
            } else {
                cx.request_redraw_all();
            }
        }
        if name == RAISE {
            // Windows lets this through for the launch the person started; Wayland does not let
            // a window take the keyboard at all, so it also asks for attention there.
            cx.window().focus_window();
            #[cfg(not(windows))]
            cx.window()
                .request_user_attention(Some(winit::window::UserAttentionType::Informational));
        }
        if name == "demo-switch" {
            let next = if self.dark() { Mode::Light } else { Mode::Dark };
            self.set_mode(cx, next);
            cx.request_redraw_all();
        }
        // `--demo-action settings-tab-N`: Tab pressed N times on the Settings page, for a
        // screenshot of the focus ring.
        if name == "demo-action"
            && let Some(n) = self
                .demo_action
                .as_deref()
                .and_then(|a| a.strip_prefix("settings-tab-"))
                .and_then(|n| n.parse::<usize>().ok())
        {
            self.set_tab(Tab::Database);
            for _ in 0..n {
                self.settings_key(cx, &KeyName::Tab, false);
            }
        }
        if name == "demo-action" && self.prefs.ozel {
            match self.demo_action.as_deref() {
                Some(action)
                    if action
                        .strip_prefix("open-")
                        .and_then(Dict::from_id)
                        .is_some() =>
                {
                    // Leaves that row open, then scrolls to it once a frame has placed it.
                    let d = Dict::from_id(&action["open-".len()..]).unwrap_or(Dict::Ads);
                    if self.other.rows.iter().any(|r| r.dict == d && !r.open) {
                        self.activate(cx, Hit::OzelRow(d));
                    }
                    self.demo_scroll = Some(d);
                    cx.timer_at("demo-scroll", cx.now() + Duration::from_millis(250));
                }
                Some("other-only") => {
                    if let Some(dict) = self
                        .other
                        .rows
                        .iter()
                        .find(|r| r.count() > 0)
                        .map(|r| r.dict)
                    {
                        self.activate(cx, Hit::OzelRow(dict));
                    }
                }
                Some("live-fail") => {
                    self.prefs.live = true;
                    self.live_error = Some(
                        "https://api.sozluk.gov.tr/gts-yeni?ara=x: Connection Failed: Connect error: A connection attempt failed because the connected party did not properly respond (os error 10060)".into(),
                    );
                }
                Some("scope-menu") => self.activate(cx, Hit::ScopeMenu),
                Some("scope-ads") => self.choose_scope(Scope::One(Dict::Ads)),
                Some("scope-typing") => {
                    self.search.set_text("kaleme");
                    self.search
                        .key(mdshared_ui::textfield::EditKey::End, false, false);
                    self.choose_scope(Scope::One(Dict::Ads));
                }
                Some("scope-public-typing") => {
                    self.search.set_text("kalem bal");
                    self.search
                        .key(mdshared_ui::textfield::EditKey::End, false, false);
                    self.choose_scope(Scope::Other);
                }
                Some("scope-other") => self.choose_scope(Scope::Other),
                Some("scope-gts") => self.choose_scope(Scope::Gts),
                Some(action) => {
                    if let Some(d) = action.strip_prefix("scope:").and_then(Dict::from_id) {
                        // A dictionary switched off shows too (a demo run never saves the mask).
                        self.prefs.ozel_mask |= d.bit();
                        self.other
                            .refresh_local(self.current.as_deref(), self.prefs.ozel_mask);
                        self.choose_scope(Scope::One(d));
                    }
                }
                _ => {}
            }
            cx.request_redraw_all();
        }
        if name == "demo-scroll"
            && let Some(d) = self.demo_scroll.take()
            && let Some(y) = self.rows_y.iter().find_map(|&(r, y)| (r == d).then_some(y))
        {
            self.scroll[Tab::Lookup.index()] = (y - 150.0).max(0.0);
            cx.request_redraw_all();
        }
        if name == "demo-action" && self.demo_action.as_deref() == Some("model-card") {
            self.activate(cx, Hit::ModelCard);
        }
        if name == "demo-shot" && self.meaning.waiting() {
            // The picture is of the model's answer.
            cx.timer_at("demo-shot", cx.now() + Duration::from_millis(200));
        } else if name == "demo-shot" && self.demo_shot.is_some() {
            self.take_demo_shot = true;
            cx.request_redraw_all();
        }
    }

    fn message(&mut self, cx: &mut Cx<'_, Msg>, m: Msg) {
        let (w, r) = match m {
            Msg::Live(w, r) => (w, r),
            Msg::Dict(e) => return self.dict_event(cx, e),
            Msg::OzelDownload(e) => return self.ozel_event(cx, e),
            Msg::OzelIndex(id, index) => {
                if self.other.accept_index(id, index) && self.showing_results() {
                    self.rebuild_results();
                    cx.request_redraw_all();
                }
                let deleted = self.finish_ozel_delete();
                if self.finish_ozel_install() || deleted {
                    cx.request_redraw_all();
                }
                return;
            }
            Msg::OzelLive(id, w, d, answer) => {
                // The special dictionaries ask the same host: its limit holds for every lookup.
                if answer == Err(ozel::LiveError::Blocked) {
                    self.block_live(Instant::now());
                }
                self.other.answer(id, &w, d, answer);
                cx.request_redraw_all();
                return;
            }
            Msg::OzelAudioFailed => {
                self.toast(cx, tl("Ses çalınamadı", "Could not play audio"));
                cx.request_redraw_all();
                return;
            }
            Msg::Update(e) => return self.update_event(cx, e),
            Msg::Tray => return self.tray_events(cx),
            Msg::Handover => {
                for args in self.instance.take(cx.window()) {
                    self.handed_over(cx, &args);
                }
                return;
            }
            Msg::LookupKey(grab) => return self.looked_up(cx, grab),
            Msg::Reopen => return self.reopen(cx),
            Msg::Focus => return self.focus_shown(cx),
            Msg::Autostart(asked, done) => return self.autostart_done(cx, asked, done),
            Msg::ReverseBuilt(built) => return self.reverse_built(cx, built),
            Msg::Meaning(id, said) => return self.meaning_said(cx, id, said),
            Msg::Model(e) => return self.model_event(cx, e),
        };
        self.live_pending.remove(&w);
        match r {
            Ok(json) => {
                self.store.remember(&w, json.as_deref());
                if self.other.shown_in.gts() && self.current.as_deref() == Some(w.as_str()) {
                    self.lookup = self.store.lookup(&w);
                    self.sync_gts_none();
                    self.refresh_notes();
                    self.page_epoch += 1;
                }
            }
            Err(e) => {
                if rate_limit_block(&e, Instant::now()).is_some() {
                    self.block_live(Instant::now());
                }
                if self.current.as_deref() == Some(w.as_str()) {
                    self.live_error = Some(e);
                }
            }
        }
        cx.request_redraw_all();
    }

    fn event(&mut self, cx: &mut Cx<'_, Msg>, event: Event) {
        match event {
            Event::PointerMove { x, y } => {
                self.pointer = (x, y);
                if let Some(menu) = &mut self.other.menu {
                    if menu.route_pointer(x, y).changed {
                        cx.request_redraw_all();
                    }
                    cx.set_cursor(mdshared_ui::cursor::Cursor::Default);
                    return;
                }
                if let Some(f) = self.menu_field() {
                    let (now, area) = (cx.now(), self.field_area(f, cx.scale()));
                    let (field, input, gfx) = self.field_io(f);
                    if input.pointer_move(field, gfx, area, (x, y), now).redraw() {
                        cx.request_redraw_all();
                    }
                    cx.set_cursor(mdshared_ui::cursor::Cursor::Default);
                    return;
                }
                if self.scroll_grab.is_some() {
                    self.scroll_to_pointer(y);
                    cx.request_redraw_all();
                    return;
                }
                // A held drag extends the selection, inside the field or past its ends.
                self.move_field_pointers(cx, x, y);
                self.arm_field_scroll(cx);
                let h = self.hit_at(x, y);
                if h != self.hover {
                    self.hover = h;
                    cx.request_redraw_all();
                }
                let text = self.hover.as_ref().and_then(Field::from_hit).is_some();
                cx.set_cursor(if text {
                    mdshared_ui::cursor::Cursor::Text
                } else if matches!(
                    self.hover,
                    None | Some(Hit::Title | Hit::Content | Hit::Scrollbar)
                ) {
                    mdshared_ui::cursor::Cursor::Default
                } else {
                    mdshared_ui::cursor::Cursor::Hand
                });
            }
            Event::PointerLeave => {
                self.hover = None;
                if let Some(menu) = &mut self.other.menu {
                    let _ = menu.route_pointer(-1.0, -1.0);
                }
                cx.request_redraw_all();
            }
            Event::Press {
                x,
                y,
                button: Button::Left,
                ..
            } if self.other.menu.is_some() => {
                if let Some(menu) = &mut self.other.menu {
                    match menu.click(x, y) {
                        Outcome::Chosen(scope) => self.choose_scope(scope),
                        Outcome::Close | Outcome::Outside => self.other.menu = None,
                        _ => {}
                    }
                }
                cx.request_redraw_all();
            }
            Event::Press {
                button: Button::Right,
                ..
            } if self.other.menu.is_some() => {
                self.other.menu = None;
                cx.request_redraw_all();
            }
            Event::Press {
                x,
                y,
                button: Button::Left,
                ..
            } if self.menu_field().is_some() => {
                if let Some(f) = self.menu_field() {
                    let (mods, now, area) = (cx.mods(), cx.now(), self.field_area(f, cx.scale()));
                    let (field, input, gfx) = self.field_io(f);
                    let outcome = input.press(field, gfx, area, (x, y), mods, now);
                    self.field_outcome(cx, f, outcome);
                }
                cx.request_redraw_all();
            }
            Event::Press {
                x,
                y,
                button: Button::Right,
                ..
            } => {
                self.pressed = None;
                self.cancel_pointers(cx);
                if let Some(f) = self.hit_at(x, y).as_ref().and_then(Field::from_hit) {
                    self.set_focus(Some(f));
                    let (now, area) = (cx.now(), self.field_area(f, cx.scale()));
                    let (field, input, gfx) = self.field_io(f);
                    input.set_labels(edit_labels());
                    let _ = input.secondary_press(field, gfx, area, (x, y), now);
                    self.hover = None;
                }
                cx.set_cursor(mdshared_ui::cursor::Cursor::Default);
                cx.request_redraw_all();
            }
            Event::Press {
                x,
                y,
                button: Button::Left,
                clicks,
            } => {
                self.settle_start(cx);
                let h = self.hit_at(x, y);
                let field = h.as_ref().and_then(Field::from_hit);
                if self.tab == Tab::Database {
                    self.settings_keys.pressed(h.as_ref());
                }
                // Only the pressed field keeps its run of clicks, for double and triple click.
                for f in Field::ALL {
                    if Some(f) != field {
                        let _ = self.field_inputs[f as usize].other_press((x, y));
                    }
                }
                if let Some(f) = field {
                    self.set_focus(Some(f));
                    let (mods, now, area) = (cx.mods(), cx.now(), self.field_area(f, cx.scale()));
                    let (text, input, gfx) = self.field_io(f);
                    let _ = input.press(text, gfx, area, (x, y), mods, now);
                } else {
                    match h {
                        Some(Hit::Title) => {
                            if clicks == 2 && self.prefs.full {
                                cx.title_double_click();
                            } else {
                                cx.drag_window();
                            }
                        }
                        Some(Hit::Content) => self.set_focus(None),
                        Some(Hit::Scrollbar) => {
                            if let Some((top, h, th)) = self.scroll_track {
                                let max = (self.content_h - self.view_h).max(1.0);
                                let ty = top + (h - th) * (self.scroll[self.tab.index()] / max);
                                let on_thumb = y >= ty && y <= ty + th;
                                self.scroll_grab = Some(if on_thumb { y - ty } else { th / 2.0 });
                                self.scroll_to_pointer(y);
                            }
                        }
                        Some(h) => self.pressed = Some(h),
                        None => {}
                    }
                }
                self.arm_field_scroll(cx);
                cx.request_redraw_all();
            }
            Event::Press {
                button: Button::Back,
                ..
            } => {
                self.go_back();
                cx.request_redraw_all();
            }
            Event::Press {
                button: Button::Forward,
                ..
            } => {
                self.go_forward();
                cx.request_redraw_all();
            }
            Event::Release {
                x,
                y,
                button: Button::Left,
            } => {
                if self.scroll_grab.take().is_some() {
                    cx.request_redraw_all();
                }
                // A release where no move came still selects up to it.
                let (now, scale) = (cx.now(), cx.scale());
                for f in Field::ALL {
                    let area = self.field_area(f, scale);
                    let (field, input, gfx) = self.field_io(f);
                    if input.release(field, gfx, area, (x, y), now).redraw() {
                        cx.request_redraw_all();
                    }
                }
                self.arm_field_scroll(cx);
                if let Some(p) = self.pressed.take() {
                    if self.hit_at(x, y).as_ref() == Some(&p) {
                        self.activate(cx, p);
                    }
                    cx.request_redraw_all();
                }
            }
            Event::Wheel { dy, .. } => {
                if let Some(menu) = &mut self.other.menu {
                    let (x, y) = self.pointer;
                    if menu.route_wheel(x, y, -dy).changed {
                        cx.request_redraw_all();
                    }
                    return;
                }
                if let Some(f) = self.menu_field() {
                    let at = self.pointer;
                    if self.field_inputs[f as usize].wheel(at, -dy).redraw() {
                        cx.request_redraw_all();
                    }
                    return;
                }
                if self.prefs.ozel
                    && self.showing_results()
                    && self
                        .hit_at(self.pointer.0, self.pointer.1)
                        .is_some_and(|h| matches!(h, Hit::Result(_) | Hit::Suggestions))
                {
                    let start = &mut self.other.suggestion_start;
                    *start = if dy < 0.0 {
                        (*start + 1).min(self.results.len().saturating_sub(5))
                    } else {
                        start.saturating_sub(1)
                    };
                    self.other.preview_visible(&self.results);
                    cx.request_redraw_all();
                    return;
                }
                self.scroll_by(-dy);
                cx.request_redraw_all();
            }
            Event::Key(k) if self.other.menu.is_some() => {
                if let Some(menu) = &mut self.other.menu {
                    match k.name {
                        Some(KeyName::Down) if !k.mods.alt => menu.step(true),
                        Some(KeyName::Up) => menu.step(false),
                        Some(KeyName::Enter) => {
                            if let Some(scope) = menu.chosen() {
                                self.choose_scope(scope);
                            }
                        }
                        Some(KeyName::Escape | KeyName::Down) => self.other.menu = None,
                        _ => {}
                    }
                }
                cx.request_redraw_all();
            }
            Event::Key(_) | Event::MenuKey { .. } if self.other.menu.is_none() => {
                self.key(cx, &event);
                cx.request_redraw_all();
            }
            Event::Text(t) => {
                if self.other.menu.is_none()
                    && self.menu_field().is_none()
                    && let Some(f) = self.focus
                    && self.field_mut(f).insert(&t)
                {
                    self.field_changed(f);
                }
                cx.request_redraw_all();
            }
            Event::Preedit(preedit) => {
                if self.other.menu.is_none()
                    && self.menu_field().is_none()
                    && let Some(f) = self.focus
                    && self.field_mut(f).set_preedit(preedit)
                {
                    cx.request_redraw_all();
                }
            }
            Event::Wake(now) => {
                let _ = now;
                cx.request_redraw_all();
            }
            Event::Theme { dark } => {
                self.system_dark = dark;
                cx.set_dark(self.dark());
                cx.request_redraw_all();
            }
            Event::Focus(on) => {
                // The attention asked for by a second launch has been given (X11 keeps the
                // urgency mark otherwise).
                #[cfg(not(windows))]
                if on {
                    cx.window().request_user_attention(None);
                }
                self.cancel_pointers(cx);
                self.other.menu = None;
                // A button held when the window lost the mouse does not act on a later release.
                self.pressed = None;
                if !on && let Some(f) = self.focus {
                    self.field_mut(f).set_preedit(None);
                }
                // Back from another window with the open word in the box: typing replaces it.
                if on && self.focus == Some(Field::Search) && !self.showing_results() {
                    self.search.select_all();
                }
                cx.request_redraw_all();
            }
            Event::PressLost { .. } => {
                self.scroll_grab = None;
                self.cancel_pointers(cx);
                self.pressed = None;
            }
            Event::Scale(_) => {
                // Each input makes its pointer again for the new scale; a drag ends here.
                self.cancel_pointers(cx);
                cx.request_redraw_all();
            }
            Event::Resize { w, h } => {
                // The Full view's size is kept as the content's (logical px), so the shadow's
                // margin is not added again at every start. Only from a floating window
                // (`size_is_floating`). winit says full screen from before the way in until
                // after the way out, so the resizes in between are left too.
                let win = cx.window();
                let floating = size_is_floating(
                    win.is_minimized().unwrap_or(false),
                    win.is_maximized(),
                    win.fullscreen().is_some(),
                    cx.tiled(),
                );
                if floating && self.prefs.full && w > 0.0 && h > 0.0 {
                    self.prefs.full_size = Some((w.round(), h.round()));
                }
                cx.request_redraw_all();
            }
            Event::CloseRequested => self.close(cx),
            _ => {}
        }
    }

    fn raw(&mut self, cx: &mut Cx<'_, Msg>, event: &winit::event::WindowEvent) {
        // The position (both views) is kept here, the Full view's size in `event`; saved on
        // close. Not while minimized (Windows parks the window at -32000), maximized or in full
        // screen (macOS's green button): the screen's rectangle is not the window's.
        let w = cx.window();
        let minimized = w.is_minimized().unwrap_or(false);
        let parked = minimized || w.is_maximized() || w.fullscreen().is_some();
        // The system's own minimise, with the tray asked for: to the tray instead.
        if self.prefs.tray_min
            && !self.tray_unavailable
            && !self.in_tray
            && minimized
            && may_follow_a_minimise(event)
        {
            if cfg!(target_os = "macos") {
                cx.timer_at(MINIMISED, cx.now() + DOCK_MOVE);
            } else {
                self.hide_to_tray(cx);
            }
            return;
        }
        // Minimised to the taskbar. (Windows says so with a `Resized`.)
        if minimized && matches!(event, winit::event::WindowEvent::Resized(_)) {
            self.release_memory();
        }
        if let winit::event::WindowEvent::Moved(p) = event
            && !parked
            && p.x > -30000
            && p.y > -30000
        {
            self.prefs.pos = Some((p.x, p.y));
        }
        // A subtitle or text file dropped on the window is checked. Not a film dropped by
        // mistake: it would be read whole on this thread.
        if let winit::event::WindowEvent::DroppedFile(path) = event {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_DROPPED) {
                self.toast(
                    cx,
                    &tf!(
                        "Denetlenmedi, metin dosyası değil: {name}",
                        "Not checked, not a text file: {name}"
                    ),
                );
                cx.request_redraw_all();
                return;
            }
            let Ok(bytes) = std::fs::read(path) else {
                return;
            };
            let text = crate::turkish::decode_text(&bytes);
            let text = crate::draw::subtitle_text(&text);
            self.set_tab(Tab::Check);
            self.check_field.set_text(text.lines().next().unwrap_or(""));
            self.set_check_text(&text);
            self.toast(cx, &tf!("Denetleniyor: {name}", "Checking {name}"));
            cx.request_redraw_all();
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, Msg>, p: &mut mdshared_ui::gfx::Painter, _damage: Rect) {
        // Back on screen, with a question the model was stopped at.
        self.reverse_resume();
        crate::draw::frame(self, cx, p);
        if std::mem::take(&mut self.take_demo_shot)
            && let Some(path) = &self.demo_shot
        {
            if let Err(error) = p.bmp.write_png(path) {
                eprintln!("sozluk: could not capture demo frame: {error}");
            }
            self.quit(cx);
        }
    }
}

/// The wait before the next try at a tray, after `last` (none before the first): two seconds,
/// doubled each time, a minute at most. At sign-in the desktop's tray comes up a little after
/// the programs it starts; a desktop that never has one is asked once a minute, which costs a
/// failed call on the session bus.
fn tray_wait(last: Option<Duration>) -> Duration {
    last.map_or(Duration::from_secs(2), |d| {
        (d * 2).min(Duration::from_secs(60))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_macos_looks_for_a_minimise_beyond_a_resize() {
        use winit::event::WindowEvent as E;
        let size = winit::dpi::PhysicalSize::new(1, 1);
        assert!(may_follow_a_minimise(&E::Resized(size)));
        for event in [E::Occluded(true), E::Focused(false)] {
            assert_eq!(may_follow_a_minimise(&event), cfg!(target_os = "macos"));
        }
        for event in [E::Occluded(false), E::Focused(true)] {
            assert!(!may_follow_a_minimise(&event));
        }
    }

    #[test]
    fn only_a_floating_windows_size_is_kept() {
        assert!(size_is_floating(false, false, false, false));
        // Minimized, maximized, full screen or tiled: the size is the screen's.
        assert!(!size_is_floating(true, false, false, false));
        assert!(!size_is_floating(false, true, false, false));
        assert!(!size_is_floating(false, false, true, false));
        assert!(!size_is_floating(false, false, false, true));
    }

    #[test]
    fn a_size_is_asked_for_with_the_margin_the_window_keeps_around_its_content() {
        // No margin (Windows, macOS, KWin's shadow, maximized): the content's size.
        assert_eq!(
            surface_request((1120.0, 740.0), (420, 660), (420.0, 660.0), 1.0),
            (1120, 740)
        );
        // Linux's client shadow: 36 logical px a side, so 72 more each way, at both scales.
        assert_eq!(
            surface_request((1120.0, 740.0), (492, 732), (420.0, 660.0), 1.0),
            (1192, 812)
        );
        assert_eq!(
            surface_request((420.0, 660.0), (1192, 812), (1120.0, 740.0), 1.0),
            (492, 732)
        );
        assert_eq!(
            surface_request((420.0, 660.0), (984, 1464), (420.0, 660.0), 2.0),
            (984, 1464)
        );
        assert_eq!(
            surface_request((420.0, 660.0), (738, 1098), (420.0, 660.0), 1.5),
            (738, 1098)
        );
        assert_eq!(
            surface_request((1120.0, 740.0), (738, 1098), (420.0, 660.0), 1.5),
            (1788, 1218)
        );
    }

    #[test]
    fn a_window_with_no_area_or_a_nonsense_scale_asks_for_the_plain_size() {
        // Minimized: no content to measure the margin by.
        assert_eq!(
            surface_request((1120.0, 740.0), (0, 0), (0.0, 0.0), 1.0),
            (1120, 740)
        );
        assert_eq!(
            surface_request((1120.0, 740.0), (0, 0), (420.0, 660.0), 1.0),
            (1120, 740)
        );
        assert_eq!(
            surface_request((420.0, 660.0), (420, 660), (420.0, 660.0), f32::NAN),
            (420, 660)
        );
        assert_eq!(
            surface_request((f32::NAN, -5.0), (420, 660), (420.0, 660.0), 0.0),
            (1, 1)
        );
    }

    #[test]
    fn the_box_at_the_top_keeps_the_keyboard_from_tab_to_tab() {
        // On "Anlamdan" it is the description's, whatever had the keyboard before.
        for had in [None, Some(Field::Search), Some(Field::Check)] {
            assert_eq!(focus_on(Tab::Reverse, had), Some(Field::Reverse));
        }
        // Elsewhere it is the search's.
        for had in [Field::Search, Field::Reverse] {
            assert_eq!(focus_on(Tab::Lookup, Some(had)), Some(Field::Search));
        }
        assert_eq!(focus_on(Tab::Pinned, Some(Field::Check)), None);
        assert_eq!(focus_on(Tab::Database, None), None);
    }

    #[test]
    fn a_description_typed_in_the_search_goes_along_once() {
        assert!(is_description("açık yerde duyulan korku", true, ""));
        // A word being typed, and a word or phrase that is open, stay.
        assert!(!is_description("kork ", true, ""));
        assert!(!is_description("alan korkusu", false, ""));
        // It went before: what it was changed to since is kept.
        assert!(!is_description("açık yer", true, "açık yer"));
    }

    #[test]
    fn the_dictionary_is_checked_once_a_day() {
        let day = 86_400;
        let now = 10 * day;
        // A day since the last check: due. Less than that: not.
        assert!(dict_due(now, now - day, 0, true, false, false, false));
        assert!(!dict_due(now, now - day + 1, 0, true, false, false, false));
        // Never checked.
        assert!(dict_due(now, 0, 0, true, false, false, false));
        // A clock that went back is not a day.
        assert!(!dict_due(now, now + 5, 0, true, false, false, false));
    }

    #[test]
    fn a_window_left_open_looks_for_an_update_once_a_day() {
        let day = 86_400;
        let now = 10 * day;
        assert!(update_due(true, true, now - day, now));
        assert!(!update_due(true, true, now - day + 1, now));
        // Never looked (the launch did not, its switch was off then): due.
        assert!(update_due(true, true, 0, now));
        // The switch off, or no settings file: never.
        assert!(!update_due(false, true, 0, now));
        assert!(!update_due(true, false, 0, now));
        // A clock that went back is not a day.
        assert!(!update_due(true, true, now + 5, now));
    }

    #[test]
    fn a_failed_check_is_not_repeated_every_hour() {
        let (hour, day) = (3600, 86_400);
        let now = 10 * day;
        let due =
            |checked, tried, missing| dict_due(now, checked, tried, true, false, false, missing);
        // Tried an hour ago and no check came of it: wait for six hours.
        assert!(!due(now - 2 * day, now - hour, false));
        assert!(!due(now - 2 * day, now - 6 * hour + 1, false));
        assert!(due(now - 2 * day, now - 6 * hour, false));
        // A try that ended in a check is no failure: only the day counts.
        assert!(due(now - day, now - day - 5, false));
        assert!(due(now - day, now - day, false));
        // No dictionary at all: the start asks anyway.
        assert!(due(0, now - hour, true));
        // Not asked by anyone yet: as before.
        assert!(due(now - 2 * day, 0, false));
    }

    #[test]
    fn the_dictionary_check_waits_for_its_switch_demo_and_a_running_check() {
        let now = 10 * 86_400;
        assert!(!dict_due(now, 0, 0, false, false, false, false));
        assert!(!dict_due(now, 0, 0, true, true, false, false));
        assert!(!dict_due(now, 0, 0, true, false, true, false));
        // No dictionary at all: now, even though it was checked an hour ago, but not while one
        // is running, or in demo, or with the switch off.
        assert!(dict_due(now, now - 3600, 0, true, false, false, true));
        assert!(!dict_due(now, now - 3600, 0, true, false, true, true));
        assert!(!dict_due(now, now - 3600, 0, true, true, false, true));
        assert!(!dict_due(now, now - 3600, 0, false, false, false, true));
    }

    #[test]
    fn a_429_blocks_the_live_endpoint_for_ninety_seconds_and_other_errors_do_not() {
        let now = Instant::now();
        assert_eq!(
            rate_limit_block("HTTP 429", now),
            Some(now + Duration::from_secs(90))
        );
        assert_eq!(rate_limit_block("HTTP 404", now), None);
        assert_eq!(rate_limit_block("timed out", now), None);
    }

    #[test]
    fn a_tray_that_could_not_be_made_is_tried_again_ever_more_slowly() {
        let mut waits = Vec::new();
        let mut last = None;
        for _ in 0..8 {
            last = Some(tray_wait(last));
            waits.push(last.unwrap().as_secs());
        }
        assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60, 60]);
    }
}
