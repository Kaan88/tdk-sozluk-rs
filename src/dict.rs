//! The headword index (built into the program) and the full entries (TDK's own answers, kept in
//! SQLite: the crawl's `gtsy.sqlite` (TDK's `/gts-yeni`), read-only, and this app's cache of live
//! answers from the same endpoint).
//!
//! [`parse`] reads `/gts-yeni`'s shape and the old `/gts` one into one [`Entry`] model: the old
//! shape is still what `replaced.sqlite` keeps (the entries TDK replaced or removed). Nothing else
//! in the program knows which shape an entry came in (the old shape has no `seskod`, the audio code,
//! so its entries have no speaker).

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;

use crate::turkish::{fold, lower, normalize, search_key};

const HEADWORDS: &str = include_str!("../data/gts-headwords.txt");

/// Headwords that end in -mak/-mek and are not verbs, so their head is no verb stem (`par` is not
/// one by `parmak`). Every -mak/-mek headword whose TDK entries name only a noun or adjective
/// type (`gtsy.sqlite`, 2026-12-09), less a few verbs TDK tags `isim` by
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
///
/// TDK adds headwords after the list was taken. The downloaded dictionary has them, so
/// [`Index::add_found`] puts those it has found entries for after the built-in ones (numbers from
/// `builtin.len()` on).
pub struct Index {
    builtin: Vec<&'static str>,
    /// Headwords of the downloaded dictionary the built-in list lacks.
    added: Vec<Box<str>>,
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
fn sorted_by<'a>(words: impl Iterator<Item = &'a str>, key: fn(&str) -> String) -> Vec<u32> {
    let mut keyed: Vec<(String, u32)> =
        words.enumerate().map(|(i, w)| (key(w), i as u32)).collect();
    keyed.sort_unstable();
    keyed.into_iter().map(|(_, i)| i).collect()
}

