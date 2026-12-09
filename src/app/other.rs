//! Window state and worker coordination for the opt-in Ara content.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use mdshared_ui::host::Proxy;
use mdshared_ui::menu::{Item, Look, Menu};

use super::*;
use crate::ozel::{self, Answer, Dict, LiveError, Scope};

pub enum State {
    Missing,
    Pending,
    Failed(LiveError),
    Found(Answer),
}

pub struct Row {
    pub dict: Dict,
    pub state: State,
    pub open: bool,
    pub display: Option<Vec<ozel::Entry>>,
    pub more: bool,
    /// Open by itself, because the Güncel Türkçe Sözlük has no entry; not by the reader.
    auto: bool,
}

impl Row {
    fn new(dict: Dict, state: State, open: bool) -> Self {
        let mut row = Self {
            dict,
            state,
            open,
            display: None,
            more: false,
            auto: false,
        };
        row.prepare();
        row
    }

    pub fn count(&self) -> usize {
        match &self.state {
            State::Found(a) => a.records.len(),
            _ => 0,
        }
    }

    pub fn prepare(&mut self) {
        if self.open
            && self.display.is_none()
            && let State::Found(a) = &self.state
        {
            self.display = Some(
                a.records
                    .iter()
                    .map(|v| ozel::render(self.dict, v))
                    .collect(),
            );
        }
    }
}

#[derive(Default)]
pub struct Other {
    pub scope: Scope,
    pub shown_in: Scope,
    pub menu: Option<Menu<Scope>>,
    pub anchor: Rect,
    pub rows: Vec<Row>,
    pub previews: Vec<Option<String>>,
    preview_sources: Vec<Option<Dict>>,
    pub suggestion_start: usize,
    pub suggestion_picked: bool,
    pub suggestion_count: usize,
    pub installed: Option<download::OzelSnapshot>,
    pub file_size: Option<u64>,
    /// The ready-made seed of the installed file, per dictionary.
    pub seed_counts: Vec<(Dict, u64)>,
    pub update: Option<download::OzelEvent>,
    has_files: bool,
    queued_check: bool,
    check: Option<Arc<AtomicBool>>,
    pub enabled: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    index_generation: u64,
    index_jobs: usize,
    delete_pending: bool,
    /// A downloaded snapshot waits for the index workers to let go of the file in place.
    install_pending: bool,
    /// api.sozluk.gov.tr asked us to wait (HTTP 429), from the special dictionaries or the
    /// Güncel Türkçe Sözlük: no request before then.
    pub blocked_until: Option<Instant>,
    store: Option<ozel::Store>,
    index: ozel::Index,
    proxy: Option<Proxy<Msg>>,
    explicit: bool,
    /// A demo-only pending sample does not issue requests.
    pub demo_pending: bool,
    /// The Güncel Türkçe Sözlük has no entry under the open word.
    gts_none: bool,
}

impl Other {
    pub fn read_snapshot_files(&mut self, dir: Option<&Path>) {
        self.has_files = dir.is_some_and(download::has_ozel_files);
        self.installed = dir.and_then(download::ozel_installed);
        self.file_size = dir
            .and_then(|d| d.join(download::OZEL.file).metadata().ok())
            .map(|m| m.len());
        self.seed_counts = dir
            .filter(|_| self.file_size.is_some())
            .map(|d| ozel::seed_counts(&d.join(download::OZEL.file)))
            .unwrap_or_default();
    }

    pub fn load(&mut self, dir: Option<&Path>) {
        if self.delete_pending || self.install_pending {
            return;
        }
        self.store = dir.map(ozel::Store::open);
        self.read_snapshot_files(dir);
        self.index = ozel::Index::default();
        self.index_generation += 1;
        if self.file_size.is_some()
            && let (Some(dir), Some(proxy)) = (dir, self.proxy.clone())
        {
            let path = dir.join(download::OZEL.file);
            let id = self.index_generation;
            self.index_jobs += 1;
            std::thread::spawn(move || {
                // Index::load's SQLite handle is closed before sending completion.
                let index = ozel::Index::load(&path).unwrap_or_default();
                proxy.send(Msg::OzelIndex(id, index));
            });
        }
    }

