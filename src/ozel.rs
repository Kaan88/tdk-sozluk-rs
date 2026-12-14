//! The optional specialised dictionaries. The published snapshot always wins over the historical
//! corpus, which wins over the user's live cache. Nothing here enumerates words over the network.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::Value;

use crate::dict::encode;
use crate::lang::tl;
use crate::turkish::{lower, search_key};

mod audio;
mod entries;
pub use audio::{play, play_gts, sweep_audio_files};
pub use entries::{Entry, Group, render};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Dict {
    Ads,
    Koken,
    Etms,
    Ds,
    Yeni,
    Ts,
    Osmanlica,
    Lehceler,
    Bilim,
    Kisi,
    Bati,
    Ls,
    Hts,
}

impl Dict {
    pub const ALL: [Self; 13] = [
        Self::Ads,
        Self::Koken,
        Self::Etms,
        Self::Ds,
        Self::Yeni,
        Self::Ts,
        Self::Osmanlica,
        Self::Lehceler,
        Self::Bilim,
        Self::Kisi,
        Self::Bati,
        Self::Ls,
        Self::Hts,
    ];
    pub const DEFAULT: u16 = ((1 << Self::ALL.len()) - 1) & !Self::Osmanlica.bit();

    pub const fn bit(self) -> u16 {
        1 << self as u8
    }

    /// A shown-dictionaries mask saved when Sözlük knew only the first `known` dictionaries
    /// (ten up to 0.11.0, whose settings do not say). The ones added since are off in it only
    /// because they did not exist: a mask with every dictionary on, or with the default of its
    /// day, gets them too; any other choice is kept, with them off.
    pub fn upgrade(mask: u16, known: usize) -> u16 {
        if known >= Self::ALL.len() {
            return mask;
        }
        let old_all = (1u16 << known) - 1;
        let mask = mask & old_all;
        if mask == old_all || mask == old_all & Self::DEFAULT {
            mask | (Self::DEFAULT & !old_all)
        } else {
            mask
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Ads => "ads",
            Self::Koken => "koken-bilgisi",
            Self::Etms => "etms",
            Self::Ds => "ds",
            Self::Yeni => "yeni-derleme",
            Self::Ts => "ts",
            Self::Osmanlica => "osmanlica",
            Self::Lehceler => "lehceler",
            Self::Bilim => "bilim-sanat",
            Self::Kisi => "kisi-ad",
            Self::Bati => "bati",
            Self::Ls => "ls",
            Self::Hts => "hts",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ads => tl("Atasözleri ve Deyimler", "Proverbs and Idioms"),
            Self::Koken => tl("Köken Bilgisi Sözlüğü", "Word Origins Dictionary"),
            Self::Etms => tl(
                "Eren Türk Dilinin Etimolojik Sözlüğü",
                "Eren's Etymological Dictionary of Turkish",
            ),
            Self::Ds => tl("Derleme Sözlüğü", "Dialect Collection Dictionary"),
            Self::Yeni => tl("Yeni Derleme Sözlüğü", "New Dialect Collection Dictionary"),
            Self::Ts => tl("Tarama Sözlüğü", "Historical Citations Dictionary"),
            Self::Osmanlica => tl("Osmanlı Türkçesi Sözlüğü", "Ottoman Turkish Dictionary"),
            Self::Lehceler => tl(
                "Karşılaştırmalı Türk Lehçeleri",
                "Comparative Turkic Languages",
            ),
            Self::Bilim => tl("Bilim ve Sanat Terimleri", "Science and Arts Terminology"),
            Self::Kisi => tl("Kişi Adları Sözlüğü", "Given Names Dictionary"),
            Self::Bati => tl(
                "Türkçede Batı Kökenli Kelimeler Sözlüğü",
                "Dictionary of Western Loanwords in Turkish",
            ),
            Self::Ls => tl("TDK Lehçe Sözlükleri", "TDK Turkic Language Dictionaries"),
            Self::Hts => tl("TDK Tarihî Sözlükler", "TDK Historical Dictionaries"),
        }
    }

