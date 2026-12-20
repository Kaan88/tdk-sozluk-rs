//! The reverse search tab's state and workers: the index is built from the offline dictionary on
//! a worker the first time the tab is used (and again when the dictionary changes), and the
//! meaning vectors are made on a worker when their file is there.

use std::path::PathBuf;

use super::*;
use crate::reverse::{self, Engine, Semantic, Vectors};

/// What the reverse search is doing besides answering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReverseState {
    Idle,
    /// No offline dictionary to build from.
    NoDictionary,
    /// The index is being built (a stale one still answers meanwhile).
    Building,
    /// The meaning vectors are being made.
    Loading,
    Failed(String),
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

    /// Opens the index, builds it when it is missing or older than the dictionary, and loads
    /// the meaning vectors when their file is there. Does nothing while a worker runs.
    pub fn ensure_reverse(&mut self) {
        if matches!(
            self.reverse_state,
            ReverseState::Building | ReverseState::Loading
        ) {
            return;
        }
        let (Some(dir), Some(path)) = (self.data_dir.clone(), self.reverse_path("")) else {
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
            let new = dir.join(format!("{}.new", reverse::FILE));
            std::thread::spawn(move || {
                proxy.send(Msg::ReverseBuilt(reverse::build(&gtsy, &new)));
            });
            return;
        }
        let vectors = dir.join(reverse::VECTORS);
        if self.reverse_sem.is_none() && vectors.is_file() {
            self.reverse_state = ReverseState::Loading;
            std::thread::spawn(move || {
                let sem = Engine::open(&path)
                    .and_then(|e| Some(Semantic::new(&e, Vectors::read(&vectors).ok()?)));
                proxy.send(Msg::ReverseLoaded(sem.map(Box::new)));
            });
        } else if self.reverse_state != ReverseState::NoDictionary {
            self.reverse_state = ReverseState::Idle;
        }
    }

    /// The new index is built: put it in place of the old (closed first: Windows does not
    /// rename a file SQLite has open) and search again.
    pub fn reverse_built(&mut self, cx: &mut Cx<'_, Msg>, built: Result<usize, String>) {
        let (Some(path), Some(new)) = (self.reverse_path(""), self.reverse_path(".new")) else {
            return;
        };
        match built {
            Ok(_) => {
                self.reverse = None;
                self.reverse_sem = None;
                self.reverse_state = match std::fs::rename(&new, &path) {
                    Ok(()) => ReverseState::Idle,
                    Err(e) => ReverseState::Failed(e.to_string()),
                };
                if self.reverse_state == ReverseState::Idle {
                    self.ensure_reverse();
                }
            }
            Err(e) => {
                let _ = std::fs::remove_file(&new);
                self.reverse_state = ReverseState::Failed(e);
            }
        }
        self.reverse_query();
        cx.request_redraw_all();
    }

    pub fn reverse_loaded(&mut self, cx: &mut Cx<'_, Msg>, sem: Option<Box<Semantic>>) {
        self.reverse_sem = sem;
        if self.reverse_state == ReverseState::Loading {
            self.reverse_state = ReverseState::Idle;
        }
        self.reverse_query();
        cx.request_redraw_all();
    }

    /// Searches for the description in the field.
    pub fn reverse_query(&mut self) {
        let q = self.reverse_field.text().trim().to_string();
        if q.is_empty() {
            self.reverse_results.clear();
            return;
        }
        if self.reverse_sem.is_none() {
            // The vectors went with a hidden window; they come back now.
            self.ensure_reverse();
        }
        let Some(engine) = &self.reverse else {
            self.ensure_reverse();
            return;
        };
        let kind = self
            .reverse_kind
            .and_then(|i| reverse::KINDS.get(i).copied());
        self.reverse_results =
            reverse::search(engine, self.reverse_sem.as_deref(), &q, kind, REVERSE_LIMIT);
    }
}