    pub fn busy(&self) -> bool {
        self.check.is_some()
    }

    pub fn can_delete(&self) -> bool {
        self.has_files && !self.busy() && !self.delete_pending && !self.install_pending
    }

    pub fn can_check(&self) -> bool {
        !self.busy() && !self.delete_pending && !self.install_pending
    }

    pub fn begin_check(&mut self) -> Option<Arc<AtomicBool>> {
        if !self.can_check() {
            return None;
        }
        let check = Arc::new(AtomicBool::new(true));
        self.check = Some(check.clone());
        self.queued_check = false;
        self.update = Some(download::OzelEvent::Checking);
        Some(check)
    }

    fn cancel_check(&mut self) {
        if let Some(check) = &self.check {
            check.store(false, Ordering::Relaxed);
        }
        self.queued_check = false;
    }

    fn download_event(&mut self, event: download::OzelEvent) -> Option<download::OzelEvent> {
        use download::OzelEvent as E;
        let cancelled = self
            .check
            .as_ref()
            .is_some_and(|c| !c.load(Ordering::Relaxed));
        if matches!(event, E::Checking | E::Progress(..)) {
            return (!cancelled).then_some(event);
        }
        self.check = None;
        if cancelled || matches!(event, E::Cancelled) {
            self.queued_check = self.enabled.load(Ordering::Relaxed);
            return Some(E::Cancelled);
        }
        Some(event)
    }