    pub fn menu_name(self) -> &'static str {
        match self {
            Self::Etms => tl("Eren Etimolojik Sözlüğü", "Eren's Etymological Dictionary"),
            Self::Bati => tl(
                "Batı Kökenli Kelimeler Sözlüğü",
                "Western Loanwords Dictionary",
            ),
            _ => self.name(),
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Ads => tl("ADS", "P&I"),
            Self::Koken => tl("KB", "WO"),
            Self::Etms => tl("ETMS", "EED"),
            Self::Ds => tl("DS", "DC"),
            Self::Yeni => tl("YDS", "NDC"),
            Self::Ts => tl("TS", "HC"),
            Self::Osmanlica => tl("OS", "OT"),
            Self::Lehceler => tl("KTLS", "CTL"),
            Self::Bilim => tl("Terim", "Terms"),
            Self::Kisi => tl("Ad", "Names"),
            Self::Bati => tl("BKKS", "WL"),
            Self::Ls => tl("LS", "TL"),
            Self::Hts => tl("HTS", "HD"),
        }
    }

    pub fn setting(self) -> &'static str {
        match self {
            Self::Ads => self.short(),
            Self::Koken => tl("Köken Bilgisi", "Word Origins"),
            Self::Etms => tl("Eren Etimolojik", "Eren Etymology"),
            Self::Ds => tl("Derleme", "Dialect Collection"),
            Self::Yeni => tl("Yeni Derleme", "New Dialect Collection"),
            Self::Ts => tl("Tarama", "Historical Citations"),
            Self::Osmanlica => tl("Osmanlıca", "Ottoman Turkish"),
            Self::Lehceler => tl("Lehçeler", "Turkic Languages"),
            Self::Bilim => self.name(),
            Self::Kisi => tl("Kişi Adları", "Given Names"),
            Self::Bati => tl("Batı Kökenli", "Western Loanwords"),
            Self::Ls => tl("Lehçe Sözlükleri", "Turkic Language Dictionaries"),
            Self::Hts => tl("Tarihî Sözlükler", "Historical Dictionaries"),
        }
    }

    fn has_seed(self) -> bool {
        matches!(self, Self::Ads | Self::Kisi)
    }
}

pub fn title() -> &'static str {
    tl("TDK'nin öbür sözlükleri", "TDK's other dictionaries")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    #[default]
    All,
    Gts,
    Other,
    One(Dict),
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Self::All => tl("Tümü", "All"),
            Self::Gts => tl("Güncel Türkçe Sözlük", "Contemporary Turkish Dictionary"),
            Self::Other => tl("Öbür sözlükler", "Other dictionaries"),
            Self::One(d) => d.menu_name(),
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Gts => tl("GTS", "CTD"),
            Self::Other => tl("öbür", "other"),
            Self::One(d) => d.short(),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Gts => "gts",
            Self::Other => "other",
            Self::One(d) => d.id(),
        }
    }

    pub fn gts(self) -> bool {
        matches!(self, Self::All | Self::Gts)
    }

    pub fn allows(self, d: Dict) -> bool {
        match self {
            Self::All | Self::Other => true,
            Self::Gts => false,
            Self::One(only) => d == only,
        }
    }

    pub fn effective(self, enabled: bool, mask: u16) -> Self {
        if !enabled || matches!(self, Self::One(d) if mask & d.bit() == 0) {
            Self::All
        } else {
            self
        }
    }

    pub fn label_word(self, word: &str) -> String {
        if self == Self::All {
            word.to_string()
        } else {
            format!("{word} · {}", self.short())
        }
    }
}

/// Store a scope identifier, not its translated name. Old history lines remain plain words.
pub fn recent_key(word: &str, scope: Scope) -> String {
    if scope == Scope::All {
        word.to_string()
    } else {
        format!("{word}\t{}", scope.id())
    }
}

pub fn recent(key: &str) -> (&str, Scope) {
    match key.rsplit_once('\t') {
        Some((word, "gts")) => (word, Scope::Gts),
        Some((word, "other")) => (word, Scope::Other),
        Some((word, id)) if let Some(d) = Dict::from_id(id) => (word, Scope::One(d)),
        _ => (key, Scope::All),
    }
}

pub fn dictionaries(scope: Scope, mask: u16) -> impl Iterator<Item = Dict> {
    Dict::ALL
        .into_iter()
        .filter(move |d| mask & d.bit() != 0 && scope.allows(*d))
}

