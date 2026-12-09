//! The headword index (built into the program) and the full entries (TDK's own answers, kept in
//! SQLite: the crawl's `gtsy.sqlite` (TDK's `/gts-yeni`) and, until that is complete, the older
//! `gts.sqlite` (`/gts`) per word, both read-only, and this app's cache of live answers).
//!
//! Both answers' shapes become one [`Entry`] model: [`parse`] reads either, so nothing else in the
//! program knows which file a word came from, except [`Entry::legacy`] (the old shape has no
//! `seskod`, the audio code).

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;

use crate::turkish::{fold, lower, normalize, search_key};

const HEADWORDS: &str = include_str!("../data/gts-headwords.txt");

/// Headwords that end in -mak/-mek and are not verbs, so their head is no verb stem (`par` is not
/// one by `parmak`). Every -mak/-mek headword whose TDK entries name only a noun or adjective
/// type (`gtsy.sqlite`, else `gts.sqlite`, 2026-12-09), less a few verbs TDK tags `isim` by
/// mistake (`renklendirilmek`). A word that is a verb too (`ekmek`, `kaymak`, `oymak`) is not here.
const NOT_VERBS: &[&str] = &[
    "ahmak",
    "altıparmak",
    "basamak",
    "başmak",
    "başparmak",
    "başyemek",
    "beşparmak",
    "çimek",
    "çomak",
    "damak",
    "elmek",
    "güroymak",
    "hamak",
    "ırmak",
    "inhimak",
    "kaçamak",
    "kızılırmak",
    "kuymak",
    "madımak",
    "mamak",
    "mercimek",
    "parmak",
    "pomak",
    "ramak",
    "somak",
    "sumak",
    "sümek",
    "temek",
    "tutamak",
    "yamak",
    "yaşmak",
];

/// Every headword of the Güncel Türkçe Sözlük and the ways to find one.
///
/// The words are borrowed from the list built into the program, and each way to find one is
/// only the words' numbers sorted by that key: the keys are made again from the word while a
/// lookup searches, instead of kept, which held about 33 MB for three maps of copies.
pub struct Index {
    pub words: Vec<&'static str>,
    /// Word numbers sorted by [`search_key`]: prefix search by binary search.
    by_key: Vec<u32>,
    /// Word numbers sorted by [`lower`] (`Olimpiyat` finds `olimpiyat`).
    by_lower: Vec<u32>,
    /// Word numbers sorted by [`fold`] (`kağıt` finds `kâğıt`, `yeraltı` finds `yer altı` too).
    by_fold: Vec<u32>,
    /// Verb stems (`görün` for `görünmek`), for the line check's stem search.
    stems: HashSet<String>,
    pub fetched: String,
    pub multiword: usize,
}

/// The numbers of `words` sorted by `key` (and by number within a key).
fn sorted_by(words: &[&str], key: fn(&str) -> String) -> Vec<u32> {
    let mut keyed: Vec<(String, u32)> = words
        .iter()
        .enumerate()
        .map(|(i, w)| (key(w), i as u32))
        .collect();
    keyed.sort_unstable();
    keyed.into_iter().map(|(_, i)| i).collect()
}

impl Index {
    pub fn load() -> Index {
        let mut fetched = String::new();
        let mut words = Vec::new();
        for line in HEADWORDS.lines() {
            if let Some(h) = line.strip_prefix('#') {
                if let Some(at) = h.find("fetched ") {
                    fetched = h[at + 8..]
                        .split(',')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                }
                continue;
            }
            let w = line.trim();
            if !w.is_empty() {
                words.push(w);
            }
        }
        let mut stems = HashSet::new();
        let mut multiword = 0;
        for w in &words {
            if w.contains(' ') {
                multiword += 1;
            } else if let Some(s) = w.strip_suffix("mek").or_else(|| w.strip_suffix("mak"))
                && s.chars().count() >= 2
                && !NOT_VERBS.contains(&lower(w).as_str())
            {
                stems.insert(lower(s));
            }
        }
        Index {
            by_key: sorted_by(&words, search_key),
            by_lower: sorted_by(&words, lower),
            by_fold: sorted_by(&words, fold),
            words,
            stems,
            fetched,
            multiword,
        }
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    /// The numbers in `by` (sorted by `key`) whose key is `k`, in number order.
    fn equal<'a>(&self, by: &'a [u32], key: fn(&str) -> String, k: &str) -> &'a [u32] {
        let start = by.partition_point(|&i| key(self.words[i as usize]).as_str() < k);
        let n = by[start..]
            .iter()
            .take_while(|&&i| key(self.words[i as usize]) == k)
            .count();
        &by[start..start + n]
    }

    /// The headwords spelled exactly so, ignoring case.
    pub fn exact(&self, w: &str) -> Vec<&str> {
        self.equal(&self.by_lower, lower, &lower(w))
            .iter()
            .map(|&i| self.words[i as usize])
            .collect()
    }

    pub fn contains(&self, w: &str) -> bool {
        !self.equal(&self.by_lower, lower, &lower(w)).is_empty()
    }

    pub fn contains_spelling(&self, w: &str) -> bool {
        self.exact(w).contains(&w)
    }

    pub fn is_stem(&self, w: &str) -> bool {
        self.stems.contains(&lower(w))
    }

    /// Headwords that differ from `w` only by circumflex, case, spacing or hyphen (itself left
    /// out).
    pub fn variants(&self, w: &str) -> Vec<&str> {
        let l = lower(w);
        self.equal(&self.by_fold, fold, &fold(w))
            .iter()
            .map(|&i| self.words[i as usize])
            .filter(|x| lower(x) != l)
            .collect()
    }

    /// Search: the words whose folded form is the query's first, then those that start with it,
    /// shortest first, up to `limit`.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&str> {
        let query = normalize(query);
        let query = query.as_str();
        let q = search_key(query.trim());
        if q.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<u32> = Vec::new();
        let mut seen = HashSet::new();
        let same = self.equal(&self.by_fold, fold, &fold(query.trim()));
        if !same.is_empty() {
            // The spelling typed first, then the other spellings.
            let typed = lower(query.trim());
            let mut v = same.to_vec();
            v.sort_by_key(|&i| (lower(self.words[i as usize]) != typed, i));
            for &i in &v {
                if seen.insert(i) {
                    out.push(i);
                }
            }
        }
        let start = self
            .by_key
            .partition_point(|&i| search_key(self.words[i as usize]).as_str() < q.as_str());
        let mut prefixed: Vec<u32> = self.by_key[start..]
            .iter()
            .take_while(|&&i| search_key(self.words[i as usize]).starts_with(&q))
            .copied()
            .filter(|i| !seen.contains(i))
            .collect();
        // The shortest matches of all of them, not of the first ones in key order.
        let key = |&i: &u32| (self.words[i as usize].chars().count(), i);
        let room = limit.saturating_sub(out.len());
        if prefixed.len() > room {
            if room > 0 {
                prefixed.select_nth_unstable_by_key(room - 1, key);
            }
            prefixed.truncate(room);
        }
        prefixed.sort_by_key(key);
        out.extend(prefixed);
        out.truncate(limit);
        out.into_iter().map(|i| self.words[i as usize]).collect()
    }
}