    fn request_delete(&mut self) {
        self.delete_pending = true;
        self.queued_check = false;
        self.store = None;
        self.index = ozel::Index::default();
        self.index_generation += 1;
        self.rows.clear();
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    fn finish_delete(&mut self, dir: Option<&Path>) -> bool {
        if !self.delete_pending || self.index_jobs != 0 {
            return false;
        }
        self.delete_pending = false;
        self.update = dir
            .and_then(|dir| download::delete_ozel(dir).err())
            .map(|err| download::OzelEvent::Failed(err.to_string()));
        self.read_snapshot_files(dir);
        true
    }

    /// Puts a downloaded snapshot in place once no index worker holds the file in place
    /// (Windows renames no file SQLite has open). Whether it was tried; an error is told.
    fn finish_install(&mut self, dir: Option<&Path>) -> bool {
        if !self.install_pending || self.index_jobs != 0 {
            return false;
        }
        self.install_pending = false;
        // Drop the read-only handle first, for the same reason.
        self.store = None;
        if let Some(Err(e)) = dir.map(|dir| download::install_extra(dir, &download::OZEL)) {
            self.update = Some(download::OzelEvent::Failed(e));
        }
        true
    }

    fn blocked(&self) -> bool {
        self.blocked_until.is_some_and(|t| t > Instant::now())
    }

    pub fn release_memory(&self) {
        if let Some(store) = &self.store {
            store.release_memory();
        }
    }

    pub fn attach(&mut self, proxy: Proxy<Msg>) {
        self.proxy = Some(proxy);
    }

    pub fn reload(&mut self, word: Option<&str>, mask: u16, explicit: bool) {
        self.explicit = explicit;
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.rows.clear();
        let Some(word) =
            word.filter(|w| self.enabled.load(Ordering::Relaxed) && !w.trim().is_empty())
        else {
            return;
        };
        for d in ozel::dictionaries(self.shown_in, mask) {
            let state = match self.store.as_ref().and_then(|s| s.lookup(word, d)) {
                Some(answer) => State::Found(answer),
                None => State::Missing,
            };
            self.rows
                .push(self.new_row_open(d, state, self.opens_by_itself()));
        }
        self.ask(id, word);
    }

    fn opens_by_itself(&self) -> bool {
        !self.shown_in.gts() || self.gts_none
    }

    fn new_row_open(&self, d: Dict, state: State, open: bool) -> Row {
        let mut row = Row::new(d, state, open);
        row.auto = open && self.shown_in.gts();
        row
    }

    /// Whether some dictionary has an answer for the open word (in the scope of all).
    pub fn has_matches(&self) -> bool {
        self.shown_in == Scope::All && self.rows.iter().any(|r| r.count() > 0)
    }

    /// The Güncel Türkçe Sözlük has no entry (`true`) or has one (`false`) under the open word.
    /// The rows opened by themselves follow it; the rows the reader opened stay.
    pub fn set_gts_none(&mut self, none: bool) {
        if self.gts_none == none {
            return;
        }
        self.gts_none = none;
        if !self.shown_in.gts() {
            return;
        }
        for row in &mut self.rows {
            if none && !row.open {
                row.open = true;
                row.auto = true;
                row.prepare();
            } else if !none && row.auto {
                row.open = false;
                row.auto = false;
            }
        }
    }

    pub fn refresh_local(&mut self, word: Option<&str>, mask: u16) {
        let Some(word) = word else { return };
        let mut previous = std::mem::take(&mut self.rows);
        for d in ozel::dictionaries(self.shown_in, mask) {
            let prev = previous
                .iter()
                .position(|r| r.dict == d)
                .map(|i| previous.swap_remove(i));
            let local = self.store.as_ref().and_then(|s| s.lookup(word, d));
            let open = prev
                .as_ref()
                .map_or_else(|| self.opens_by_itself(), |r| r.open);
            let more = prev.as_ref().is_some_and(|r| r.more);
            let mut row = match local {
                Some(answer) => self.new_row_open(d, State::Found(answer), open),
                None => prev.unwrap_or_else(|| self.new_row_open(d, State::Missing, open)),
            };
            row.more = more;
            self.rows.push(row);
        }
    }

    fn ask(&mut self, id: u64, word: &str) {
        let demo = crate::prefs::DEMO.load(Ordering::Relaxed);
        let allowed = self.enabled.load(Ordering::Relaxed);
        let proxy = self.proxy.clone();
        // The same host as the Güncel Türkçe Sözlük's lookups: its limit holds here too.
        if allowed && !demo && self.explicit && self.blocked() {
            for r in &mut self.rows {
                if matches!(r.state, State::Missing) {
                    r.state = State::Failed(LiveError::Blocked);
                }
            }
            return;
        }
        if !allowed
            || (!demo && (!self.explicit || proxy.is_none()))
            || (demo && !self.demo_pending)
        {
            return;
        }
        let pending: Vec<Dict> = self
            .rows
            .iter_mut()
            .filter_map(|r| {
                if matches!(r.state, State::Missing) {
                    r.state = State::Pending;
                    Some(r.dict)
                } else {
                    None
                }
            })
            .collect();
        if pending.is_empty() || demo {
            return;
        }
        let Some(proxy) = proxy else { return };
        let (generation, enabled) = (self.generation.clone(), self.enabled.clone());
        // Keep the display headword for the response/cache key. Only the HTTP query is lowercased.
        let word = word.to_string();
        // A lookup fans out for just this word, so a slow endpoint cannot turn a 30 s deadline
        // into ten of them. Switching off or moving on prevents not-yet-started requests.
        for d in pending {
            let (word, generation, enabled, proxy) = (
                word.clone(),
                generation.clone(),
                enabled.clone(),
                proxy.clone(),
            );
            std::thread::spawn(move || {
                if generation.load(Ordering::Relaxed) == id && enabled.load(Ordering::Relaxed) {
                    let response = ozel::fetch(&word, d);
                    proxy.send(Msg::OzelLive(id, word, d, response));
                }
            });
        }
    }

    pub fn resume_at_start(&mut self, word: Option<&str>) {
        if let Some(word) = word {
            self.ask(self.generation.load(Ordering::Relaxed), word);
        }
    }

    pub fn answer(
        &mut self,
        id: u64,
        word: &str,
        d: Dict,
        answer: Result<Vec<serde_json::Value>, LiveError>,
    ) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(records) = &answer
            && let Some(store) = &self.store
        {
            store.remember(word, d, records);
        }
        if self.generation.load(Ordering::Relaxed) != id {
            return;
        }
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|r| r.dict == d && matches!(r.state, State::Pending))
        {
            // The snapshot might have arrived while TDK was replying. A definitive local answer
            // will have already replaced this pending row.
            row.state = match answer {
                Ok(records) => State::Found(Answer::new(records, String::new(), false)),
                Err(e) => State::Failed(e),
            };
            row.prepare();
        }
    }

    pub fn accept_index(&mut self, id: u64, mut index: ozel::Index) -> bool {
        self.index_jobs -= 1;
        if self.enabled.load(Ordering::Relaxed) && id == self.index_generation {
            // Read from the file the store has open (both come from the same `load`).
            if let (Some(store), Some(tokens)) = (&mut self.store, index.take_tokens()) {
                store.set_tokens(tokens);
            }
            self.index = index;
            true
        } else {
            false
        }
    }

    pub fn suggestions(&mut self, ix: &Index, query: &str, mask: u16) -> Vec<String> {
        let mut out = Vec::new();
        self.previews.clear();
        self.preview_sources.clear();
        self.suggestion_start = 0;
        self.suggestion_picked = false;
        self.suggestion_count = 0;
        if self.scope == Scope::All {
            let gts = ix.search(query, 60);
            let seen: HashSet<_> = gts.iter().copied().collect();
            let mut merged: Vec<_> = gts
                .into_iter()
                .map(|w| (w, false))
                .chain(
                    self.index
                        .search(query, self.scope, mask)
                        .take(2000)
                        .filter(|(w, _)| !seen.contains(w))
                        .map(|(w, _)| (w, true)),
                )
                .collect();
            let typed = query.trim();
            let lower = crate::turkish::lower(typed);
            // Keep distinct display forms such as deniz and Deniz, but never let a long GTS
            // prefix list crowd an exact or shorter special-dictionary match out of the popup.
            merged.sort_by_cached_key(|(w, special)| {
                (
                    *w != typed,
                    crate::turkish::lower(w) != lower,
                    w.chars().count(),
                    *special,
                )
            });
            for (w, special) in merged.into_iter().take(60) {
                out.push(w.to_string());
                self.previews
                    .push(special.then(|| Scope::Other.name().to_string()));
            }
            return out;
        }
        if self.scope == Scope::Gts {
            out.extend(ix.search(query, 60).into_iter().map(str::to_string));
            return out;
        }
        for (w, d) in self.index.search(query, self.scope, mask) {
            self.suggestion_count += 1;
            if out.len() >= 60 {
                continue;
            }
            out.push(w.to_string());
            self.previews.push(None);
            self.preview_sources.push(d);
        }
        out
    }

    pub fn preview_visible(&mut self, words: &[String]) {
        if let Some(store) = &self.store {
            let end = (self.suggestion_start + 5).min(words.len());
            for (i, word) in words
                .iter()
                .enumerate()
                .take(end)
                .skip(self.suggestion_start)
            {
                if let Some(d) = self.preview_sources.get_mut(i).and_then(Option::take) {
                    self.previews[i] = store.preview(word, d);
                }
            }
        }
    }

    pub fn submitted(
        &self,
        ix: &Index,
        query: &str,
        selection: Option<&str>,
        mask: u16,
    ) -> Option<String> {
        let query = query.trim();
        match self.scope {
            Scope::Gts => selection
                .map(str::to_string)
                .or_else(|| ix.search(query, 1).first().map(|w| w.to_string())),
            _ if self.suggestion_picked && selection.is_some() => selection.map(str::to_string),
            Scope::All if self.index.canonical(query, Scope::Other, mask) == Some(query) => {
                Some(query.to_string())
            }
            Scope::All if selection.is_some() => selection.map(str::to_string),
            // In the narrowed special dictionaries, Enter lists matches for the actual typed
            // query. Clicking a suggestion or moving onto one explicitly opens the headword.
            _ => (!query.is_empty()).then(|| {
                self.index
                    .canonical(query, self.scope, mask)
                    .unwrap_or(query)
                    .to_string()
            }),
        }
    }
}