/// The publisher's seed key, not the fuzzy suggestion key. The alphabet is the Latin
/// a–z plus Turkish letters; circumflexes fold, all other characters separate tokens.
fn seed_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    let mut space = false;
    while let Some(c) = chars.next() {
        let letter = match c {
            'I' if matches!(chars.peek(), Some('\u{302}' | '\u{307}')) => {
                chars.next();
                'i'
            }
            'I' => 'ı',
            'İ' | 'Î' | 'î' => 'i',
            'Â' | 'â' => 'a',
            'Û' | 'û' => 'u',
            'Ô' | 'ô' => 'o',
            _ => c.to_lowercase().next().unwrap_or(c),
        };
        if matches!(letter, 'a'..='z' | 'ç' | 'ğ' | 'ı' | 'ö' | 'ş' | 'ü') {
            if chars.peek() == Some(&'\u{302}') && matches!(letter, 'a' | 'i' | 'u' | 'o') {
                chars.next();
            }
            if space && !out.is_empty() {
                out.push(' ');
            }
            out.push(letter);
            space = false;
        } else {
            space = true;
        }
    }
    out
}

fn contains_tokens(folded: &str, key: &str) -> bool {
    let starts = |offset: usize| {
        folded[offset..]
            .strip_prefix(key)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with(' '))
    };
    !key.is_empty() && (starts(0) || folded.match_indices(' ').any(|(i, _)| starts(i + 1)))
}

#[derive(Debug)]
pub struct Answer {
    pub records: Vec<Value>,
    pub historical: bool,
    pub fetched: String,
}

impl Answer {
    pub fn new(records: Vec<Value>, fetched: String, seed: bool) -> Self {
        Self {
            records,
            historical: seed || fetched.starts_with("seed"),
            fetched,
        }
    }
}

pub struct Store {
    file: Option<Connection>,
    cache: Option<Connection>,
    /// Where the seed's words are, once the index worker has read them ([`SeedTokens`]).
    tokens: Option<SeedTokens>,
}

/// The most answers the live cache keeps; the oldest fetched go first.
const CACHE_ROWS: i64 = 5000;

/// Deletes the live cache's expired negative answers and, past [`CACHE_ROWS`], the oldest
/// fetched. On its own connection: [`Store::open`] runs it once a run, on a worker.
pub fn prune_cache(path: &Path) -> rusqlite::Result<usize> {
    let c = Connection::open(path)?;
    c.busy_timeout(Duration::from_secs(2))?;
    let expired = c.execute(
        "DELETE FROM ozel_live WHERE status = 'notfound' AND fetched <= datetime('now', '-1 day')",
        [],
    )?;
    let over = c.execute(
        "DELETE FROM ozel_live WHERE rowid IN
         (SELECT rowid FROM ozel_live ORDER BY fetched DESC LIMIT -1 OFFSET ?1)",
        [CACHE_ROWS],
    )?;
    Ok(expired + over)
}