// ---- entries ----------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Meaning {
    /// The tags TDK gives the meaning, the word type first.
    pub tags: Vec<String>,
    /// The text. A meaning that only points to another word has `► word` here (the old `/gts`
    /// says so itself; `/gts-yeni` has the target in `anlamReferans`).
    pub text: String,
    pub example: Option<(String, Option<String>)>,
    /// The targets of a meaning that only points to other words (`anlamReferans`), one each, so
    /// a headword with a comma stays one. Empty for the old shape, whose `► text` is one target.
    pub targets: Vec<String>,
    /// The word type of the group the meaning is in (`anlamGruplari`); empty for the old shape,
    /// which has no groups.
    pub kind: String,
    /// TDK's own synonyms and antonyms of this meaning (`/gts-yeni` only).
    pub synonyms: Vec<String>,
    pub antonyms: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub headword: String,
    pub origin: String,
    pub pronunciation: String,
    pub meanings: Vec<Meaning>,
    pub compounds: Vec<String>,
    pub idioms: Vec<String>,
    /// TDK marks the entry as a proper noun (`ozel_mi`, `ozelMi`). Its capital letter does not
    /// say so: `Acem işi` is not one.
    pub proper: bool,
    /// TDK's number of the entry (`madde_id`), as text; empty when the answer has none.
    pub id: String,
    /// The audio code (`seskod`): `https://api.sozluk.gov.tr/ses/<code>.wav`. Empty when TDK gave
    /// none, and for every entry of the old shape.
    pub audio: String,
    /// The syllables (`heceleme`) and the phonemic form (`fonemik`), when TDK has them.
    pub syllables: String,
    pub phonemic: String,
    /// The ending TDK writes after the headword (`taki`, without its dash: `ır` for `sanmak`).
    /// Empty when TDK gave none. The old shape's `on_taki`, a prefix before the headword, is
    /// set on one entry only (`(...) demek`) and is not read.
    pub suffix: String,
    /// The entry was read from the old `/gts` shape.
    pub legacy: bool,
}

/// The word types the line under the headword names.
const WORD_TYPES: [&str; 9] = [
    "isim",
    "özel isim",
    "sıfat",
    "zarf",
    "fiil",
    "zamir",
    "edat",
    "bağlaç",
    "ünlem",
];

impl Entry {
    /// The ending as TDK's site writes it after the headword and a comma: `-ır` for `sanmak`,
    /// `-p'u` for `Agop`. Empty when there is none.
    pub fn shown_suffix(&self) -> String {
        match self.suffix.as_str() {
            "" => String::new(),
            t if t.starts_with('-') => t.to_string(),
            t => format!("-{t}"),
        }
    }

    /// A tag of one of this entry's meanings as the app shows it: a proper noun's `isim` is
    /// `özel isim`. The words are TDK's and stay Turkish in either language.
    pub fn shown_tag<'a>(&self, tag: &'a str) -> &'a str {
        if self.proper && tag == "isim" {
            "özel isim"
        } else {
            tag
        }
    }

    /// The tags of one of this entry's meanings, as shown.
    pub fn tags<'a>(&self, m: &'a Meaning) -> Vec<&'a str> {
        m.tags.iter().map(|t| self.shown_tag(t)).collect()
    }

    /// The first tag of one of this entry's meanings, as shown; empty when it has none.
    pub fn first_tag<'a>(&self, m: &'a Meaning) -> &'a str {
        m.tags.first().map_or("", |t| self.shown_tag(t))
    }
}

/// The word types of the entries' meanings (each meaning's first tag), as shown, each once and in
/// the order they come.
pub fn word_types(es: &[Entry]) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for e in es {
        for m in &e.meanings {
            if m.tags
                .first()
                .is_some_and(|t| WORD_TYPES.contains(&t.as_str()))
            {
                let t = e.first_tag(m);
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
    }
    out
}

fn s(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

/// A yes-no field: `true`, `1`, `"1"`.
fn flag(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        Some(Value::String(t)) => t.trim() == "1",
        _ => false,
    }
}

/// A number TDK gives as a number or as text, as text.
fn id_text(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(t)) => t.trim().to_string(),
        _ => String::new(),
    }
}

/// The date of the answer `Store::lookup` gives: the crawl's row when it has one, else the cache's.
/// Empty when neither is dated, so a note names no upper year it cannot know.
pub fn observed_date(crawl: Option<String>, cache: Option<String>) -> String {
    crawl.or(cache).unwrap_or_default()
}

/// Keeps the entries spelled as `w` was asked, ignoring case (TDK's search ignores circumflexes, so
/// `hala` brings `hâlâ` too), unless there are none.
pub fn keep_asked(es: &mut Vec<Entry>, w: &str) {
    let l = lower(w);
    if es.iter().any(|e| lower(&e.headword) == l) {
        es.retain(|e| lower(&e.headword) == l);
    }
}

/// Whether an answer's item is in the shape of `/gts-yeni` (the old `/gts` writes `ozel_mi` and
/// `birlesikler`; the new one has the groups, `ozelMi` and `birlesikKelimeler`).
fn is_new_shape(e: &Value) -> bool {
    [
        "anlamGruplari",
        "ozelMi",
        "birlesikKelimeler",
        "lisanKodu",
        "seskod",
    ]
    .iter()
    .any(|k| e.get(k).is_some())
}

/// TDK's answer (`/gts-yeni`'s or the old `/gts`'s: a list of entries, or `{"error": …}`) as
/// entries. An empty list is an answer too: TDK has nothing under the word.
pub fn parse(json: &str) -> Option<Vec<Entry>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let list = v.as_array()?;
    Some(
        list.iter()
            .map(|e| {
                if is_new_shape(e) {
                    entry_new(e)
                } else {
                    entry_old(e)
                }
            })
            .collect(),
    )
}

/// The old `/gts` entry. Its `*_html` variants, `madde_duz`, `anlam_say`, `anlam_gor`, `font`,
/// `gosterim_tarihi`, `cesit_say`, `kelime_no` and `on_taki` are not read: the app never drew them
/// (`on_taki` is set on one entry only).
fn entry_old(e: &Value) -> Entry {
    Entry {
        headword: s(e, "madde"),
        origin: s(e, "lisan"),
        pronunciation: s(e, "telaffuz"),
        meanings: e
            .get("anlamlarListe")
            .and_then(Value::as_array)
            .map(|ms| ms.iter().map(|m| meaning(m, "")).collect())
            .unwrap_or_default(),
        compounds: s(e, "birlesikler")
            .split(',')
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect(),
        idioms: e
            .get("atasozu")
            .and_then(Value::as_array)
            .map(|a| names(a))
            .unwrap_or_default(),
        proper: s(e, "ozel_mi") == "1",
        id: id_text(e, "madde_id"),
        suffix: s(e, "taki"),
        legacy: true,
        ..Entry::default()
    }
}

/// The `/gts-yeni` entry: meanings by word type, and what the old answer had under other names
/// (`birlesikler` is the list `birlesikKelimeler`, `atasozu` is `atasozleri`, `ozel_mi` is
/// `ozelMi`, `lisan_kodu` is `lisanKodu`). The origin is `lisan` and `lisanKoken` together, as the
/// old `lisan` said them (`Arapça ḳalem`).
fn entry_new(e: &Value) -> Entry {
    let mut meanings = Vec::new();
    for g in e
        .get("anlamGruplari")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let kind = s(g, "tur");
        for m in g
            .get("anlamlar")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            meanings.push(meaning(m, &kind));
        }
    }
    // Groups with no meanings in them (or none): the same meanings, flat, each naming its own
    // word type.
    if meanings.is_empty() {
        for m in e
            .get("anlamlarListe")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            meanings.push(meaning(m, &s(m, "sozcukTuru")));
        }
    }
    let origin = [s(e, "lisan"), s(e, "lisanKoken")]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let list = |k: &str| match e.get(k) {
        Some(Value::Array(a)) => names(a),
        // The old `birlesikler` was a comma-separated string.
        Some(Value::String(t)) => t
            .split(',')
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect(),
        _ => Vec::new(),
    };
    Entry {
        headword: s(e, "madde"),
        origin,
        pronunciation: s(e, "telaffuz"),
        meanings,
        compounds: list("birlesikKelimeler"),
        idioms: list("atasozleri"),
        proper: flag(e, "ozelMi"),
        id: id_text(e, "madde_id"),
        audio: s(e, "seskod"),
        syllables: s(e, "heceleme"),
        phonemic: s(e, "fonemik"),
        suffix: s(e, "taki"),
        legacy: false,
    }
}

/// The `madde` of each item (`{madde_id, madde}`), the empty ones left out.
fn names(a: &[Value]) -> Vec<String> {
    a.iter()
        .map(|x| s(x, "madde"))
        .filter(|x| !x.is_empty())
        .collect()
}