/// The verb stem of a headword (`görün` for `görünmek`), unless it is no verb.
fn verb_stem(w: &str) -> Option<String> {
    let s = w.strip_suffix("mek").or_else(|| w.strip_suffix("mak"))?;
    (s.chars().count() >= 2 && !NOT_VERBS.contains(&lower(w).as_str())).then(|| lower(s))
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
        let mut ix = Index {
            builtin: words,
            added: Vec::new(),
            by_key: Vec::new(),
            by_lower: Vec::new(),
            by_fold: Vec::new(),
            stems: HashSet::new(),
            fetched,
            multiword: 0,
        };
        ix.sort();
        ix
    }

    /// Makes the ways to find a word, the stems and the count of multiword headwords again.
    fn sort(&mut self) {
        let mut stems = HashSet::new();
        let mut multiword = 0;
        for w in self.all() {
            if w.contains(' ') {
                multiword += 1;
            } else if let Some(s) = verb_stem(w) {
                stems.insert(s);
            }
        }
        self.by_key = sorted_by(self.all(), search_key);
        self.by_lower = sorted_by(self.all(), lower);
        self.by_fold = sorted_by(self.all(), fold);
        self.stems = stems;
        self.multiword = multiword;
    }

    /// Every word, the built-in ones first, in number order.
    fn all(&self) -> impl Iterator<Item = &str> {
        self.builtin
            .iter()
            .copied()
            .chain(self.added.iter().map(|w| &**w))
    }

    /// The word with this number.
    fn word(&self, i: u32) -> &str {
        let i = i as usize;
        match self.builtin.get(i) {
            Some(w) => w,
            None => &self.added[i - self.builtin.len()],
        }
    }

    pub fn len(&self) -> usize {
        self.builtin.len() + self.added.len()
    }

    /// How many headwords the list built into the program has.
    pub fn builtin_len(&self) -> usize {
        self.builtin.len()
    }

    /// How many headwords came from the downloaded dictionary.
    pub fn added_len(&self) -> usize {
        self.added.len()
    }

    /// Takes as headwords the words the downloaded dictionary has entries for (its `ok` rows) that
    /// the built-in list lacks, in place of those taken before. A word the built-in list has in
    /// another case (`ankara` for `Ankara`) is not taken again. Whether anything changed.
    pub fn add_found(&mut self, found: impl IntoIterator<Item = String>) -> bool {
        let exact: HashSet<&str> = self.builtin.iter().copied().collect();
        let mut added: Vec<Box<str>> = Vec::new();
        let mut seen = HashSet::new();
        for w in found {
            let w = w.trim();
            if w.is_empty() || exact.contains(w) || !seen.insert(w.to_string()) {
                continue;
            }
            let l = lower(w);
            let known = self
                .equal(&self.by_lower, lower, &l)
                .iter()
                .any(|&i| (i as usize) < self.builtin.len());
            if !known {
                added.push(w.into());
            }
        }
        added.sort_unstable();
        if added == self.added {
            return false;
        }
        self.added = added;
        self.sort();
        true
    }

    /// The numbers in `by` (sorted by `key`) whose key is `k`, in number order.
    fn equal<'a>(&self, by: &'a [u32], key: fn(&str) -> String, k: &str) -> &'a [u32] {
        let start = by.partition_point(|&i| key(self.word(i)).as_str() < k);
        let n = by[start..]
            .iter()
            .take_while(|&&i| key(self.word(i)) == k)
            .count();
        &by[start..start + n]
    }

    /// The headwords spelled exactly so, ignoring case.
    pub fn exact(&self, w: &str) -> Vec<&str> {
        self.equal(&self.by_lower, lower, &lower(w))
            .iter()
            .map(|&i| self.word(i))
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
            .map(|&i| self.word(i))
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
            v.sort_by_key(|&i| (lower(self.word(i)) != typed, i));
            for &i in &v {
                if seen.insert(i) {
                    out.push(i);
                }
            }
        }
        let start = self
            .by_key
            .partition_point(|&i| search_key(self.word(i)).as_str() < q.as_str());
        let mut prefixed: Vec<u32> = self.by_key[start..]
            .iter()
            .take_while(|&&i| search_key(self.word(i)).starts_with(&q))
            .copied()
            .filter(|i| !seen.contains(i))
            .collect();
        // The shortest matches of all of them, not of the first ones in key order.
        let key = |&i: &u32| (self.word(i).chars().count(), i);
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
        out.into_iter().map(|i| self.word(i)).collect()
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
    /// Which of the headwords spelled alike this is, from 1 (`kac`, `/gts-yeni` only); 0 for the
    /// only one.
    pub number: usize,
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
/// `gosterim_tarihi`, `cesit_say`, `kelime_no`, `madde_id` and `on_taki` are not read: the app never
/// drew them (`on_taki` is set on one entry only).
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
        suffix: s(e, "taki"),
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
        audio: s(e, "seskod"),
        syllables: s(e, "heceleme"),
        phonemic: s(e, "fonemik"),
        suffix: s(e, "taki"),
        number: match e.get("kac") {
            Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as usize,
            _ => s(e, "kac").parse().unwrap_or(0),
        },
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