pub fn open_file(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

impl Store {
    pub fn open(dir: &Path) -> Self {
        static PRUNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let file = open_file(&dir.join("ozel.sqlite")).ok();
        let path = dir.join("live-cache.sqlite");
        let cache = Connection::open(&path).ok().and_then(|c| {
            c.execute_batch(
                "CREATE TABLE IF NOT EXISTS ozel_live(
                    word TEXT, dictionary TEXT, status TEXT, json TEXT, fetched TEXT,
                    PRIMARY KEY(word, dictionary))",
            )
            .ok()?;
            // The pruning worker below may hold the write lock for a moment.
            let _ = c.busy_timeout(Duration::from_millis(250));
            Some(c)
        });
        if cache.is_some() && !PRUNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            std::thread::spawn(move || {
                if let Err(e) = prune_cache(&path) {
                    eprintln!("sozluk: the live cache was not pruned: {e}");
                }
            });
        }
        Self {
            file,
            cache,
            tokens: None,
        }
    }

    /// The seed's words, read by [`Index::load`] from this same file.
    pub fn set_tokens(&mut self, tokens: SeedTokens) {
        self.tokens = Some(tokens);
    }

    pub fn release_memory(&self) {
        for c in [&self.file, &self.cache].into_iter().flatten() {
            crate::dict::shrink(c);
        }
    }

    /// The local answer: the published snapshot, the seed, then the live cache. A snapshot row
    /// that does not read is no answer (the live lookup asks TDK instead), and is logged.
    pub fn lookup(&self, word: &str, d: Dict) -> Option<Answer> {
        if let Some(c) = &self.file {
            match published(c, word, d) {
                Ok(Some(answer)) => return Some(answer),
                Ok(None) => {}
                Err(e) => eprintln!("sozluk: {} for {word:?} does not read: {e}", d.id()),
            }
            if d.has_seed() {
                match seed(c, word, d, self.tokens.as_ref()) {
                    Ok(Some(answer)) => return Some(answer),
                    Ok(None) => {}
                    Err(e) => eprintln!("sozluk: the {} seed does not read: {e}", d.id()),
                }
            }
        }
        self.cached(word, d)
    }

    fn cached(&self, word: &str, d: Dict) -> Option<Answer> {
        let (json, fetched): (String, String) = self
            .cache
            .as_ref()?
            .query_row(
                "SELECT json, fetched FROM ozel_live WHERE word = ?1 AND dictionary = ?2
             AND (status = 'ok' OR (status = 'notfound' AND fetched > datetime('now', '-1 day')))",
                params![word, d.id()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()?;
        Some(Answer::new(parse(json.as_bytes()).ok()?, fetched, false))
    }

    pub fn remember(&self, word: &str, d: Dict, records: &[Value]) {
        if let Some(c) = &self.cache {
            let status = if records.is_empty() { "notfound" } else { "ok" };
            let json = serde_json::to_string(records).unwrap_or_default();
            let _ = c.execute(
                "INSERT OR REPLACE INTO ozel_live VALUES (?1, ?2, ?3, ?4, datetime('now'))",
                params![word, d.id(), status, json],
            );
        }
    }

    pub fn preview(&self, word: &str, d: Dict) -> Option<String> {
        let c = self.file.as_ref()?;
        if let Some(answer) = published(c, word, d).ok()? {
            return first_preview(d, answer.records.first()?);
        }
        // Suggestions only have a few visible rows. For seed previews use the headword directly,
        // not the whole-text scan used for a submitted lookup.
        if !d.has_seed() {
            return None;
        }
        let json = c
            .query_row(
                "SELECT data FROM ozel_seed WHERE dictionary = ?1 AND headword = ?2 LIMIT 1",
                params![d.id(), word],
                |r| uncompressed(r.get_ref(0)?),
            )
            .ok()?;
        first_preview(d, parse(&json).ok()?.first()?)
    }
}

fn published(c: &Connection, word: &str, d: Dict) -> Result<Option<Answer>, String> {
    let row = c
        .query_row(
            "SELECT status, data, fetched FROM ozel WHERE word = ?1 AND dictionary = ?2",
            params![word, d.id()],
            |r| {
                let status: String = r.get(0)?;
                let data = if status == "ok" {
                    r.get::<_, Vec<u8>>(1)?
                } else {
                    Vec::new()
                };
                Ok((
                    status,
                    data,
                    r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((status, data, fetched)) = row else {
        return Ok(None);
    };
    let records = match status.as_str() {
        "notfound" => Vec::new(),
        "ok" => parse(&read_limited(
            flate2::read::ZlibDecoder::new(&data[..]),
            MAX_REPLY,
        )?)?,
        _ => return Err(format!("unknown status: {status}")),
    };
    Ok(Some(Answer::new(records, fetched, false)))
}

fn first_preview(d: Dict, record: &Value) -> Option<String> {
    let e = render(d, record);
    e.lines.into_iter().find_map(|l| {
        let line = l.text.lines().next()?.trim();
        (!line.is_empty()).then(|| line.chars().take(180).collect())
    })
}

fn uncompressed(value: rusqlite::types::ValueRef<'_>) -> rusqlite::Result<Vec<u8>> {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Text(b) | ValueRef::Blob(b) if b.len() as u64 <= MAX_REPLY => Ok(b.to_vec()),
        v => Err(rusqlite::Error::InvalidColumnType(
            0,
            "data".into(),
            v.data_type(),
        )),
    }
}

/// For each seed dictionary, the rows of `ozel_seed` each word of its `search_text` is in.
/// Read off the window's thread with the index; a submitted lookup then reads only the rows
/// that can match instead of scanning the dictionary's whole seed (a few milliseconds each).
#[derive(Debug, Default)]
pub struct SeedTokens(std::collections::HashMap<(Dict, Box<str>), Vec<i64>>);

impl SeedTokens {
    fn load(c: &Connection) -> rusqlite::Result<Self> {
        let mut map = std::collections::HashMap::<(Dict, Box<str>), Vec<i64>>::new();
        let mut stmt = c.prepare(
            "SELECT rowid, dictionary, search_text FROM ozel_seed
             WHERE dictionary IN ('ads', 'kisi-ad') AND search_text IS NOT NULL",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let rowid: i64 = row.get(0)?;
            let Some(d) = row.get_ref(1)?.as_str().ok().and_then(Dict::from_id) else {
                continue;
            };
            let Ok(text) = row.get_ref(2)?.as_str() else {
                continue;
            };
            let mut seen = std::collections::HashSet::new();
            for token in text.split(' ').filter(|t| !t.is_empty()) {
                if seen.insert(token) {
                    map.entry((d, token.into())).or_default().push(rowid);
                }
            }
        }
        Ok(Self(map))
    }

    /// The rows that may hold `key` (words separated by single spaces): those of its rarest word.
    fn rows(&self, d: Dict, key: &str) -> &[i64] {
        key.split(' ')
            .map(|t| self.0.get(&(d, t.into())).map_or(&[][..], Vec::as_slice))
            .min_by_key(|rows| rows.len())
            .unwrap_or(&[])
    }
}

fn seed(
    c: &Connection,
    word: &str,
    d: Dict,
    tokens: Option<&SeedTokens>,
) -> rusqlite::Result<Option<Answer>> {
    let key = seed_key(word);
    if key.is_empty() {
        return Ok(None);
    }
    let candidates = tokens.map(|t| {
        t.rows(d, &key)
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    });
    if candidates.as_deref() == Some("") {
        return Ok(None);
    }
    // The candidates are integers from the file itself, so they can go in the statement.
    let sql = match &candidates {
        Some(rows) => format!(
            "SELECT data, fetched FROM ozel_seed WHERE rowid IN ({rows}) AND dictionary = ?1
             AND instr(' ' || search_text || ' ', ?2) > 0 ORDER BY rowid"
        ),
        None => "SELECT data, fetched FROM ozel_seed WHERE dictionary = ?1
             AND instr(' ' || search_text || ' ', ?2) > 0"
            .to_string(),
    };
    let mut stmt = c.prepare(&sql)?;
    let mut rows = stmt.query(params![d.id(), format!(" {key} ")])?;
    let mut records = Vec::new();
    let mut fetched = String::new();
    while let Some(row) = rows.next()? {
        if let Ok(data) = uncompressed(row.get_ref(0)?)
            && let Ok(mut matches) = parse(&data)
        {
            // The publisher has one record per search_text in today's corpus. If a row
            // groups multiple records, don't show unrelated ones from that row.
            if matches.len() > 1 {
                let field = if d == Dict::Ads { "sozum" } else { "ad" };
                matches.retain(|record| {
                    contains_tokens(&seed_key(&entries::text(record, field)), &key)
                });
            }
            if matches.is_empty() {
                continue;
            }
            records.extend(matches);
            let date: &str = row.get_ref(1)?.as_str().unwrap_or("");
            if date > fetched.as_str() {
                fetched = date.to_string();
            }
        }
    }
    Ok((!records.is_empty()).then(|| Answer::new(records, fetched, true)))
}

#[derive(Debug)]
struct Head {
    key: String,
    word: String,
    mask: u16,
    public: bool,
}

/// The public list has no dictionary IDs. Broad scopes can use it as-is; a single dictionary
/// can only suggest a known snapshot or seed headword. Index building is local and off-thread.
#[derive(Default)]
pub struct Index(Vec<Head>, Option<SeedTokens>);

fn arabic_script(word: &str) -> bool {
    word.chars().any(|c| {
        c.is_alphabetic()
            && matches!(c as u32, 0x0600..=0x06ff | 0x0750..=0x077f | 0x0870..=0x089f
                | 0x08a0..=0x08ff | 0xfb50..=0xfdff | 0xfe70..=0xfefc | 0x1ee00..=0x1eeff)
    })
}

/// How many entries the ready-made seed of an installed `ozel.sqlite` holds for each dictionary,
/// in [`Dict::ALL`] order; the dictionaries without a seed are left out. Read once, when the
/// file is installed or the settings are opened, never per frame.
pub fn seed_counts(path: &Path) -> Vec<(Dict, u64)> {
    let Ok(c) = open_file(path) else {
        return Vec::new();
    };
    let Ok(mut stmt) = c.prepare("SELECT dictionary, COUNT(*) FROM ozel_seed GROUP BY dictionary")
    else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) else {
        return Vec::new();
    };
    let found: Vec<(String, i64)> = rows.flatten().collect();
    Dict::ALL
        .into_iter()
        .filter_map(|d| {
            let n = found.iter().find(|(id, _)| id == d.id())?.1;
            (n > 0).then_some((d, n as u64))
        })
        .collect()
}

impl Index {
    pub fn load(path: &Path) -> rusqlite::Result<Self> {
        let c = open_file(path)?;
        let mut stmt = c.prepare(
            "SELECT word, dictionary FROM ozel WHERE status = 'ok'
             UNION ALL SELECT headword, dictionary FROM ozel_seed WHERE dictionary IN ('ads','kisi-ad')",
        )?;
        let mut rows = stmt.query([])?;
        let mut known = std::collections::HashMap::<String, u16>::new();
        while let Some(row) = rows.next()? {
            let w: String = row.get(0)?;
            let id: &str = row.get_ref(1)?.as_str()?;
            if let Some(d) = Dict::from_id(id)
                && !w.trim().is_empty()
                && !arabic_script(&w)
            {
                *known.entry(w).or_default() |= d.bit();
            }
        }
        drop(rows);
        drop(stmt);
        let tokens = SeedTokens::load(&c)?;
        let mut heads = Vec::new();
        let has_words: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'ozel_words')",
            [], |r| r.get(0),
        )?;
        if has_words {
            let mut stmt = c.prepare("SELECT word FROM ozel_words")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let word: String = row.get(0)?;
                if !word.trim().is_empty() && !arabic_script(&word) {
                    let mask = known.remove(&word).unwrap_or(0);
                    heads.push(Head {
                        key: search_key(&word),
                        word,
                        mask,
                        public: true,
                    });
                }
            }
        }
        drop(c);
        heads.extend(known.into_iter().map(|(word, mask)| Head {
            key: search_key(&word),
            word,
            mask,
            public: false,
        }));
        heads.sort_unstable_by(|a, b| (&a.key, &a.word).cmp(&(&b.key, &b.word)));
        Ok(Self(heads, Some(tokens)))
    }

    /// The seed's words read with the index, for the [`Store`] of the same file.
    pub fn take_tokens(&mut self) -> Option<SeedTokens> {
        self.1.take()
    }

    fn prefix(&self, query: &str) -> impl Iterator<Item = &Head> {
        let key = search_key(query.trim());
        let start = self.0.partition_point(|h| h.key < key);
        self.0[start..]
            .iter()
            .take_while(move |h| !key.is_empty() && h.key.starts_with(&key))
    }

    pub fn search(
        &self,
        query: &str,
        scope: Scope,
        mask: u16,
    ) -> impl Iterator<Item = (&str, Option<Dict>)> {
        let allowed = dictionaries(scope, mask).fold(0, |mask, d| mask | d.bit());
        let broad = matches!(scope, Scope::All | Scope::Other);
        self.prefix(query).filter_map(move |h| {
            let d = Dict::ALL
                .into_iter()
                .find(|d| h.mask & allowed & d.bit() != 0);
            (d.is_some() || (allowed != 0 && broad && h.public)).then_some((h.word.as_str(), d))
        })
    }

    /// At submission, prefer the typed display form. Only Turkish case-equivalent spellings
    /// can replace it; a mere fuzzy prefix is not the key of a scoped lookup.
    pub fn canonical(&self, word: &str, scope: Scope, mask: u16) -> Option<&str> {
        let key = search_key(word);
        let folded = lower(word);
        let find = |scope| {
            let allowed = dictionaries(scope, mask).fold(0, |mask, d| mask | d.bit());
            let mut same_case = None;
            for h in self.prefix(word).take_while(|h| h.key == key) {
                if h.mask & allowed == 0 && !(scope == Scope::Other && allowed != 0 && h.public) {
                    continue;
                }
                let candidate = h.word.as_str();
                if candidate == word {
                    return Some(candidate);
                }
                if same_case.is_none() && lower(candidate) == folded {
                    same_case = Some(candidate);
                }
            }
            same_case
        };
        find(scope).or_else(|| find(Scope::Other))
    }
}