/// One meaning of either shape. `kind` is the word type of its group (new shape).
fn meaning(m: &Value, kind: &str) -> Meaning {
    let mut tags: Vec<String> = m
        .get("ozelliklerListe")
        .and_then(Value::as_array)
        .map(|os| {
            os.iter()
                .map(|o| s(o, "tam_adi"))
                .filter(|t| !t.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if !kind.is_empty() && !tags.iter().any(|t| t == kind) {
        tags.insert(0, kind.to_string());
    }
    let mut text = s(m, "anlam");
    let mut targets = Vec::new();
    if text.is_empty() {
        // `/gts-yeni` leaves the text out of a meaning that only points to another word and names
        // the target(s) in `anlamReferans`; the old answer wrote `► target`.
        targets = m
            .get("anlamReferans")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|r| s(r, "hedef_madde"))
            .filter(|t| !t.is_empty())
            .collect();
        if !targets.is_empty() {
            text = format!("► {}", targets.join(", "));
        }
    }
    Meaning {
        tags,
        text,
        targets,
        example: m
            .get("orneklerListe")
            .and_then(Value::as_array)
            .and_then(|xs| xs.iter().find(|x| !s(x, "ornek").trim().is_empty()))
            .map(|x| {
                let author = x
                    .get("yazar")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .map(|a| s(a, "tam_adi"))
                    .filter(|a| !a.is_empty());
                (s(x, "ornek"), author)
            }),
        kind: kind.to_string(),
        synonyms: related(m.get("anlamEsAnlam")),
        antonyms: related(m.get("anlamKarsitAnlam")),
    }
}

/// TDK's synonyms or antonyms of a meaning: `{sira, deger, hedef_madde_id}` items whose `deger`
/// may carry the homograph's number (`mis (I)`), or plain words.
fn related(v: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v.and_then(Value::as_array).into_iter().flatten() {
        let word = match x {
            Value::String(t) => t.trim().to_string(),
            _ => ["deger", "madde", "kelime"]
                .iter()
                .map(|k| s(x, k))
                .find(|t| !t.is_empty())
                .unwrap_or_default(),
        };
        let word = without_number(&word);
        if !word.is_empty() && !out.iter().any(|o| o == word) {
            out.push(word.to_string());
        }
    }
    out
}

/// `mis (I)` as `mis`: a trailing Roman or Arabic homograph number in parentheses goes.
fn without_number(w: &str) -> &str {
    let w = w.trim();
    if let Some(rest) = w.strip_suffix(')')
        && let Some((head, num)) = rest.rsplit_once('(')
        && !num.is_empty()
        && num
            .chars()
            .all(|c| matches!(c, 'I' | 'V' | 'X' | '0'..='9'))
    {
        return head.trim_end();
    }
    w
}

/// What the stores know of a word.
#[derive(Clone, Debug)]
pub enum Lookup {
    Found(Vec<Entry>),
    /// TDK answered and has no entry under this form.
    NotFound,
    /// Not downloaded yet.
    Missing,
}

/// The databases, read-only: `gtsy.sqlite` (TDK's `/gts-yeni`, the crawl being redone) and the
/// older `gts.sqlite` (`/gts`, the fallback per word until the new one is complete); and this
/// app's cache of live answers (read-write).
pub struct Store {
    gtsy: Option<Connection>,
    pub gtsy_path: Option<PathBuf>,
    crawl: Option<Connection>,
    pub crawl_path: Option<PathBuf>,
    cache: Option<Connection>,
    pub cache_path: Option<PathBuf>,
}

/// SQLite frees what it can of one connection's page cache. A failure leaves the cache as it
/// was, which costs only the memory.
pub(crate) fn shrink(c: &Connection) {
    let _ = c.execute_batch("PRAGMA shrink_memory");
}

/// Unpacks a stored answer, at most [`MAX_ANSWER`] of it: a damaged or hostile row stops there,
/// not at the memory's end.
pub(crate) fn inflate(blob: &[u8]) -> Option<String> {
    let bytes = crate::ozel::read_limited(flate2::read::ZlibDecoder::new(blob), MAX_ANSWER).ok()?;
    String::from_utf8(bytes).ok()
}

/// Where a crawl database called `name` may be: `$<var>`, beside the program, in the app's data
/// folder.
fn find_db(var: &str, name: &str, data_dir: Option<&Path>) -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var(var) {
        c.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.parent()
    {
        c.push(d.join(name));
    }
    if let Some(d) = data_dir {
        c.push(d.join(name));
    }
    c.into_iter().find(|p| p.is_file())
}

/// Where the crawl's old `gts.sqlite` may be: `$SOZLUK_DB`, beside the program, in the app's data
/// folder.
pub fn find_crawl_db(data_dir: Option<&Path>) -> Option<PathBuf> {
    find_db("SOZLUK_DB", "gts.sqlite", data_dir)
}

/// Where `gtsy.sqlite` may be: `$SOZLUK_GTSY_DB`, beside the program, in the app's data folder.
pub fn find_gtsy_db(data_dir: Option<&Path>) -> Option<PathBuf> {
    find_db("SOZLUK_GTSY_DB", "gtsy.sqlite", data_dir)
}

fn open_read_only(path: &Option<PathBuf>) -> Option<Connection> {
    Connection::open_with_flags(
        path.as_ref()?,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()
}

/// What a store row says: the entries, or that TDK has none.
enum Got {
    Found(Vec<Entry>),
    NotFound,
}

/// A row (status, answer) as entries asked for `w`. An `ok` row with nothing readable says
/// nothing.
fn read_row(row: Option<(String, Option<String>)>, w: &str) -> Option<Got> {
    match row? {
        (status, Some(json)) if status == "ok" => {
            let mut es = parse(&json).filter(|es| !es.is_empty())?;
            keep_asked(&mut es, w);
            Some(Got::Found(es))
        }
        (status, _) if status == "notfound" => Some(Got::NotFound),
        _ => None,
    }
}

/// Whether the old file is given up in `dir`, for the new file the store will open (`gtsy`): the
/// data folder's own is complete and reads. The record describes that file: another one (the
/// environment's, the one beside the program) leaves the old file in use.
fn old_is_retired_for(gtsy: Option<&Path>, dir: &Path) -> bool {
    gtsy == Some(dir.join("gtsy.sqlite").as_path()) && crate::download::old_is_retired(dir)
}

impl Store {
    pub fn open(data_dir: Option<&Path>) -> Store {
        // With the new file complete and readable, the old one is not a fallback any more,
        // wherever it is. The record describes the data folder's file: another one (the
        // environment's, the one beside the program) leaves the old file in use.
        let gtsy = find_gtsy_db(data_dir);
        let retired = data_dir.is_some_and(|d| old_is_retired_for(gtsy.as_deref(), d));
        Store::open_at(
            gtsy,
            find_crawl_db(data_dir).filter(|_| !retired),
            data_dir.map(|d| d.join("live-cache.sqlite")),
        )
    }

    /// A store over these files.
    pub fn open_at(
        gtsy_path: Option<PathBuf>,
        crawl_path: Option<PathBuf>,
        cache_path: Option<PathBuf>,
    ) -> Store {
        let gtsy = open_read_only(&gtsy_path);
        let crawl = open_read_only(&crawl_path);
        let cache = cache_path.as_ref().and_then(|p| {
            let _ = std::fs::create_dir_all(p.parent()?);
            let c = Connection::open(p).ok()?;
            // `gts` holds the answers of the old endpoint (kept working); `gtsy` the new one's.
            c.execute_batch(
                "CREATE TABLE IF NOT EXISTS gts(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT);
                 CREATE TABLE IF NOT EXISTS gtsy(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT)",
            )
            .ok()?;
            Some(c)
        });
        Store {
            gtsy,
            gtsy_path,
            crawl,
            crawl_path,
            cache,
            cache_path,
        }
    }

    /// A store over given connections, for the offline release gate and the tests.
    #[cfg(test)]
    pub(crate) fn from_connections(
        gtsy: Option<Connection>,
        crawl: Option<Connection>,
        cache: Option<Connection>,
    ) -> Store {
        Store {
            gtsy,
            gtsy_path: None,
            crawl,
            crawl_path: None,
            cache,
            cache_path: None,
        }
    }

    /// A store with nothing open: what the app holds while it replaces a database, which
    /// Windows does not let it rename while a connection has it open.
    pub fn closed() -> Store {
        Store {
            gtsy: None,
            gtsy_path: None,
            crawl: None,
            crawl_path: None,
            cache: None,
            cache_path: None,
        }
    }

    /// Gives back the page caches of the databases, for a window that is out of sight. The
    /// next lookup reads its pages again.
    pub fn release_memory(&self) {
        for c in [&self.gtsy, &self.crawl, &self.cache].into_iter().flatten() {
            shrink(c);
        }
    }

    /// Whether an offline dictionary (either file) is open.
    pub fn has_crawl(&self) -> bool {
        self.gtsy.is_some() || self.crawl.is_some()
    }

    /// The file the Database tab names: the new one when there is one.
    pub fn crawl_file(&self) -> Option<&PathBuf> {
        self.gtsy_path.as_ref().or(self.crawl_path.as_ref())
    }

    /// One row of a crawl table or the cache: (status, the answer's text). The crawl's answers
    /// are zlib blobs; the cache's are text.
    fn in_db(
        c: Option<&Connection>,
        table: &str,
        column: &str,
        w: &str,
    ) -> Option<(String, Option<String>)> {
        use rusqlite::types::ValueRef;
        let c = c?;
        c.query_row(
            &format!("SELECT status, {column} FROM {table} WHERE word = ?1"),
            [w],
            |r| {
                let text = match r.get_ref(1)? {
                    ValueRef::Blob(b) => inflate(b),
                    ValueRef::Text(t) => String::from_utf8(t.to_vec()).ok(),
                    _ => None,
                };
                Ok((r.get::<_, String>(0)?, text))
            },
        )
        .optional()
        .ok()?
    }

    /// The entries for one headword. TDK's search ignores circumflexes, so `hala` brings `hâlâ`
    /// too: only the entries spelled as asked are kept, unless none are.
    ///
    /// The word is looked for in `gtsy.sqlite`, then in the old `gts.sqlite`, then in the cache of
    /// live answers (the new endpoint's, then the old one's). The first that has entries wins, so a
    /// word the new file does not have yet is still answered from the old one; a word no file has
    /// entries for but one says TDK has none is not found.
    pub fn lookup(&self, w: &str) -> Lookup {
        let mut none = false;
        let rows = [
            Store::in_db(self.gtsy.as_ref(), "gtsy", "data", w),
            Store::in_db(self.crawl.as_ref(), "gts", "data", w),
            Store::in_db(self.cache.as_ref(), "gtsy", "json", w),
            Store::in_db(self.cache.as_ref(), "gts", "json", w),
        ];
        for row in rows {
            match read_row(row, w) {
                Some(Got::Found(es)) => return Lookup::Found(es),
                Some(Got::NotFound) => none = true,
                None => {}
            }
        }
        if none {
            Lookup::NotFound
        } else {
            Lookup::Missing
        }
    }

    /// Date of the complete answer used for history notes: the one `lookup` shows, which is the
    /// crawl's when both databases have the word.
    pub fn observed_at(&self, word: &str) -> String {
        // The sources in the order `lookup` reads them; the first that has entries is the answer.
        let sources = [
            (self.gtsy.as_ref(), "gtsy", "data"),
            (self.crawl.as_ref(), "gts", "data"),
            (self.cache.as_ref(), "gtsy", "json"),
            (self.cache.as_ref(), "gts", "json"),
        ];
        for (db, table, column) in sources {
            let row = Store::in_db(db, table, column, word);
            if !matches!(read_row(row, word), Some(Got::Found(_))) {
                continue;
            }
            // A file without a date leaves the note with no upper year, not a wrong one.
            let fetched = db.and_then(|c| {
                c.query_row(
                    &format!("SELECT fetched FROM {table} WHERE word = ?1"),
                    [word],
                    |r| r.get::<_, String>(0),
                )
                .ok()
            });
            return observed_date(fetched, None);
        }
        String::new()
    }

    /// Keeps a live answer of `/gts-yeni` (`None`: TDK has nothing under the word).
    pub fn remember(&self, w: &str, json: Option<&str>) {
        if let Some(c) = &self.cache {
            let (status, json) = match json {
                Some(j) if parse(j).is_some_and(|es| !es.is_empty()) => ("ok", Some(j)),
                _ => ("notfound", None),
            };
            let _ = c.execute(
                "INSERT OR REPLACE INTO gtsy VALUES (?1, ?2, ?3, datetime('now'))",
                rusqlite::params![w, status, json],
            );
        }
    }

    /// Counts in a crawl database: (found, not found, to retry).
    fn counts_of(c: &Connection, table: &str) -> Option<(u64, u64, u64)> {
        let mut st = c
            .prepare(&format!(
                "SELECT status, COUNT(*) FROM {table} GROUP BY status"
            ))
            .ok()?;
        let mut out = (0, 0, 0);
        let rows = st
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
            })
            .ok()?;
        for (s, n) in rows.flatten() {
            match s.as_str() {
                "ok" => out.0 = n,
                "notfound" => out.1 = n,
                _ => out.2 += n,
            }
        }
        Some(out)
    }

    /// Counts of the offline dictionary: the old file's while it is there (it answers every word
    /// until the new one is complete), else the new one's: (found, not found, to retry).
    pub fn crawl_counts(&self) -> Option<(u64, u64, u64)> {
        match (&self.crawl, &self.gtsy) {
            (Some(c), _) => Store::counts_of(c, "gts"),
            (None, Some(g)) => Store::counts_of(g, "gtsy"),
            _ => None,
        }
    }

    /// Counts in `gtsy.sqlite`.
    pub fn gtsy_counts(&self) -> Option<(u64, u64, u64)> {
        Store::counts_of(self.gtsy.as_ref()?, "gtsy")
    }

    pub fn cache_count(&self) -> u64 {
        self.cache
            .as_ref()
            .and_then(|c| {
                c.query_row(
                    "SELECT (SELECT COUNT(*) FROM gts) + (SELECT COUNT(*) FROM gtsy)",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .ok()
                .map(|n| n.max(0) as u64)
            })
            .unwrap_or(0)
    }
}

// ---- the speaker -------------------------------------------------------------------------------

/// What a click on an entry's speaker does.
#[derive(Debug, PartialEq, Eq)]
pub enum Click {
    /// Play this code.
    Play(String),
    /// Ask `/gts-yeni` for the word (the entry is of the old file and has no code yet).
    Ask,
    /// The request for this word is on its way, or TDK has no recording: nothing to do.
    Nothing,
    /// The live endpoint asked to be left alone for a while.
    Wait,
}

/// The audio codes the speaker buttons know, and the words whose answer is awaited. A request is
/// made only for a click, once per word (`ali` and `Ali` are one answer), and not while the
/// live endpoint's block lasts.
#[derive(Default)]
pub struct AudioDesk {
    /// TDK's number of an entry → its `seskod` (empty: TDK has none).
    codes: HashMap<String, String>,
    asking: HashSet<String>,
}

impl AudioDesk {
    /// Whether the speaker of an entry is shown: when TDK gave a code, or, for an entry of the old
    /// file (which has none), until an answer said TDK has none.
    pub fn shown(&self, e: &Entry) -> bool {
        !e.audio.is_empty()
            || (e.legacy && !e.id.is_empty() && self.codes.get(&e.id).is_none_or(|c| !c.is_empty()))
    }

    pub fn click(&mut self, word: &str, e: &Entry, blocked: bool) -> Click {
        let known = if e.audio.is_empty() {
            self.codes.get(&e.id).cloned()
        } else {
            Some(e.audio.clone())
        };
        match known {
            Some(code) if !code.is_empty() => Click::Play(code),
            Some(_) => Click::Nothing,
            None if blocked => Click::Wait,
            None if self.asking.insert(word.to_string()) => Click::Ask,
            None => Click::Nothing,
        }
    }

    /// The answer to the request for `word`, clicked from entry `id`: the code to play, `None`
    /// when the answer has no such entry or it has no recording (the speaker goes then; the caller
    /// says so).
    pub fn answer(&mut self, word: &str, id: &str, entries: &[Entry]) -> Option<String> {
        self.asking.remove(word);
        for e in entries {
            self.codes.insert(e.id.clone(), e.audio.clone());
        }
        let code = self.codes.entry(id.to_string()).or_default();
        (!code.is_empty()).then(|| code.clone())
    }

    /// The request for `word` failed.
    pub fn failed(&mut self, word: &str) {
        self.asking.remove(word);
    }
}

// ---- the live endpoint ------------------------------------------------------------------------

/// TDK's API.
pub const API: &str = "https://api.sozluk.gov.tr";

/// What the site's own page sends, which the API answers (and nothing less): the contract's
/// headers, for `/gts-yeni` and for `/ses/` alike.
pub const BROWSER_HEADERS: [(&str, &str); 7] = [
    (
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    ),
    ("Origin", "https://sozluk.gov.tr"),
    ("Referer", "https://sozluk.gov.tr/"),
    ("Sec-Fetch-Site", "same-site"),
    ("Sec-Fetch-Mode", "cors"),
    ("Sec-Fetch-Dest", "empty"),
    ("Accept", "application/json, text/plain, */*"),
];

/// A request to TDK's API with the site's headers. Not followed to another address.
pub fn request(url: &str) -> ureq::Request {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(std::time::Duration::from_secs(20))
        .build();
    BROWSER_HEADERS
        .into_iter()
        .fold(agent.get(url), |req, (k, v)| req.set(k, v))
}

/// The most a live answer may be.
const MAX_ANSWER: u64 = 16 << 20;

/// One live request to `/gts-yeni` (blocking; run it on a worker): the answer's text, or `None`
/// when TDK has nothing under the word (the empty list).
pub fn fetch_live(w: &str) -> Result<Option<String>, String> {
    match request(&live_url(w)).call() {
        Ok(r) => {
            let mut body = String::new();
            r.into_reader()
                .take(MAX_ANSWER + 1)
                .read_to_string(&mut body)
                .map_err(|e| e.to_string())?;
            if body.len() as u64 > MAX_ANSWER {
                return Err("the answer is larger than expected".into());
            }
            answer_of(&body)
        }
        Err(ureq::Error::Status(code, _)) => Err(format!("HTTP {code}")),
        Err(e) => Err(e.to_string()),
    }
}

/// A live answer's text: the answer, or `None` for the empty list (and for the old endpoint's
/// `{"error": …}`, should the new one ever say it so); anything else is no answer.
fn answer_of(body: &str) -> Result<Option<String>, String> {
    match parse(body) {
        Some(es) if es.is_empty() => Ok(None),
        Some(_) => Ok(Some(body.to_string())),
        None if serde_json::from_str::<Value>(body).is_ok_and(|v| v.get("error").is_some()) => {
            Ok(None)
        }
        None => Err("sozluk.gov.tr answered with something that is not a list".into()),
    }
}

/// The request for a word. TDK finds "buzul çağı" but not "Buzul Çağı", so the word goes in
/// Turkish lower case (the answer is kept under the word as asked, and the lookup's filter ignores
/// case).
pub fn live_url(w: &str) -> String {
    format!("{API}/gts-yeni?ara={}", encode(&lower(w)))
}

pub(crate) fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_keeps_shortest_of_all_prefix_matches() {
        let ix = Index::load();
        let got = ix.search("k", 60);
        assert_eq!(got.len(), 60);
        let min = ix
            .words
            .iter()
            .filter(|w| search_key(w).starts_with('k'))
            .map(|w| w.chars().count())
            .min()
            .unwrap();
        assert_eq!(got[0].chars().count(), min);
        assert!(
            got.windows(2)
                .all(|w| w[0].chars().count() <= w[1].chars().count())
        );
        assert!(got.contains(&"ki") || got.contains(&"ke"));
    }

    #[test]
    fn index_finds_variants() {
        let ix = Index::load();
        assert!(ix.len() > 80_000);
        assert!(ix.contains("akılalmaz"));
        assert_eq!(ix.variants("kağıt"), vec!["kâğıt"]);
        assert!(ix.variants("yeraltı").contains(&"yer altı"));
        assert_eq!(ix.search("yeraltı", 5)[0], "yeraltı");
        assert!(ix.search("kağıt", 3).contains(&"kâğıt"));
        assert_eq!(ix.search("kagit", 3)[0], "kâğıt");
        assert!(ix.is_stem("görün"));
    }

    #[test]
    fn a_noun_in_mak_or_mek_gives_no_verb_stem() {
        let ix = Index::load();
        for w in ["par", "basa", "tuta", "mercimek", "ır", "dam", "ya"] {
            assert!(!ix.is_stem(w), "{w}");
        }
        // A verb of the same spelling keeps its stem: yamak is a noun, but not ekmek or kaymak.
        for w in ["ek", "kay", "oy", "gel", "tut", "bas"] {
            assert!(ix.is_stem(w), "{w}");
        }
    }

    #[test]
    fn a_decomposed_or_dotted_query_is_found() {
        let ix = Index::load();
        assert!(ix.search("ka\u{302}g\u{306}ıt", 3).contains(&"kâğıt"));
        assert!(ix.search("i\u{307}stanbul", 3).contains(&"İstanbul"));
        assert!(
            ix.search(&"İSTANBUL".to_lowercase(), 3)
                .contains(&"İstanbul")
        );
    }

    #[test]
    fn a_store_that_gave_its_memory_back_still_looks_words_up() {
        let dir = std::env::temp_dir().join(format!("sozluk-shrink-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(Some(&dir));
        store.remember("anka", Some(r#"[{"madde":"anka"}]"#));
        store.release_memory();
        assert!(matches!(store.lookup("anka"), Lookup::Found(_)));
        assert_eq!(store.cache_count(), 1);
        // A store with nothing open has nothing to give back.
        Store::closed().release_memory();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_entry() {
        let json = r#"[{"madde":"yeraltı","lisan":"","telaffuz":"ye'raltı","birlesikler":"yeraltı dünyası",
            "anlamlarListe":[{"anlam":"Gizli ve yasa dışı","ozelliklerListe":[{"tam_adi":"sıfat"},{"tam_adi":"mecaz"}],
            "orneklerListe":[{"ornek":"Yeraltı faaliyet.","yazar":[]}]},{"anlam":"Alışılmışın dışında olan, aykırı olan"}]}]"#;
        let es = parse(json).unwrap();
        assert_eq!(es[0].meanings.len(), 2);
        assert_eq!(es[0].meanings[0].tags, vec!["sıfat", "mecaz"]);
        assert_eq!(es[0].compounds, vec!["yeraltı dünyası"]);
        assert!(parse(r#"{"error":"Sonuç bulunamadı"}"#).is_none());
        assert_eq!(encode("şu an"), "%C5%9Fu%20an");
    }

    #[test]
    fn only_ozel_mi_one_makes_an_entry_a_proper_noun() {
        let json = r#"[{"madde":"Anka","ozel_mi":"1"},{"madde":"Acem işi","ozel_mi":"0"},
            {"madde":"Ankara"},{"madde":"Abana","ozel_mi":null},{"madde":"Abaza","ozel_mi":"evet"}]"#;
        let proper: Vec<bool> = parse(json).unwrap().iter().map(|e| e.proper).collect();
        assert_eq!(proper, [true, false, false, false, false]);
    }

    #[test]
    fn a_proper_nouns_isim_is_shown_as_ozel_isim_and_a_common_ones_is_not() {
        let json = r#"[{"madde":"ali","ozel_mi":"0","anlamlarListe":[
              {"anlam":"a","ozelliklerListe":[{"tam_adi":"sıfat"},{"tam_adi":"eskimiş"}]},
              {"anlam":"b","ozelliklerListe":[{"tam_adi":"isim"}]}]},
            {"madde":"Ali","ozel_mi":"1","anlamlarListe":[
              {"anlam":"c","ozelliklerListe":[{"tam_adi":"isim"},{"tam_adi":"din bilimi"}]},
              {"anlam":"d","ozelliklerListe":[{"tam_adi":"sıfat"}]},
              {"anlam":"e"}]}]"#;
        let es = parse(json).unwrap();
        let (common, proper) = (&es[0], &es[1]);
        assert_eq!(common.tags(&common.meanings[1]), ["isim"]);
        assert_eq!(common.first_tag(&common.meanings[1]), "isim");
        assert_eq!(
            proper.tags(&proper.meanings[0]),
            ["özel isim", "din bilimi"]
        );
        assert_eq!(proper.first_tag(&proper.meanings[0]), "özel isim");
        assert_eq!(proper.tags(&proper.meanings[1]), ["sıfat"]);
        assert!(proper.tags(&proper.meanings[2]).is_empty());
        assert_eq!(proper.first_tag(&proper.meanings[2]), "");
        // The line under the headword.
        assert_eq!(word_types(&es), ["sıfat", "isim", "özel isim"]);
        assert_eq!(word_types(&es[1..]), ["özel isim", "sıfat"]);
    }

    #[test]
    fn a_live_request_is_in_turkish_lower_case() {
        assert_eq!(
            live_url("Buzul Çağı"),
            "https://api.sozluk.gov.tr/gts-yeni?ara=buzul%20%C3%A7a%C4%9F%C4%B1"
        );
        assert_eq!(
            live_url("IŞIK İKİ"),
            "https://api.sozluk.gov.tr/gts-yeni?ara=%C4%B1%C5%9F%C4%B1k%20iki"
        );
    }

    #[test]
    fn a_live_request_carries_the_contracts_headers_and_is_not_sent_by_the_test() {
        let req = request(&live_url("kalem"));
        assert_eq!(req.url(), "https://api.sozluk.gov.tr/gts-yeni?ara=kalem");
        assert_eq!(req.method(), "GET");
        for (k, v) in [
            ("Origin", "https://sozluk.gov.tr"),
            ("Referer", "https://sozluk.gov.tr/"),
            ("Sec-Fetch-Site", "same-site"),
            ("Sec-Fetch-Mode", "cors"),
            ("Sec-Fetch-Dest", "empty"),
            ("Accept", "application/json, text/plain, */*"),
        ] {
            assert_eq!(req.header(k), Some(v), "{k}");
        }
        assert!(
            req.header("User-Agent")
                .unwrap()
                .starts_with("Mozilla/5.0 (")
        );
    }

    #[test]
    fn a_live_answer_is_a_list_and_an_empty_one_means_tdk_has_nothing() {
        assert_eq!(answer_of("[]"), Ok(None));
        assert_eq!(answer_of(r#"{"error":"Sonuç bulunamadı"}"#), Ok(None));
        let one = r#"[{"madde":"anka","ozelMi":false}]"#;
        assert_eq!(answer_of(one), Ok(Some(one.to_string())));
        assert!(answer_of("<html>busy</html>").is_err());
        assert!(answer_of(r#"{"x":1}"#).is_err());
    }

    // ---- gts-yeni -------------------------------------------------------------------------

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sozluk-dict-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A store over copies of the real samples: `gtsy.sqlite` (kalem, ali, kaç as `[]`) and the
    /// old file's rows for kalem, ali, kaç and ev.
    fn sample_store(dir: &Path, new: bool, old: bool) -> Store {
        let gtsy = dir.join("gtsy.sqlite");
        let gts = dir.join("gts.sqlite");
        std::fs::copy(fixture("gtsy-sample.sqlite"), &gtsy).unwrap();
        std::fs::copy(fixture("gts-sample.sqlite"), &gts).unwrap();
        Store::open_at(
            new.then_some(gtsy),
            old.then_some(gts),
            Some(dir.join("live-cache.sqlite")),
        )
    }

    fn found(l: Lookup) -> Vec<Entry> {
        match l {
            Lookup::Found(es) => es,
            other => panic!("expected entries, got {other:?}"),
        }
    }

    fn old_entries(word: &str) -> Vec<Entry> {
        let dir = temp(&format!("old-{word}"));
        let es = found(sample_store(&dir, false, true).lookup(word));
        let _ = std::fs::remove_dir_all(dir);
        es
    }

    #[test]
    fn the_new_kalem_reads_like_the_old_one_and_has_more() {
        let dir = temp("kalem");
        let es = found(sample_store(&dir, true, false).lookup("kalem"));
        let old = &old_entries("kalem")[0];
        let new = &es[0];
        assert_eq!(es.len(), 1);
        assert!(!new.legacy && old.legacy);
        assert_eq!(new.headword, "kalem");
        // `lisan` and `lisanKoken` are what the old `lisan` said as one.
        assert_eq!(new.origin, "Arapça ḳalem");
        assert_eq!(new.origin, old.origin);
        assert_eq!(new.id, "37625");
        assert_eq!(new.id, old.id);
        assert_eq!(new.audio, "k0682");
        assert_eq!(old.audio, "");
        // The meanings, in the old order, with the same words (the new ones end in a full stop).
        assert_eq!(new.meanings.len(), 9);
        assert_eq!(old.meanings.len(), 9);
        for (n, o) in new.meanings.iter().zip(&old.meanings) {
            assert_eq!(n.text.trim_end_matches('.'), o.text, "{o:?}");
            // (TDK lists a meaning's examples in another order now: only the first differs.)
            assert_eq!(n.example.is_some(), o.example.is_some());
        }
        // The meaning that only points elsewhere is `► target` as before.
        assert_eq!(new.meanings[5].text, "► yazar");
        assert_eq!(new.meanings[5].tags, ["isim", "mecaz"]);
        // Grouped by word type.
        let kinds: Vec<&str> = new.meanings.iter().map(|m| m.kind.as_str()).collect();
        assert_eq!(kinds[..8], ["isim"; 8]);
        assert_eq!(kinds[8], "sıfat");
        assert!(old.meanings.iter().all(|m| m.kind.is_empty()));
        assert_eq!(word_types(&es), ["isim", "sıfat"]);
        // The lists: birlesikKelimeler and atasozleri against birlesikler and atasozu.
        let mut a = new.compounds.clone();
        let mut b = old.compounds.clone();
        a.sort();
        b.sort();
        assert_eq!(a, b);
        assert_eq!(new.compounds.len(), 42);
        assert!(new.compounds.contains(&"kalem açacağı".to_string()));
        assert_eq!(new.idioms, old.idioms);
        assert_eq!(new.idioms.len(), 12);
        assert!(!new.proper);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ali_and_ali_stay_two_entries_one_a_proper_noun() {
        let dir = temp("ali");
        let es = found(sample_store(&dir, true, false).lookup("ali"));
        let old = old_entries("ali");
        assert_eq!(es.len(), 2);
        assert_eq!(
            es.iter().map(|e| e.headword.as_str()).collect::<Vec<_>>(),
            ["ali", "Ali"]
        );
        let (common, proper) = (&es[0], &es[1]);
        assert!(!common.proper && proper.proper);
        assert_eq!((common.id.as_str(), proper.id.as_str()), ("8668", "8667"));
        assert_eq!(
            (common.audio.as_str(), proper.audio.as_str()),
            ("a2502", "a2501")
        );
        assert_eq!(common.pronunciation, "a:li:");
        assert_eq!(common.pronunciation, old[0].pronunciation);
        assert_eq!(common.origin, old[0].origin);
        assert_eq!(proper.origin, old[1].origin);
        // The two meanings of `ali` have no text, only their targets.
        let texts: Vec<&str> = common.meanings.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["► yüce", "► yüksek"]);
        let old_texts: Vec<&str> = old[0].meanings.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, old_texts);
        assert_eq!(common.compounds, ["Babıali", "zatıalileri", "zatıaliniz"]);
        assert_eq!(common.compounds, old[0].compounds);
        // TDK's own word type for the proper noun is already `özel isim`; the line names it.
        assert_eq!(proper.meanings[0].kind, "özel isim");
        assert_eq!(proper.first_tag(&proper.meanings[0]), "özel isim");
        assert_eq!(proper.tags(&proper.meanings[0]), ["özel isim"]);
        assert_eq!(word_types(&es), ["sıfat", "özel isim"]);
        assert_eq!(word_types(&old), ["sıfat", "özel isim"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn kac_is_an_empty_list_in_the_new_file_and_the_old_file_answers_it() {
        let dir = temp("kac");
        // The new file alone: TDK's `/gts-yeni` has nothing under it.
        let only_new = sample_store(&dir, true, false);
        assert!(matches!(only_new.lookup("kaç"), Lookup::NotFound));
        assert_eq!(parse("[]").unwrap().len(), 0);
        drop(only_new);
        // With the old file still there, the word it has stays answerable.
        let both = sample_store(&dir, true, true);
        let es = found(both.lookup("kaç"));
        assert!(es[0].legacy);
        drop(both);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_word_is_read_from_the_new_file_when_it_is_there_else_from_the_old_one() {
        let dir = temp("fallback");
        let store = sample_store(&dir, true, true);
        let kalem = found(store.lookup("kalem"));
        assert!(!kalem[0].legacy && !kalem[0].audio.is_empty());
        let ali = found(store.lookup("ali"));
        assert!(ali.iter().all(|e| !e.legacy));
        // `ev` is only in the old file: still answered, in the same model.
        let ev = found(store.lookup("ev"));
        assert!(ev[0].legacy && ev[0].audio.is_empty());
        assert!(!ev[0].meanings.is_empty() && !ev[0].meanings[0].text.is_empty());
        assert_eq!(ev[0].meanings[0].kind, "");
        assert!(!ev[0].meanings[0].tags.is_empty());
        // In neither: not downloaded.
        assert!(matches!(store.lookup("zzzz"), Lookup::Missing));
        // Without the old file the same word is simply not there.
        drop(store);
        assert!(matches!(
            sample_store(&dir, true, false).lookup("ev"),
            Lookup::Missing
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn live_answers_are_kept_in_the_new_shape_and_old_cached_answers_still_work() {
        let dir = temp("cache");
        let store = Store::open_at(None, None, Some(dir.join("live-cache.sqlite")));
        let json = std::fs::read_to_string(fixture("gts-yeni-guzel.json")).unwrap();
        assert!(matches!(store.lookup("güzel"), Lookup::Missing));
        store.remember("güzel", Some(&json));
        let es = found(store.lookup("güzel"));
        assert!(!es[0].legacy);
        assert_eq!(es[0].audio, "g2739");
        // An empty list is kept as "TDK has nothing".
        store.remember("kaç", None);
        assert!(matches!(store.lookup("kaç"), Lookup::NotFound));
        store.remember("boş", Some("[]"));
        assert!(matches!(store.lookup("boş"), Lookup::NotFound));
        // What the old endpoint cached before keeps working.
        let c = Connection::open(dir.join("live-cache.sqlite")).unwrap();
        c.execute(
            "INSERT INTO gts VALUES ('anka', 'ok', ?1, 'x')",
            [r#"[{"madde":"anka","ozel_mi":"1","birlesikler":"a, b"}]"#],
        )
        .unwrap();
        c.execute("INSERT INTO gts VALUES ('eski', 'notfound', NULL, 'x')", [])
            .unwrap();
        drop(c);
        let anka = found(store.lookup("anka"));
        assert!(anka[0].legacy && anka[0].proper);
        assert_eq!(anka[0].compounds, ["a", "b"]);
        assert!(matches!(store.lookup("eski"), Lookup::NotFound));
        assert_eq!(store.cache_count(), 5);
        drop(store);
        // An old cache file without the new table gets it when opened.
        let old = dir.join("old-cache.sqlite");
        let c = Connection::open(&old).unwrap();
        c.execute_batch(
            "CREATE TABLE gts(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT)",
        )
        .unwrap();
        drop(c);
        let again = Store::open_at(None, None, Some(old));
        again.remember("x", Some(r#"[{"madde":"x","seskod":"x1"}]"#));
        assert_eq!(found(again.lookup("x"))[0].audio, "x1");
        drop(again);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_example_is_the_first_one_with_text() {
        let one = |list: &str| {
            let json = format!(
                r#"[{{"madde":"aba","anlamlarListe":[{{"anlam":"x","orneklerListe":{list}}}]}}]"#
            );
            parse(&json).unwrap()[0].meanings[0].example.clone()
        };
        assert_eq!(
            one(
                r#"[{"ornek":"","yazar_id":"0"},{"ornek":" ","yazar":[]},{"ornek":"Otuz senedir.","yazar":[{"tam_adi":"Ö. S."}]}]"#
            ),
            Some(("Otuz senedir.".to_string(), Some("Ö. S.".to_string())))
        );
        assert_eq!(one(r#"[{"ornek":""},{"ornek":null}]"#), None);
    }

    #[test]
    fn the_suffix_is_read_from_either_shape_and_shown_with_its_dash() {
        // As TDK has them: `sanmak` in the old shape, `Agop` in the new one.
        let old = &parse(r#"[{"madde":"sanmak","on_taki":null,"taki":"ır","anlamlarListe":[]}]"#)
            .unwrap()[0];
        assert!(old.legacy);
        assert_eq!(old.suffix, "ır");
        assert_eq!(old.shown_suffix(), "-ır");
        let new =
            &parse(r#"[{"madde":"Agop","taki":"p'u","seskod":"","anlamGruplari":[]}]"#).unwrap()[0];
        assert!(!new.legacy);
        assert_eq!(new.shown_suffix(), "-p'u");
        let dashed = Entry {
            suffix: "-ğı".into(),
            ..Entry::default()
        };
        assert_eq!(dashed.shown_suffix(), "-ğı");
    }

    #[test]
    fn every_renamed_or_dropped_field_is_read_from_its_new_name() {
        let json = r#"[{"madde":"Ankara","madde_id":5,"lisan":"Türkçe","lisanKoken":"x","lisanKodu":3,
            "telaffuz":"an'kara","heceleme":"an-ka-ra","fonemik":"/ankara/","ozelMi":true,
            "cogulMu":false,"egikMi":false,"taki":null,"seskod":"a1",
            "birlesikKelimeler":[{"madde_id":1,"madde":"Ankara keçisi"},{"madde_id":2,"madde":""}],
            "atasozleri":[{"madde_id":3,"madde":"Ankara'nın taşı"}],
            "anlamlarListe":[{"anlam":"Başkent","sozcukTuru":"isim","ozelliklerListe":[],
              "anlamEsAnlam":[{"sira":1,"deger":"merkez (II)","hedef_madde_id":9},"şehir"],
              "anlamKarsitAnlam":[{"deger":"taşra"}],
              "orneklerListe":[{"ornek":"Ankara'ya gitti.","yazar":[{"tam_adi":"A. B."}]}]}]}]"#;
        let e = &parse(json).unwrap()[0];
        assert_eq!(e.headword, "Ankara");
        assert_eq!(e.origin, "Türkçe x");
        assert_eq!(e.pronunciation, "an'kara");
        assert_eq!(e.syllables, "an-ka-ra");
        assert_eq!(e.phonemic, "/ankara/");
        assert!(e.proper);
        assert_eq!(e.id, "5");
        assert_eq!(e.audio, "a1");
        assert_eq!(e.suffix, "");
        assert_eq!(e.shown_suffix(), "");
        assert!(!e.legacy);
        assert_eq!(e.compounds, ["Ankara keçisi"]);
        assert_eq!(e.idioms, ["Ankara'nın taşı"]);
        // Without groups, each meaning names its own word type; one the tags lack is put first.
        let m = &e.meanings[0];
        assert_eq!(m.kind, "isim");
        assert_eq!(m.tags, ["isim"]);
        assert_eq!(m.synonyms, ["merkez", "şehir"]);
        assert_eq!(m.antonyms, ["taşra"]);
        assert_eq!(
            m.example,
            Some(("Ankara'ya gitti.".to_string(), Some("A. B.".to_string())))
        );
        assert_eq!(e.tags(m), ["özel isim"]);
        // The flags in any of TDK's spellings.
        for (v, want) in [
            ("true", true),
            ("1", true),
            ("\"1\"", true),
            ("false", false),
            ("\"0\"", false),
            ("null", false),
        ] {
            let e = &parse(&format!(r#"[{{"madde":"a","ozelMi":{v}}}]"#)).unwrap()[0];
            assert_eq!(e.proper, want, "{v}");
        }
        // Several targets of a reference.
        let r = r#"[{"madde":"a","ozelMi":false,"anlamlarListe":[{"anlam":null,"sozcukTuru":"sıfat",
            "anlamReferans":[{"hedef_madde":"x"},{"hedef_madde":"y"}]}]}]"#;
        assert_eq!(parse(r).unwrap()[0].meanings[0].text, "► x, y");
        // A string for `birlesikKelimeler` (the old shape's kind of value) still reads.
        let s = r#"[{"madde":"a","ozelMi":false,"birlesikKelimeler":"b, c"}]"#;
        assert_eq!(parse(s).unwrap()[0].compounds, ["b", "c"]);
        assert_eq!(without_number("mis (I)"), "mis");
        assert_eq!(without_number("çok (12)"), "çok");
        assert_eq!(without_number("a (veya b)"), "a (veya b)");
    }

    #[test]
    fn tdks_own_synonyms_of_guzel_come_from_its_answer() {
        let json = std::fs::read_to_string(fixture("gts-yeni-guzel.json")).unwrap();
        let es = parse(&json).unwrap();
        let all: Vec<&String> = es[0].meanings.iter().flat_map(|m| &m.synonyms).collect();
        assert!(all.iter().any(|w| w.as_str() == "mis"), "{all:?}");
        // The kinds are the groups.
        assert!(es[0].meanings.iter().all(|m| !m.kind.is_empty()));
        assert_eq!(es[0].audio, "g2739");
    }

    #[test]
    fn groups_without_meanings_fall_back_to_the_flat_list() {
        // Fix 8: groups that are all empty or null no longer hide `anlamlarListe`.
        for groups in [
            r#""anlamGruplari":[{"tur":"isim","anlamlar":null},{"tur":"sıfat","anlamlar":[]}]"#,
            r#""anlamGruplari":[]"#,
            r#""anlamGruplari":null"#,
        ] {
            let json = format!(
                r#"[{{"madde":"a","ozelMi":false,{groups},"anlamlarListe":[{{"anlam":"bir","sozcukTuru":"isim"}}]}}]"#
            );
            let e = &parse(&json).unwrap()[0];
            assert_eq!(e.meanings.len(), 1, "{groups}");
            assert_eq!(e.meanings[0].kind, "isim");
        }
        // With meanings in a group, the list is not added to them.
        let json = r#"[{"madde":"a","ozelMi":false,"anlamGruplari":[{"tur":"isim","anlamlar":[{"anlam":"bir"}]}],
            "anlamlarListe":[{"anlam":"bir","sozcukTuru":"isim"}]}]"#;
        assert_eq!(parse(json).unwrap()[0].meanings.len(), 1);
    }

    #[test]
    fn reference_targets_are_a_list_and_a_comma_in_a_headword_stays() {
        // Fix 3: `a, A` is a headword; the new answer names its targets one by one.
        let json = r#"[{"madde":"x","ozelMi":false,"anlamlarListe":[{"anlam":null,"sozcukTuru":"isim",
            "anlamReferans":[{"hedef_madde":"a, A"},{"hedef_madde":"yazar"}]}]}]"#;
        let m = &parse(json).unwrap()[0].meanings[0];
        assert_eq!(m.targets, ["a, A", "yazar"]);
        // The old shape has the text only, as one target.
        let old = r#"[{"madde":"x","anlamlarListe":[{"anlam":"► a, A"}]}]"#;
        let m = &parse(old).unwrap()[0].meanings[0];
        assert!(m.targets.is_empty());
        assert_eq!(m.text, "► a, A");
    }

    #[test]
    fn a_damaged_complete_gtsy_leaves_the_old_file_in_use() {
        // Fix 1: the store keeps gts.sqlite unless gtsy.sqlite is complete AND reads.
        let dir = temp("damaged-complete");
        let gtsy = dir.join("gtsy.sqlite");
        let bytes = std::fs::read(fixture("gtsy-sample.sqlite")).unwrap();
        std::fs::copy(fixture("gts-sample.sqlite"), dir.join("gts.sqlite")).unwrap();
        std::fs::write(&gtsy, &bytes).unwrap();
        std::fs::write(
            dir.join("gtsy-snapshot.json"),
            r#"{"sha256":"aa","complete":true}"#,
        )
        .unwrap();
        // Readable: the old file is given up (and `ev`, only in it, is gone).
        assert!(old_is_retired_for(Some(&gtsy), &dir));
        assert!(matches!(
            Store::open_at(Some(gtsy.clone()), None, None).lookup("ev"),
            Lookup::Missing
        ));
        // Damaged: the record still says complete, the old file stays in use.
        std::fs::write(&gtsy, b"damaged").unwrap();
        assert!(!old_is_retired_for(Some(&gtsy), &dir));
        let store = Store::open(Some(&dir));
        assert!(
            matches!(store.lookup("ev"), Lookup::Found(_)),
            "every word was Missing while gts.sqlite sat unused"
        );
        drop(store);
        // Another file than the folder's (the environment's) is not the one the record describes.
        let other = dir.join("elsewhere.sqlite");
        std::fs::write(&other, &bytes).unwrap();
        std::fs::write(&gtsy, &bytes).unwrap();
        assert!(!old_is_retired_for(Some(&other), &dir));
        assert!(!old_is_retired_for(None, &dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_speaker_asks_once_per_word_waits_when_blocked_and_says_when_there_is_no_recording() {
        let ali = |id: &str| Entry {
            headword: "ali".into(),
            id: id.into(),
            legacy: true,
            ..Entry::default()
        };
        let (a, b) = (ali("8668"), ali("8667"));
        let mut desk = AudioDesk::default();
        assert!(desk.shown(&a) && desk.shown(&b));
        // Fix 7: ali and Ali are one request, not two.
        assert_eq!(desk.click("ali", &a, false), Click::Ask);
        assert_eq!(desk.click("ali", &b, false), Click::Nothing);
        // A failed request lets the next click ask again; a block stops the asking.
        desk.failed("ali");
        assert_eq!(desk.click("ali", &a, true), Click::Wait);
        assert_eq!(desk.click("ali", &a, false), Click::Ask);
        // Fix 6: the answer has `ali` with a code, and no `Ali` at all, or one without a code.
        let got = |id: &str, code: &str| Entry {
            id: id.into(),
            audio: code.into(),
            ..Entry::default()
        };
        assert_eq!(
            desk.answer("ali", "8668", &[got("8668", "a2502"), got("8667", "")]),
            Some("a2502".to_string())
        );
        assert!(desk.shown(&a));
        assert!(!desk.shown(&b), "no recording: the speaker goes");
        assert_eq!(desk.click("ali", &a, false), Click::Play("a2502".into()));
        // The answer lacks the clicked entry's number: no recording.
        let mut other = AudioDesk::default();
        assert_eq!(other.click("x", &a, false), Click::Ask);
        assert_eq!(other.answer("x", "8668", &[got("1", "c1")]), None);
        assert!(!other.shown(&a));
        // An entry that came with its code plays it without asking.
        let mut direct = AudioDesk::default();
        let with = got("5", "k1");
        assert_eq!(direct.click("w", &with, true), Click::Play("k1".into()));
    }
}
