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

/// A separate form from the fuzzy suggestion key: keep dotted and dotless i distinct and keep
/// token boundaries. Circumflexes are optional, including their decomposed Unicode form.
fn match_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            'I' if matches!(chars.peek(), Some('\u{302}' | '\u{307}')) => {
                chars.next();
                out.push('i');
            }
            'I' => out.push('ı'),
            'İ' | 'Î' | 'î' => out.push('i'),
            'Â' | 'â' => out.push('a'),
            'Û' | 'û' => out.push('u'),
            '\u{302}' => {}
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || ('\u{300}'..='\u{36f}').contains(&c)
}

fn contains_key(text: &str, key: &str) -> bool {
    if key.is_empty() {
        return false;
    }
    let text = match_key(text);
    let mut boundary = true;
    text.char_indices().any(|(i, c)| {
        let hit = boundary
            && text[i..]
                .strip_prefix(key)
                .is_some_and(|tail| !tail.starts_with(word_char));
        boundary = !word_char(c);
        hit
    })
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
            let key = match_key(w);
            records.retain(|r| {
                ["sozum", "anahtar"]
                    .iter()
                    .any(|k| contains_key(&entries::text(r, k), &key))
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
        let word = word.trim();
        let w = lower(word);
        if let Some(c) = &self.file {
            let found = c.query_row(
                "SELECT status, data, fetched FROM ozel WHERE word IN (?1, ?2) AND dictionary = ?3
                 ORDER BY word = ?2 DESC LIMIT 1",
                params![w, word, d.id()],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, String>(2)?)),
            ).optional().map_err(|e| e.to_string())?;
            if let Some((status, data, fetched)) = found {
                let records = match status.as_str() {
                    "notfound" => Vec::new(),
                    "ok" => {
                        let bytes =
                            read_limited(flate2::read::ZlibDecoder::new(&data[..]), MAX_REPLY)?;
                        parse(&bytes)?
                    }
                    _ => return Err(format!("unknown status: {status}")),
                };
                return Ok(Some(Answer::new(d, &w, records, fetched, false)));
            }
            if d.has_seed()
                && let Some(answer) = seed(c, &w, d).map_err(|e| e.to_string())?
            {
                return Ok(Some(answer));
            }
        }
        Ok(self.cached(&w, d))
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
                params![lower(word.trim()), d.id(), status, json],
            );
        }
    }

    pub fn preview(&self, word: &str, d: Dict) -> Option<String> {
        let c = self.file.as_ref()?;
        let published: Option<(String, Vec<u8>)> = c
            .query_row(
                "SELECT status, data FROM ozel WHERE word IN (?1, ?2) AND dictionary = ?3
             ORDER BY word = ?2 DESC LIMIT 1",
                params![lower(word), word, d.id()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()?;
        if let Some((status, data)) = published {
            if status != "ok" {
                return None;
            }
            let records =
                parse(&read_limited(flate2::read::ZlibDecoder::new(&data[..]), MAX_REPLY).ok()?)
                    .ok()?;
            let answer = Answer::new(d, word, records, String::new(), false);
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
    let key = match_key(word);
    let mut stmt = c.prepare_cached(
        "SELECT headword, search_text, data, fetched FROM ozel_seed WHERE dictionary = ?1",
    )?;
    let mut rows = stmt.query([d.id()])?;
    let mut records = Vec::new();
    let mut fetched = String::new();
    while let Some(row) = rows.next()? {
        let headword: &str = row.get_ref(0)?.as_str()?;
        let search = row.get_ref(1)?.as_str().unwrap_or("");
        // `search_text` is opaque publisher-supplied searchable text, not a display field.
        if (contains_key(headword, &key) || contains_key(search, &key))
            && let Ok(data) = uncompressed(row.get_ref(2)?)
            && let Ok(matches) = parse(&data)
        {
            records.extend(matches);
            let date: &str = row.get_ref(3)?.as_str().unwrap_or("");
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
}

/// Only known positive headwords are indexed. Building the index is disk-only and happens off
/// the UI thread; typing does a binary search with the same fuzzy key as GTS.
#[derive(Default)]
pub struct Index(Vec<Head>);

impl Index {
    pub fn load(path: &Path) -> rusqlite::Result<Self> {
        let c = open_file(path)?;
        let mut stmt = c.prepare(
            "SELECT word, dictionary FROM ozel WHERE status = 'ok'
             UNION ALL SELECT headword, dictionary FROM ozel_seed WHERE dictionary IN ('ads','kisi-ad')",
        )?;
        let mut rows = stmt.query([])?;
        let mut heads = std::collections::HashMap::<String, u16>::new();
        while let Some(row) = rows.next()? {
            let w: String = row.get(0)?;
            let id: &str = row.get_ref(1)?.as_str()?;
            if let Some(d) = Dict::from_id(id)
                && !w.trim().is_empty()
            {
                *heads.entry(w).or_default() |= d.bit();
            }
        }
        drop(rows);
        drop(stmt);
        drop(c);
        let mut heads: Vec<_> = heads
            .into_iter()
            .map(|(word, mask)| Head {
                key: search_key(&word),
                word,
                mask,
            })
            .collect();
        heads.sort_unstable_by(|a, b| (&a.key, &a.word).cmp(&(&b.key, &b.word)));
        Ok(Self(heads))
    }

    pub fn search(
        &self,
        query: &str,
        scope: Scope,
        mask: u16,
    ) -> impl Iterator<Item = (&str, Dict)> {
        let key = search_key(query.trim());
        let start = self.0.partition_point(|h| h.key < key);
        let allowed = dictionaries(scope, mask).fold(0, |mask, d| mask | d.bit());
        self.0[start..]
            .iter()
            .take_while(move |h| !key.is_empty() && h.key.starts_with(&key))
            .filter_map(move |h| {
                let d = Dict::ALL
                    .into_iter()
                    .find(|d| h.mask & allowed & d.bit() != 0)?;
                Some((h.word.as_str(), d))
            })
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