impl Sozluk {
    pub fn scope(&self) -> Scope {
        self.other
            .scope
            .effective(self.prefs.ozel, self.prefs.ozel_mask)
    }

    pub fn choose_scope(&mut self, scope: Scope) {
        self.other.menu = None;
        self.other.scope = scope.effective(self.prefs.ozel, self.prefs.ozel_mask);
        self.set_focus(Some(Field::Search));
        if let Some(word) = self.current.clone()
            && self.search.text() == word
        {
            self.set_tab(Tab::Lookup);
            self.open_word(&word, true);
        } else if !self.search.is_empty() {
            self.update_results();
        }
    }

    pub fn open_scope_menu(&mut self) {
        if !self.prefs.ozel {
            return;
        }
        self.close_field_menus();
        self.hover = None;
        let selected = self.scope();
        let items = [
            (Scope::All, tl("GTS + öbürleri", "CTD + others")),
            (Scope::Gts, tl("yalnızca", "only")),
            (Scope::Other, tl("GTS dışında hepsi", "All except CTD")),
        ];
        let item =
            |(s, hint): (Scope, &str)| Item::new(s, s.name()).hint(hint).radio(s == selected);
        let mut menu: Vec<_> = items.into_iter().map(item).collect();
        let mut dicts = ozel::dictionaries(Scope::All, self.prefs.ozel_mask).peekable();
        if dicts.peek().is_some() {
            menu.push(
                Item::new(Scope::All, tl("Tek sözlük", "Single dictionary"))
                    .sep()
                    .heading(),
            );
            menu.extend(dicts.map(|d| item((Scope::One(d), d.short()))));
        }
        menu.push(
            Item::new(
                Scope::All,
                tl(
                    "↑↓ seç · Enter uygula · Esc kapat",
                    "↑↓ select · Enter apply · Esc close",
                ),
            )
            .sep()
            .enabled(false)
            .into(),
        );
        if self.prefs.ozel_mask & Dict::Osmanlica.bit() == 0 {
            menu.push(
                Item::new(
                    Scope::All,
                    tl(
                        "Osmanlıca Ayarlar'da gizli",
                        "Ottoman Turkish is hidden in Settings",
                    ),
                )
                .enabled(false)
                .into(),
            );
        }
        let r = self.other.anchor;
        let mut look = Look::ROUNDED;
        look.row = 27.0;
        look.text = 13.0;
        look.separator = 6.0;
        look.one_lead = true;
        look.soft_shadow = true;
        look.shadow_strength = 0.48;
        self.other.menu = Some(
            Menu::new_marked(menu, r.right(), r.bottom() + 4.0, true)
                .min_width(290.0)
                .with_look(look),
        );
        self.set_focus(Some(Field::Search));
    }

