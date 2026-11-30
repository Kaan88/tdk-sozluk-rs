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

mod entries;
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
}

impl Dict {
    pub const ALL: [Self; 10] = [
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
    ];
    pub const DEFAULT: u16 = ((1 << Self::ALL.len()) - 1) & !Self::Osmanlica.bit();

    pub const fn bit(self) -> u16 {
        1 << self as u8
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
        }
    }

    pub fn menu_name(self) -> &'static str {
        match self {
            Self::Etms => tl("Eren Etimolojik Sözlüğü", "Eren's Etymological Dictionary"),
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
    pub fn new(d: Dict, w: &str, mut records: Vec<Value>, fetched: String, seed: bool) -> Self {
        if d == Dict::Ads && !seed {
            let key = seed_key(w);
            records.retain(|r| {
                ["sozum", "anahtar"]
                    .iter()
                    .any(|k| contains_tokens(&seed_key(&entries::text(r, k)), &key))
            });
        }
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
}

pub fn open_file(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

impl Store {
    pub fn open(dir: &Path) -> Self {
        let file = open_file(&dir.join("ozel.sqlite")).ok();
        let cache = Connection::open(dir.join("live-cache.sqlite"))
            .ok()
            .and_then(|c| {
                c.execute_batch(
                    "CREATE TABLE IF NOT EXISTS ozel_live(
                    word TEXT, dictionary TEXT, status TEXT, json TEXT, fetched TEXT,
                    PRIMARY KEY(word, dictionary))",
                )
                .ok()?;
                Some(c)
            });
        Self { file, cache }
    }

    pub fn release_memory(&self) {
        for c in [&self.file, &self.cache].into_iter().flatten() {
            crate::dict::shrink(c);
        }
    }

    pub fn lookup(&self, word: &str, d: Dict) -> Result<Option<Answer>, String> {
        if let Some(c) = &self.file {
            if let Some(answer) = published(c, word, d)? {
                return Ok(Some(answer));
            }
            if d.has_seed()
                && let Some(answer) = seed(c, word, d).map_err(|e| e.to_string())?
            {
                return Ok(Some(answer));
            }
        }
        Ok(self.cached(word, d))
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
        Some(Answer::new(
            d,
            word,
            parse(json.as_bytes()).ok()?,
            fetched,
            false,
        ))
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
    Ok(Some(Answer::new(d, word, records, fetched, false)))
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

fn seed(c: &Connection, word: &str, d: Dict) -> rusqlite::Result<Option<Answer>> {
    let key = seed_key(word);
    if key.is_empty() {
        return Ok(None);
    }
    let mut stmt = c.prepare_cached(
        "SELECT data, fetched FROM ozel_seed WHERE dictionary = ?1
         AND instr(' ' || search_text || ' ', ?2) > 0",
    )?;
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
    Ok((!records.is_empty()).then(|| Answer::new(d, word, records, fetched, true)))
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
pub struct Index(Vec<Head>);

fn arabic_script(word: &str) -> bool {
    word.chars().any(|c| {
        c.is_alphabetic()
            && matches!(c as u32, 0x0600..=0x06ff | 0x0750..=0x077f | 0x0870..=0x089f
                | 0x08a0..=0x08ff | 0xfb50..=0xfdff | 0xfe70..=0xfefc | 0x1ee00..=0x1eeff)
    })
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
        Ok(Self(heads))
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

fn read_limited(reader: impl Read, max: u64) -> Result<Vec<u8>, String> {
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

pub fn fetch(word: &str, d: Dict) -> Result<Vec<Value>, String> {
    let reply = request(&live_url(word, d))
        .call()
        .map_err(|e| e.to_string())?;
    parse(&read_limited(reply.into_reader(), MAX_REPLY)?)
}

fn audio_url(code: &str) -> Option<String> {
    (!code.is_empty()
        && code.len() <= 128
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
    .then(|| format!("{API}/ses/{code}.wav"))
}

pub fn play(code: &str) -> Result<(), String> {
    let url = audio_url(code).ok_or("invalid audio code")?;
    let reply = request(&url).call().map_err(|e| e.to_string())?;
    let bytes = read_limited(reply.into_reader(), MAX_REPLY)?;
    if !valid_wav(&bytes) {
        return Err("not WAV audio".into());
    }
    play_wav(&bytes)
}

fn valid_wav(bytes: &[u8]) -> bool {
    if bytes.len() < 12
        || &bytes[..4] != b"RIFF"
        || &bytes[8..12] != b"WAVE"
        || u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize != bytes.len() - 8
    {
        return false;
    }
    let mut chunks = &bytes[12..];
    let (mut fmt, mut data) = (false, false);
    while let Some((head, rest)) = chunks.split_first_chunk::<8>() {
        let n = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
        let Some((body, tail)) = rest.split_at_checked(n.saturating_add(n % 2)) else {
            return false;
        };
        match &head[..4] {
            b"fmt " if n >= 16 => {
                // Standard PCM only: no legacy native codecs for remote data.
                fmt = body[..2] == [1, 0];
            }
            b"data" => data = n > 0,
            _ => {}
        }
        chunks = tail;
    }
    chunks.is_empty() && fmt && data
}

#[cfg(windows)]
fn play_wav(bytes: &[u8]) -> Result<(), String> {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn PlaySoundW(sound: *const u16, module: *const std::ffi::c_void, flags: u32) -> i32;
    }
    // SND_MEMORY | SND_NODEFAULT, synchronous: the buffer outlives playback.
    let ok = unsafe { PlaySoundW(bytes.as_ptr().cast(), std::ptr::null(), 0x0006) };
    (ok != 0)
        .then_some(())
        .ok_or_else(|| "could not play WAV audio".into())
}

#[cfg(test)]
mod tests;

#[cfg(not(windows))]
fn play_wav(bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    // afplay needs a path; aplay accepts one too. create_new keeps an existing file untouched.
    let name = format!(
        "sozluk-audio-{}-{}.wav",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let path = std::env::temp_dir().join(name);
    let mut file = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
    let written = file.write_all(bytes);
    drop(file);
    let result = written.map(|()| {
        let commands: &[&str] = if cfg!(target_os = "macos") {
            &["afplay"]
        } else {
            &["pw-play", "paplay", "aplay"]
        };
        commands.iter().any(|command| {
            std::process::Command::new(command)
                .arg(&path)
                .status()
                .is_ok_and(|s| s.success())
        })
    });
    let _ = std::fs::remove_file(path);
    if result.unwrap_or(false) {
        Ok(())
    } else {
        Err("could not play WAV audio".into())
    }
}