const API: &str = "https://api.sozluk.gov.tr";
const SITE: &str = "https://ozel.sozluk.gov.tr";
const MAX_REPLY: u64 = 16 << 20;
const HEADERS: [(&str, &str); 7] = [
    (
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    ),
    ("Origin", SITE),
    ("Referer", "https://ozel.sozluk.gov.tr/"),
    ("Sec-Fetch-Site", "same-site"),
    ("Sec-Fetch-Mode", "cors"),
    ("Sec-Fetch-Dest", "empty"),
    ("Accept", "application/json, text/plain, */*"),
];

fn live_url(word: &str, d: Dict) -> String {
    format!(
        "{API}/{}?ara={}&searchType=web",
        d.id(),
        encode(&lower(word.trim()))
    )
}

pub fn site_url(word: &str) -> String {
    format!("{SITE}/kelime/{}", encode(&lower(word.trim())))
}

fn request(url: &str) -> ureq::Request {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(30))
        .build();
    HEADERS
        .into_iter()
        .fold(agent.get(url), |req, (k, v)| req.set(k, v))
}

/// Reads at most `max` bytes, or says the answer is larger.
pub(crate) fn read_limited(reader: impl Read, max: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err("answer exceeds the size limit".into());
    }
    Ok(bytes)
}

fn parse(json: &[u8]) -> Result<Vec<Value>, String> {
    let records: Vec<Value> = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    if !records.iter().all(Value::is_object) {
        return Err("expected an array of dictionary records".into());
    }
    Ok(records)
}