    pub fn reload_ozel(&mut self) {
        if self.prefs.ozel {
            self.other.load(self.data_dir.as_deref());
            self.other
                .refresh_local(self.current.as_deref(), self.prefs.ozel_mask);
        }
    }

    pub fn ozel_event(&mut self, cx: &mut Cx<'_, Msg>, event: download::OzelEvent) {
        use download::OzelEvent as E;
        let Some(event) = self.other.download_event(event) else {
            return;
        };
        if !self.other.busy() {
            self.other.read_snapshot_files(self.data_dir.as_deref());
        }
        if self.prefs.ozel {
            let ready = matches!(event, E::Ready);
            self.other.update = Some(event);
            if ready {
                // As soon as no index worker holds the file in place (now, or when the last one
                // is done: `finish_ozel_install` from the index message).
                self.other.install_pending = true;
                self.finish_ozel_install();
            }
        }
        self.maybe_ozel_check(cx);
        cx.request_redraw_all();
    }

    pub fn maybe_ozel_check(&mut self, cx: &mut Cx<'_, Msg>) {
        if self.other.queued_check && self.other.can_check() && !self.dict_busy {
            self.other.queued_check = false;
            self.start_ozel_check(cx);
        }
    }

    fn start_ozel_check(&mut self, cx: &mut Cx<'_, Msg>) {
        if !self.prefs.ozel || crate::prefs::DEMO.load(Ordering::Relaxed) {
            return;
        }
        if self.dict_busy {
            self.other.queued_check = self.other.can_check();
            return;
        }
        if let Some(dir) = self.data_dir.clone()
            && let Some(check) = self.other.begin_check()
        {
            let proxy = cx.proxy();
            std::thread::spawn(move || {
                download::run_ozel(&dir, &check, None, &|e| proxy.send(Msg::OzelDownload(e)))
            });
        }
    }