/// The databases: `gtsy.sqlite` (TDK's `/gts-yeni`, the crawl's), read-only, and this app's cache
/// of live answers (read-write).
pub struct Store {
    gtsy: Option<Connection>,
    pub gtsy_path: Option<PathBuf>,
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

/// Where `gtsy.sqlite` may be: `$SOZLUK_GTSY_DB`, beside the program, in the app's data folder.
pub fn find_gtsy_db(data_dir: Option<&Path>) -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("SOZLUK_GTSY_DB") {
        c.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.parent()
    {
        c.push(d.join("gtsy.sqlite"));
    }
    if let Some(d) = data_dir {
        c.push(d.join("gtsy.sqlite"));
    }
    c.into_iter().find(|p| p.is_file())
}

fn open_read_only(path: &Option<PathBuf>) -> Option<Connection> {
    Connection::open_with_flags(
        path.as_ref()?,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()
}

/// A cheap look at an offline dictionary (`gtsy.sqlite`): the first answer it holds as found
/// unpacks and reads as entries. A full check of a file this size would take seconds.
pub(crate) fn gtsy_reads(c: &Connection) -> Result<(), String> {
    let data: Vec<u8> = c
        .query_row(
            "SELECT data FROM gtsy WHERE status = 'ok' LIMIT 1",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let json = inflate(&data).ok_or("an entry does not unpack")?;
    match parse(&json) {
        Some(es) if !es.is_empty() => Ok(()),
        _ => Err("an entry does not read".into()),
    }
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

impl Store {
    pub fn open(data_dir: Option<&Path>) -> Store {
        Store::open_at(
            find_gtsy_db(data_dir),
            data_dir.map(|d| d.join("live-cache.sqlite")),
        )
    }

    /// A store over these files. A `gtsy.sqlite` that does not read ([`gtsy_reads`]) is not
    /// opened: the app then has no offline dictionary and fetches one as if there were no file
    /// (the worker fetches the published file again when the one in place does not read).
    pub fn open_at(gtsy_path: Option<PathBuf>, cache_path: Option<PathBuf>) -> Store {
        let gtsy = open_read_only(&gtsy_path).filter(|c| gtsy_reads(c).is_ok());
        let gtsy_path = gtsy_path.filter(|_| gtsy.is_some());
        let cache = cache_path.as_ref().and_then(|p| {
            let _ = std::fs::create_dir_all(p.parent()?);
            let c = Connection::open(p).ok()?;
            // `/gts-yeni`'s answers. (An older version kept the old endpoint's in `gts`, which
            // `download::remove_old` drops at start.)
            c.execute_batch(
                "CREATE TABLE IF NOT EXISTS gtsy(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT)",
            )
            .ok()?;
            Some(c)
        });
        Store {
            gtsy,
            gtsy_path,
            cache,
            cache_path,
        }
    }

    /// A store over given connections, for the offline release gate and the tests.
    #[cfg(test)]
    pub(crate) fn from_connections(gtsy: Option<Connection>, cache: Option<Connection>) -> Store {
        Store {
            gtsy,
            gtsy_path: None,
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
            cache: None,
            cache_path: None,
        }
    }

    /// Gives back the page caches of the databases, for a window that is out of sight. The
    /// next lookup reads its pages again.
    pub fn release_memory(&self) {
        for c in [&self.gtsy, &self.cache].into_iter().flatten() {
            shrink(c);
        }
    }

    /// Whether the offline dictionary is open.
    pub fn has_crawl(&self) -> bool {
        self.gtsy.is_some()
    }

    /// The file the Database tab names.
    pub fn crawl_file(&self) -> Option<&PathBuf> {
        self.gtsy_path.as_ref()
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
    /// The word is looked for in `gtsy.sqlite`, then in the cache of live answers. The first that
    /// has entries wins; a word neither has entries for but one says TDK has none is not found.
    pub fn lookup(&self, w: &str) -> Lookup {
        let mut none = false;
        let rows = [
            Store::in_db(self.gtsy.as_ref(), "gtsy", "data", w),
            Store::in_db(self.cache.as_ref(), "gtsy", "json", w),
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
        let sources = [(self.gtsy.as_ref(), "data"), (self.cache.as_ref(), "json")];
        for (db, column) in sources {
            let row = Store::in_db(db, "gtsy", column, word);
            if !matches!(read_row(row, word), Some(Got::Found(_))) {
                continue;
            }
            // A file without a date leaves the note with no upper year, not a wrong one.
            let fetched = db.and_then(|c| {
                c.query_row("SELECT fetched FROM gtsy WHERE word = ?1", [word], |r| {
                    r.get::<_, String>(0)
                })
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

    /// Counts of the offline dictionary: (found, not found, to retry).
    pub fn crawl_counts(&self) -> Option<(u64, u64, u64)> {
        Store::counts_of(self.gtsy.as_ref()?, "gtsy")
    }

    /// The words the offline dictionary has entries for ([`Index::add_found`]). Empty without one.
    pub fn found_words(&self) -> Vec<String> {
        let Some(c) = &self.gtsy else {
            return Vec::new();
        };
        let Ok(mut st) = c.prepare("SELECT word FROM gtsy WHERE status = 'ok'") else {
            return Vec::new();
        };
        st.query_map([], |r| r.get::<_, String>(0))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    pub fn cache_count(&self) -> u64 {
        self.cache
            .as_ref()
            .and_then(|c| {
                c.query_row("SELECT COUNT(*) FROM gtsy", [], |r| r.get::<_, i64>(0))
                    .ok()
                    .map(|n| n.max(0) as u64)
            })
            .unwrap_or(0)
    }
}

/// How far the offline dictionary goes: (words asked, words to ask), from its counts (found, not
/// found, to retry), the words the server's crawl covers (`status.json`'s `gtsy.words`, kept with
/// the installed file) and the built-in list's length. The crawl asks TDK's own list of today,
/// which is longer than the built-in one: its rows, or the count it publishes, are the whole when
/// they are more. So the share never passes one.
pub fn crawl_progress(
    counts: (u64, u64, u64),
    crawl_words: Option<u64>,
    builtin: usize,
) -> (u64, u64) {
    let (ok, nf, err) = counts;
    let asked = ok + nf;
    let whole = crawl_words
        .filter(|&w| w > 0)
        .unwrap_or(builtin as u64)
        .max(asked + err);
    (asked, whole)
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
            .all()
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

    /// A store over a copy of the real sample `gtsy.sqlite` (kalem, ali, kaç as `[]`).
    fn sample_store(dir: &Path) -> Store {
        let gtsy = dir.join("gtsy.sqlite");
        std::fs::copy(fixture("gtsy-sample.sqlite"), &gtsy).unwrap();
        Store::open_at(Some(gtsy), Some(dir.join("live-cache.sqlite")))
    }

    fn found(l: Lookup) -> Vec<Entry> {
        match l {
            Lookup::Found(es) => es,
            other => panic!("expected entries, got {other:?}"),
        }
    }

    /// The old `/gts` answer for `word` in the real sample of the old file (kalem, ali, kaç, ev),
    /// read as `replaced.sqlite`'s rows are: the shape the old parser is kept for.
    fn old_entries(word: &str) -> Vec<Entry> {
        let c = Connection::open_with_flags(
            fixture("gts-sample.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let data: Vec<u8> = c
            .query_row(
                "SELECT data FROM gts WHERE word = ?1 AND status = 'ok'",
                [word],
                |r| r.get(0),
            )
            .unwrap();
        let mut es = parse(&inflate(&data).unwrap()).unwrap();
        keep_asked(&mut es, word);
        assert!(!es.is_empty(), "{word}");
        es
    }

    #[test]
    fn the_new_kalem_reads_like_the_old_one_and_has_more() {
        let dir = temp("kalem");
        let es = found(sample_store(&dir).lookup("kalem"));
        let old = &old_entries("kalem")[0];
        let new = &es[0];
        assert_eq!(es.len(), 1);
        assert_eq!(new.headword, "kalem");
        // `lisan` and `lisanKoken` are what the old `lisan` said as one.
        assert_eq!(new.origin, "Arapça ḳalem");
        assert_eq!(new.origin, old.origin);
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
        let es = found(sample_store(&dir).lookup("ali"));
        let old = old_entries("ali");
        assert_eq!(es.len(), 2);
        assert_eq!(
            es.iter().map(|e| e.headword.as_str()).collect::<Vec<_>>(),
            ["ali", "Ali"]
        );
        let (common, proper) = (&es[0], &es[1]);
        assert!(!common.proper && proper.proper);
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
    fn kac_is_an_empty_list_in_the_new_file_whatever_the_old_one_said() {
        let dir = temp("kac");
        // TDK's `/gts-yeni` has nothing under it; the old answer had an entry.
        let store = sample_store(&dir);
        assert!(matches!(store.lookup("kaç"), Lookup::NotFound));
        assert_eq!(parse("[]").unwrap().len(), 0);
        assert!(!old_entries("kaç")[0].meanings.is_empty());
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_word_is_read_from_the_new_file_only_and_the_old_shape_still_reads() {
        let dir = temp("new-only");
        // An old `gts.sqlite` beside the new file is not read, wherever it is.
        std::fs::copy(fixture("gts-sample.sqlite"), dir.join("gts.sqlite")).unwrap();
        let store = sample_store(&dir);
        let kalem = found(store.lookup("kalem"));
        assert!(!kalem[0].audio.is_empty());
        let ali = found(store.lookup("ali"));
        assert!(ali.iter().all(|e| !e.audio.is_empty()));
        // `ev` is only in the old file: not downloaded.
        assert!(matches!(store.lookup("ev"), Lookup::Missing));
        assert!(matches!(store.lookup("zzzz"), Lookup::Missing));
        drop(store);
        // The old shape (what `replaced.sqlite` keeps) reads in the same model.
        let ev = old_entries("ev");
        assert!(ev[0].audio.is_empty());
        assert!(!ev[0].meanings.is_empty() && !ev[0].meanings[0].text.is_empty());
        assert_eq!(ev[0].meanings[0].kind, "");
        assert!(!ev[0].meanings[0].tags.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_gtsy_that_does_not_read_is_no_dictionary_and_the_cache_still_answers() {
        let dir = temp("damaged");
        let gtsy = dir.join("gtsy.sqlite");
        let json = std::fs::read_to_string(fixture("gts-yeni-guzel.json")).unwrap();
        let damaged: [&dyn Fn(&Path); 4] = [
            // Not a database at all.
            &|p| std::fs::write(p, b"SQLite format 3\0 but nothing after").unwrap(),
            // A database without the table.
            &|p| {
                Connection::open(p)
                    .unwrap()
                    .execute_batch("CREATE TABLE other(x)")
                    .unwrap()
            },
            // The table, with a found answer that does not unpack.
            &|p| {
                let c = Connection::open(p).unwrap();
                c.execute_batch(
                    "CREATE TABLE gtsy(word TEXT PRIMARY KEY, status TEXT, data BLOB, fetched TEXT);
                     INSERT INTO gtsy VALUES ('kalem', 'ok', x'00112233', '2026-12-11');",
                )
                .unwrap();
            },
            // The table, with nothing found in it.
            &|p| {
                Connection::open(p)
                    .unwrap()
                    .execute_batch(
                        "CREATE TABLE gtsy(word TEXT PRIMARY KEY, status TEXT, data BLOB, fetched TEXT)",
                    )
                    .unwrap()
            },
        ];
        for (i, make) in damaged.iter().enumerate() {
            let _ = std::fs::remove_file(&gtsy);
            make(&gtsy);
            let store = Store::open_at(Some(gtsy.clone()), Some(dir.join("live-cache.sqlite")));
            // As with no file: the app fetches the dictionary at once (with the switch on).
            assert!(!store.has_crawl(), "{i}");
            assert_eq!(store.crawl_file(), None, "{i}");
            assert_eq!(store.crawl_counts(), None, "{i}");
            assert!(matches!(store.lookup("kalem"), Lookup::Missing), "{i}");
            store.remember("güzel", Some(&json));
            assert_eq!(found(store.lookup("güzel"))[0].audio, "g2739", "{i}");
        }
        // The real file reads.
        let store = sample_store(&dir);
        assert!(store.has_crawl() && store.crawl_counts().is_some());
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn live_answers_are_kept_in_the_new_shape_and_old_cached_answers_are_not_read() {
        let dir = temp("cache");
        let store = Store::open_at(None, Some(dir.join("live-cache.sqlite")));
        let json = std::fs::read_to_string(fixture("gts-yeni-guzel.json")).unwrap();
        assert!(matches!(store.lookup("güzel"), Lookup::Missing));
        store.remember("güzel", Some(&json));
        let es = found(store.lookup("güzel"));
        assert_eq!(es[0].audio, "g2739");
        // An empty list is kept as "TDK has nothing".
        store.remember("kaç", None);
        assert!(matches!(store.lookup("kaç"), Lookup::NotFound));
        store.remember("boş", Some("[]"));
        assert!(matches!(store.lookup("boş"), Lookup::NotFound));
        assert_eq!(store.cache_count(), 3);
        drop(store);
        // What the old endpoint cached in an older version is not read (and not counted) by a
        // store that finds it before the start-up drops it.
        let old = dir.join("old-cache.sqlite");
        let c = Connection::open(&old).unwrap();
        c.execute_batch(
            r#"CREATE TABLE gts(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT);
               INSERT INTO gts VALUES ('anka', 'ok', '[{"madde":"anka","ozel_mi":"1"}]', 'x');
               INSERT INTO gts VALUES ('eski', 'notfound', NULL, 'x');"#,
        )
        .unwrap();
        drop(c);
        let again = Store::open_at(None, Some(old));
        assert!(matches!(again.lookup("anka"), Lookup::Missing));
        assert!(matches!(again.lookup("eski"), Lookup::Missing));
        assert_eq!(again.cache_count(), 0);
        // It gets the new table when opened.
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
        assert_eq!(old.suffix, "ır");
        assert_eq!(old.shown_suffix(), "-ır");
        let new =
            &parse(r#"[{"madde":"Agop","taki":"p'u","seskod":"","anlamGruplari":[]}]"#).unwrap()[0];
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
        assert_eq!(e.audio, "a1");
        assert_eq!(e.suffix, "");
        assert_eq!(e.shown_suffix(), "");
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

    // ---- headwords TDK added after the built-in list --------------------------------------

    #[test]
    fn found_words_the_built_in_list_lacks_become_headwords() {
        let mut ix = Index::load();
        let builtin = ix.len();
        assert_eq!(ix.builtin_len(), builtin);
        assert!(!ix.contains("zıpzıplanmak") && ix.search("zıpzıpla", 5).is_empty());
        let multiword = ix.multiword;
        let found = [
            "kalem",        // in the list
            "ankara",       // `Ankara` is, in another case
            "zıpzıplanmak", // new, a verb
            "zıpzıp oyunu", // new, two words
            "zıpzıplanmak", // twice
            " ",
        ]
        .map(String::from);
        assert!(ix.add_found(found.clone()));
        assert_eq!(ix.len(), builtin + 2);
        assert_eq!(ix.added_len(), 2);
        assert!(ix.contains_spelling("zıpzıplanmak") && ix.contains("ZIPZIP OYUNU"));
        assert_eq!(ix.search("zıpzıpla", 5), ["zıpzıplanmak"]);
        assert_eq!(
            ix.search("zıpzıp", 5),
            ["zıpzıp", "zıp zıp", "zıpzıp oyunu", "zıpzıplanmak"]
        );
        assert!(ix.is_stem("zıpzıplan"));
        assert_eq!(ix.multiword, multiword + 1);
        assert_eq!(ix.exact("ankara"), ["Ankara"]);
        // The built-in words still read as before.
        assert_eq!(ix.exact("kalem"), ["kalem"]);
        // The same words again change nothing; none takes them away.
        assert!(!ix.add_found(found));
        assert!(ix.add_found(Vec::new()));
        assert_eq!(ix.len(), builtin);
        assert!(!ix.contains("zıpzıplanmak") && !ix.is_stem("zıpzıplan"));
        assert_eq!(ix.multiword, multiword);
    }

    #[test]
    fn the_offline_dictionary_names_the_words_it_has_entries_for() {
        let dir = temp("found-words");
        let gtsy = dir.join("gtsy.sqlite");
        std::fs::copy(fixture("gtsy-sample.sqlite"), &gtsy).unwrap();
        {
            // A headword TDK added since the built-in list, with `kalem`'s answer.
            let c = Connection::open(&gtsy).unwrap();
            c.execute(
                "INSERT INTO gtsy SELECT 'zıpzıplanmak', status, data, fetched FROM gtsy WHERE word = 'kalem'",
                [],
            )
            .unwrap();
        }
        let store = Store::open_at(Some(gtsy), Some(dir.join("live-cache.sqlite")));
        let mut words = store.found_words();
        words.sort();
        assert_eq!(words, ["ali", "kalem", "zıpzıplanmak"]);
        let mut ix = Index::load();
        assert!(ix.add_found(words));
        assert_eq!(ix.added_len(), 1);
        assert!(Store::open_at(None, None).found_words().is_empty());
    }

    #[test]
    fn the_downloaded_share_never_passes_the_whole() {
        // The server's crawl asks more words than the built-in list (TDK's list grew).
        assert_eq!(
            crawl_progress((95_000, 2_000, 0), Some(98_000), 81_017),
            (97_000, 98_000)
        );
        // No count from the server: the rows are the whole when they are more.
        assert_eq!(
            crawl_progress((95_000, 2_000, 300), None, 81_017),
            (97_000, 97_300)
        );
        assert_eq!(
            crawl_progress((95_000, 2_000, 0), Some(0), 81_017),
            (97_000, 97_000)
        );
        // A count below the rows is old.
        assert_eq!(
            crawl_progress((90_000, 7_000, 0), Some(81_017), 81_017),
            (97_000, 97_000)
        );
        // A crawl that has just begun goes by the list.
        assert_eq!(crawl_progress((100, 5, 0), None, 81_017), (105, 81_017));
        for (c, w) in [
            ((10, 0, 0), None),
            ((97_000, 0, 5), Some(1)),
            ((0, 0, 0), None),
        ] {
            let (asked, whole) = crawl_progress(c, w, 81_017);
            assert!(asked <= whole);
        }
    }
}