/// Why a live lookup has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveError {
    /// TDK asked us to wait (HTTP 429).
    Blocked,
    /// The request did not reach TDK, or its answer broke off.
    Unreachable(String),
    /// TDK answered, but not with a list of entries (an error status, an HTML page, an answer
    /// too large).
    Answer(String),
}

impl std::fmt::Display for LiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Blocked => f.write_str("HTTP 429"),
            Self::Unreachable(e) | Self::Answer(e) => f.write_str(e),
        }
    }
}

/// An answer's body: the entries, none for TDK's not-found shape (`{"error": …}`, which the
/// old endpoints answer), or why it is no answer.
fn reply_records(body: &[u8]) -> Result<Vec<Value>, LiveError> {
    match parse(body) {
        Ok(records) => Ok(records),
        Err(_)
            if serde_json::from_slice::<Value>(body)
                .is_ok_and(|v| v.is_object() && v.get("error").is_some()) =>
        {
            Ok(Vec::new())
        }
        Err(_) => Err(LiveError::Answer(
            "TDK answered with something that is not a list of entries".into(),
        )),
    }
}

fn read_reply(reply: ureq::Response) -> Result<Vec<u8>, LiveError> {
    let mut bytes = Vec::new();
    reply
        .into_reader()
        .take(MAX_REPLY + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| LiveError::Unreachable(e.to_string()))?;
    if bytes.len() as u64 > MAX_REPLY {
        return Err(LiveError::Answer(
            "the answer exceeds the size limit".into(),
        ));
    }
    Ok(bytes)
}

/// Sorts a request's outcome: an answer, TDK's not-found, its limit, the network, or an error.
fn classify(result: Result<ureq::Response, ureq::Error>) -> Result<Vec<Value>, LiveError> {
    match result {
        Ok(reply) => reply_records(&read_reply(reply)?),
        Err(ureq::Error::Status(429, _)) => Err(LiveError::Blocked),
        // A missing word may come as a 404 with the not-found shape.
        Err(ureq::Error::Status(404, reply)) => read_reply(reply)
            .ok()
            .and_then(|body| reply_records(&body).ok())
            .filter(Vec::is_empty)
            .ok_or_else(|| LiveError::Answer("HTTP 404".into())),
        Err(ureq::Error::Status(code, _)) => Err(LiveError::Answer(format!("HTTP {code}"))),
        Err(e) => Err(LiveError::Unreachable(e.to_string())),
    }
}

pub fn fetch(word: &str, d: Dict) -> Result<Vec<Value>, LiveError> {
    classify(request(&live_url(word, d)).call())
}

fn audio_url(code: &str) -> Option<String> {
    (!code.is_empty()
        && code.len() <= 128
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
    .then(|| format!("{API}/ses/{code}.wav"))
}

#[cfg(test)]
mod tests;