    /// [`Other::finish_install`], then the snapshot in place is opened. Whether it was tried.
    pub fn finish_ozel_install(&mut self) -> bool {
        if !self.other.finish_install(self.data_dir.as_deref()) {
            return false;
        }
        self.reload_ozel();
        if self.showing_results() {
            self.rebuild_results();
        }
        true
    }

    pub fn finish_ozel_delete(&mut self) -> bool {
        if !self.other.finish_delete(self.data_dir.as_deref()) {
            return false;
        }
        self.reload_ozel();
        if self.showing_results() {
            self.rebuild_results();
        }
        true
    }

    pub fn activate_ozel(&mut self, cx: &mut Cx<'_, Msg>, hit: Hit) {
        match hit {
            Hit::OzelToggle => {
                self.prefs.ozel = !self.prefs.ozel;
                self.other.enabled.store(self.prefs.ozel, Ordering::Relaxed);
                self.other.menu = None;
                self.other.scope = Scope::All;
                self.other.shown_in = Scope::All;
                self.other.previews.clear();
                if self.prefs.ozel {
                    if let Some(dir) = &self.data_dir
                        && self.other.can_check()
                        && self.other.index_jobs == 0
                        && !self.other.install_pending
                    {
                        download::install_extra_pending(dir, &download::OZEL);
                    }
                    self.other.load(self.data_dir.as_deref());
                    self.start_ozel_check(cx);
                } else {
                    self.other.store = None;
                    self.other.index = ozel::Index::default();
                    self.other.update = None;
                    self.other.cancel_check();
                    if let Some(word) = self.current.clone() {
                        self.lookup = self.store.lookup(&word);
                        self.refresh_notes();
                    }
                }
                self.other
                    .reload(self.current.as_deref(), self.prefs.ozel_mask, false);
                if self.showing_results() {
                    self.rebuild_results();
                }
                self.prefs.save();
            }
            Hit::OzelDelete if self.other.can_delete() => {
                self.other.request_delete();
                if !self.finish_ozel_delete() && self.showing_results() {
                    self.rebuild_results();
                }
            }
            Hit::OzelShow(d) if self.prefs.ozel => {
                self.prefs.ozel_mask ^= d.bit();
                let focused = self.other.shown_in.effective(true, self.prefs.ozel_mask);
                self.other.scope = self.scope();
                if focused != self.other.shown_in {
                    self.other.shown_in = focused;
                    if let Some(word) = self.current.clone() {
                        self.lookup = self.store.lookup(&word);
                        self.refresh_notes();
                    }
                }
                self.other
                    .refresh_local(self.current.as_deref(), self.prefs.ozel_mask);
                if self.showing_results() {
                    self.rebuild_results();
                }
                self.prefs.save();
            }
            Hit::ScopeMenu => self.open_scope_menu(),
            Hit::ScopeClear => self.choose_scope(Scope::All),
            Hit::OzelRow(d) | Hit::OzelMore(d) => {
                if let Some(row) = self.other.rows.iter_mut().find(|r| r.dict == d) {
                    if hit == Hit::OzelRow(d) {
                        row.open = !row.open;
                        row.auto = false;
                        row.prepare();
                    } else {
                        row.more = true;
                    }
                }
            }
            Hit::OzelSite => {
                if self.prefs.ozel
                    && !crate::prefs::DEMO.load(Ordering::Relaxed)
                    && let Some(word) = &self.current
                {
                    platform::open_url(&ozel::site_url(word));
                }
            }
            Hit::OzelAudio(code)
                if self.prefs.ozel && !crate::prefs::DEMO.load(Ordering::Relaxed) =>
            {
                let (proxy, enabled) = (cx.proxy(), self.other.enabled.clone());
                std::thread::spawn(move || {
                    if enabled.load(Ordering::Relaxed) && ozel::play(&code).is_err() {
                        proxy.send(Msg::OzelAudioFailed);
                    }
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    fn found(d: Dict) -> Row {
        let answer = Answer::new(vec![serde_json::json!({"madde": "x"})], "seed".into(), true);
        Row::new(d, State::Found(answer), false)
    }

    #[test]
    fn rows_with_matches_open_when_gts_has_nothing_and_close_when_it_has_an_entry() {
        let mut other = Other {
            shown_in: Scope::All,
            rows: vec![
                found(Dict::Ads),
                Row::new(Dict::Kisi, State::Missing, false),
            ],
            ..Other::default()
        };
        assert!(other.has_matches());
        assert!(other.rows.iter().all(|r| !r.open));
        other.set_gts_none(true);
        assert!(other.rows.iter().all(|r| r.open));
        assert!(other.rows[0].display.is_some());
        // A later live lookup finds the entry: back to the collapsed rows.
        other.set_gts_none(false);
        assert!(other.rows.iter().all(|r| !r.open));
        // A row the reader opened stays open.
        other.rows[0].open = true;
        other.set_gts_none(true);
        other.set_gts_none(false);
        assert!(other.rows[0].open);
        // A new word reads the state when its rows are made.
        other.set_gts_none(true);
        assert!(other.opens_by_itself());
    }

    use super::*;

    #[test]
    fn switching_back_on_requeues_a_check_after_its_old_worker_stops() {
        use download::OzelEvent as E;
        let mut other = Other::default();
        other.enabled.store(true, Ordering::Relaxed);
        let old = other.begin_check().unwrap();
        other.enabled.store(false, Ordering::Relaxed);
        other.cancel_check();
        other.enabled.store(true, Ordering::Relaxed);
        assert!(!old.load(Ordering::Relaxed), "the old worker cannot resume");
        assert!(other.begin_check().is_none(), "no overlapping download");
        assert!(other.download_event(E::Progress(42, None)).is_none());
        assert!(matches!(
            other.download_event(E::Cancelled),
            Some(E::Cancelled)
        ));
        assert!(other.queued_check);
        assert!(other.can_check());
        let retry = other.begin_check().unwrap();
        assert!(retry.load(Ordering::Relaxed));
        assert!(!other.queued_check);
        other.enabled.store(false, Ordering::Relaxed);
        other.cancel_check();
        // A terminal message already queued before the toggle is also stale.
        assert!(matches!(other.download_event(E::Ready), Some(E::Cancelled)));
        assert!(!other.queued_check);
    }

    #[test]
    fn delete_is_available_off_for_a_sidecar_and_waits_for_all_index_jobs() {
        let dir = std::env::temp_dir().join(format!("sozluk-ozel-delete-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let stale = dir.join("ozel.sqlite.download");
        std::fs::write(&stale, b"partial download").unwrap();
        let mut other = Other::default();
        other.read_snapshot_files(Some(&dir));
        assert!(!other.enabled.load(Ordering::Relaxed));
        assert_eq!(other.file_size, None);
        assert!(other.can_delete());

        let path = dir.join("ozel.sqlite");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("CREATE TABLE fixture(dummy)", [])
            .unwrap();
        let index_handle = ozel::open_file(&path).unwrap();
        #[cfg(windows)]
        assert!(
            download::delete_ozel(&dir).is_err(),
            "SQLite locks deletion on Windows"
        );
        other.index_jobs = 2;
        other.request_delete();
        assert!(!other.can_delete());
        assert!(!other.finish_delete(Some(&dir)));
        assert!(!other.accept_index(0, ozel::Index::default()));
        assert!(!other.finish_delete(Some(&dir)));
        assert!(path.exists() && stale.exists());
        drop(index_handle); // the last worker releases SQLite before sending completion
        assert!(!other.accept_index(0, ozel::Index::default()));
        assert!(other.finish_delete(Some(&dir)));
        assert!(!path.exists() && !stale.exists());
        assert!(!other.can_delete());
        assert!(other.update.is_none());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn a_ready_snapshot_waits_for_the_index_workers_like_a_delete() {
        let dir = std::env::temp_dir().join(format!("sozluk-ozel-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("ozel.sqlite"), b"in place").unwrap();
        std::fs::write(dir.join("ozel.sqlite.new"), b"downloaded").unwrap();
        std::fs::write(
            dir.join("ozel.sqlite.new.json"),
            format!(r#"{{"sha256":"{}"}}"#, "ab".repeat(32)),
        )
        .unwrap();
        let mut other = Other {
            index_jobs: 1,
            install_pending: true,
            ..Other::default()
        };
        assert!(
            !other.finish_install(Some(&dir)),
            "an index worker holds the file"
        );
        assert!(!other.can_check() && !other.can_delete());
        assert_eq!(std::fs::read(dir.join("ozel.sqlite")).unwrap(), b"in place");
        other.load(Some(&dir));
        assert_eq!(
            other.index_jobs, 1,
            "no new reader of the old file meanwhile"
        );
        assert!(!other.accept_index(0, ozel::Index::default()));
        assert!(other.finish_install(Some(&dir)));
        assert_eq!(
            std::fs::read(dir.join("ozel.sqlite")).unwrap(),
            b"downloaded"
        );
        assert!(other.update.is_none());
        assert!(!other.finish_install(Some(&dir)), "once");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_rate_limit_stops_the_special_dictionaries_asking_until_it_is_over() {
        let mut other = Other {
            explicit: true,
            ..Other::default()
        };
        other.enabled.store(true, Ordering::Relaxed);
        other.blocked_until = Some(Instant::now() + std::time::Duration::from_secs(60));
        other.rows = vec![Row::new(Dict::Ads, State::Missing, true)];
        other.ask(0, "kalem");
        assert!(matches!(
            other.rows[0].state,
            State::Failed(LiveError::Blocked)
        ));
        // A 429 answer is told as one, not as "cannot be reached".
        other.rows = vec![Row::new(Dict::Kisi, State::Pending, true)];
        other.answer(0, "kalem", Dict::Kisi, Err(LiveError::Blocked));
        assert!(matches!(
            other.rows[0].state,
            State::Failed(LiveError::Blocked)
        ));
    }

    #[test]
    fn a_live_ads_answer_keeps_records_outside_the_searched_whole_word() {
        let mut other = Other::default();
        other.enabled.store(true, Ordering::Relaxed);
        other.rows.push(Row::new(Dict::Ads, State::Pending, true));
        let records = vec![serde_json::json!({"sozum":"bukalemun gibi"})];
        other.answer(0, "kalem", Dict::Ads, Ok(records.clone()));
        assert!(matches!(&other.rows[0].state, State::Found(answer) if answer.records == records));
    }

    #[test]
    fn a_scoped_enter_lists_matches_unless_a_suggestion_was_picked() {
        let ix = Index::load();
        let mut search = Other {
            scope: Scope::One(Dict::Ads),
            ..Other::default()
        };
        let mask = Dict::DEFAULT;
        let submitted = |s: &Other| s.submitted(&ix, "kalem", Some("kaleme almak"), mask);
        assert_eq!(submitted(&search).as_deref(), Some("kalem"));
        search.suggestion_picked = true;
        assert_eq!(submitted(&search).as_deref(), Some("kaleme almak"));
        search.scope = Scope::Other;
        search.suggestion_picked = false;
        assert_eq!(submitted(&search).as_deref(), Some("kalem"));
        search.scope = Scope::Gts;
        assert!(
            search
                .submitted(&ix, "xyxyxyxyxyxyxyxyxy", None, mask)
                .is_none()
        );
        assert_eq!(
            search.submitted(&ix, "kalem", None, mask).as_deref(),
            Some("kalem")
        );
        search.scope = Scope::All;
        assert_eq!(submitted(&search).as_deref(), Some("kaleme almak"));
        assert_eq!(
            search.submitted(&ix, "ḳalemtıraş", None, mask).as_deref(),
            Some("ḳalemtıraş")
        );
    }
}
