//! The "Anlamdan" tab's state and workers: the index is built from the offline dictionary on a
//! worker the first time the tab is used (and again when the dictionary changes); a downloaded
//! model ([`reverse::files`]) runs on a thread of its own ([`Brain`]) and answers in place of the
//! index's words once it is ready.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::reverse::files::{self, Installed};
use crate::reverse::worker::{Brain, Said};
use crate::reverse::{self, Engine};

/// What the index is doing besides answering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReverseState {
    Idle,
    /// No offline dictionary to build from.
    NoDictionary,
    /// The index is being built (a stale one still answers meanwhile).
    Building,
    Failed(String),
}

/// The model behind the search by meaning, and its download.
#[derive(Default)]
pub struct Meaning {
    pub installed: Option<Installed>,
    /// The running model, from the first look at the tab until it has been idle for a while.
    brain: Option<Brain>,
    /// The number of the last model started: what an older one still says is dropped.
    started: u64,
    /// The running model answers searches.
    pub ready: bool,
    /// The last question asked, and the last one answered.
    asked: u64,
    answered: u64,
    /// Why the model does not run. It is not started again before it is downloaded again (or the
    /// next start of Sözlük): words are searched meanwhile.
    pub failed: Option<String>,
    /// The download: which size, what it last said, and the flag that stops it while it runs.
    pub download: Option<(usize, files::Event)>,
    wanted: Option<Arc<AtomicBool>>,
}

impl Meaning {
    /// A download is running.
    pub fn busy(&self) -> bool {
        self.wanted.is_some()
    }

    /// The running download was told to stop.
    pub fn stopping(&self) -> bool {
        self.wanted
            .as_ref()
            .is_some_and(|w| !w.load(Ordering::Relaxed))
    }

    /// A question is with the model.
    pub fn waiting(&self) -> bool {
        self.brain.is_some() && self.asked != self.answered
    }

    /// Ends the running model, if there is one.
    fn stop(&mut self) {
        self.brain = None;
        self.ready = false;
    }
}

/// How many words a search shows.
pub const REVERSE_LIMIT: usize = 30;

impl Sozluk {
    fn reverse_path(&self, suffix: &str) -> Option<PathBuf> {
        Some(
            self.data_dir
                .as_ref()?
                .join(format!("{}{suffix}", reverse::FILE)),
        )
    }

    /// Opens the index, builds it when it is missing or older than the dictionary, and starts
    /// the model when one is downloaded. Does nothing while the index is being built.
    pub fn ensure_reverse(&mut self) {
        if self.reverse_state == ReverseState::Building {
            return;
        }
        let (Some(path), Some(new)) = (self.reverse_path(""), self.reverse_path(".new")) else {
            return;
        };
        let Some(gtsy) = self.store.crawl_file().cloned() else {
            self.reverse_state = ReverseState::NoDictionary;
            return;
        };
        if self.reverse.is_none() {
            self.reverse = Engine::open(&path);
        }
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        let current = reverse::source_key(&gtsy);
        if self.reverse.is_none()
            || current.is_some_and(|k| self.reverse.as_ref().is_some_and(|e| e.source != k))
        {
            self.reverse_state = ReverseState::Building;
            std::thread::spawn(move || {
                proxy.send(Msg::ReverseBuilt(reverse::build(&gtsy, &new)));
            });
            return;
        }
        self.reverse_state = ReverseState::Idle;
        let m = &mut self.meaning;
        if let Some(with) = &m.installed
            && m.brain.is_none()
            && m.failed.is_none()
        {
            m.started += 1;
            m.ready = false;
            let id = m.started;
            m.brain = Some(Brain::start(path, with.clone(), move |said| {
                proxy.send(Msg::Meaning(id, said));
            }));
        }
    }

    /// The new index is built: put it in place of the old (closed first: Windows does not
    /// rename a file SQLite has open) and search again.
    pub fn reverse_built(&mut self, cx: &mut Cx<'_, Msg>, built: Result<usize, String>) {
        let (Some(path), Some(new)) = (self.reverse_path(""), self.reverse_path(".new")) else {
            return;
        };
        let placed = built.and_then(|_| {
            self.reverse = None;
            // Its numbers are the old index's.
            self.meaning.stop();
            std::fs::rename(&new, &path).map_err(|e| e.to_string())
        });
        match placed {
            Ok(()) => {
                self.reverse_state = ReverseState::Idle;
                self.ensure_reverse();
            }
            Err(e) => {
                let _ = std::fs::remove_file(&new);
                self.reverse_state = ReverseState::Failed(e);
            }
        }
        self.reverse_query();
        cx.request_redraw_all();
    }

    /// What the running model said.
    pub fn meaning_said(&mut self, cx: &mut Cx<'_, Msg>, id: u64, said: Said) {
        let m = &mut self.meaning;
        if id != m.started || m.brain.is_none() {
            return;
        }
        match said {
            // The question asked while it loaded is answered next; the second time, every meaning
            // has its vector and the same question can have better answers.
            Said::Ready => {
                let again = std::mem::replace(&mut m.ready, true);
                if again && self.tab == Tab::Reverse {
                    self.reverse_query();
                }
            }
            Said::Found(asked, ids) => {
                if asked != m.asked {
                    return;
                }
                m.answered = asked;
                if let Some(e) = &self.reverse {
                    self.reverse_results = e.found(&ids);
                }
            }
            Said::Idle => m.stop(),
            Said::Failed(why) => {
                m.stop();
                m.failed = Some(why);
                self.reverse_query();
            }
        }
        cx.request_redraw_all();
    }

    /// Searches for the description in the field: by meaning when a model is there (the words'
    /// results stand until it has loaded), else by words.
    pub fn reverse_query(&mut self) {
        let q = self.reverse_field.text().trim().to_string();
        // An answer still on its way is to an older question.
        self.meaning.asked += 1;
        if q.is_empty() {
            self.meaning.answered = self.meaning.asked;
            self.reverse_results.clear();
            return;
        }
        if self.reverse.is_none() || self.meaning.brain.is_none() {
            // The model went with a hidden window, or after a while without a search.
            self.ensure_reverse();
        }
        let m = &mut self.meaning;
        let asked = m
            .brain
            .as_ref()
            .is_some_and(|b| b.ask(m.asked, &q, self.reverse_kind, REVERSE_LIMIT));
        if asked && m.ready {
            return;
        }
        if !asked {
            m.answered = m.asked;
        }
        if let Some(engine) = &self.reverse {
            let kind = self
                .reverse_kind
                .and_then(|i| reverse::KINDS.get(i).copied());
            self.reverse_results = engine.search_words(&q, kind, REVERSE_LIMIT);
        }
    }

    /// The window went out of sight: the model is the largest thing held. It comes back at the
    /// next search.
    pub fn release_reverse(&mut self) {
        self.meaning.stop();
        if let Some(r) = &self.reverse {
            r.release_memory();
        }
    }

    /// Looks for a downloaded model, at start.
    pub fn find_model(&mut self) {
        self.meaning.installed = self.data_dir.as_deref().and_then(files::installed);
    }

    /// Downloads a size and makes it the one in use. Nothing in a `--demo` run.
    pub fn get_model(&mut self, size: usize) {
        if self.meaning.busy() || crate::prefs::DEMO.load(Ordering::Relaxed) {
            return;
        }
        let (Some(dir), Some(proxy)) = (self.data_dir.clone(), self.proxy.clone()) else {
            return;
        };
        let wanted = Arc::new(AtomicBool::new(true));
        self.meaning.wanted = Some(wanted.clone());
        self.meaning.download = Some((size, files::Event::Progress(0, 0)));
        std::thread::spawn(move || {
            files::run(&dir, size, &wanted, &|e| proxy.send(Msg::Model(e)));
        });
    }

    pub fn cancel_model(&mut self) {
        if let Some(w) = &self.meaning.wanted {
            w.store(false, Ordering::Relaxed);
        }
    }

    /// What the model's download said.
    pub fn model_event(&mut self, cx: &mut Cx<'_, Msg>, e: files::Event) {
        match e {
            files::Event::Progress(..) | files::Event::Failed(_) => {
                if matches!(e, files::Event::Failed(_)) {
                    self.meaning.wanted = None;
                }
                if let Some((_, last)) = &mut self.meaning.download {
                    *last = e;
                }
            }
            files::Event::Cancelled => {
                self.meaning.wanted = None;
                self.meaning.download = None;
            }
            files::Event::Done => {
                self.meaning.wanted = None;
                self.meaning.download = None;
                self.meaning.stop();
                self.meaning.failed = None;
                self.find_model();
                if let Some(dir) = &self.data_dir {
                    // The size used until now.
                    files::clean(dir);
                }
                self.toast(
                    cx,
                    tl("Anlam modeli kuruldu", "The meaning model is installed"),
                );
                self.reverse_query();
            }
        }
        cx.request_redraw_all();
    }

    /// Deletes the model in use; words are searched from now on.
    pub fn remove_model(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.meaning.busy() || crate::prefs::DEMO.load(Ordering::Relaxed) {
            return;
        }
        self.meaning.stop();
        self.meaning.failed = None;
        self.meaning.download = None;
        if let Some(Err(e)) = self.data_dir.as_deref().map(files::remove) {
            self.toast(cx, &tf!("Silinemedi: {e}", "Could not delete: {e}"));
        }
        self.find_model();
        self.reverse_query();
    }
}
