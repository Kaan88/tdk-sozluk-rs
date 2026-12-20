//! Reverse search (the "Anlamdan" / "By meaning" tab): the words whose meaning a description fits, for
//! a word one cannot bring to mind ("açık yerde duyulan korku" → `alan korkusu`).
//!
//! - **Words** ([`Engine::search_words`]): SQLite FTS5 over every meaning and example of the offline
//!   dictionary, built by this app from `gtsy.sqlite` into its own `reverse.sqlite` ([`build`]).
//!   Turkish words take their endings on the stem, so each word is kept by its first five letters
//!   with Turkish letters folded to plain ones (`kemikleri` and `kemiğin` → `kemik`, `köpek` →
//!   `kopek`): a crude stemmer, but the one that holds up best for Turkish retrieval (F5
//!   stemming, Can et al. 2008). A shorter query word matches as a prefix.
//! - **Meaning** ([`worker`]), when a model is downloaded ([`files`]): a sentence model ([`model`])
//!   turns the description into a vector, and the meanings nearest it come first. It finds meanings
//!   that say it in other words. Its ranking is used alone: merged with the words' it did worse
//!   (docs/REVERSE-SEARCH-PLAN.md).

pub mod files;
pub mod model;
pub mod worker;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::dict::{inflate, parse};
use crate::turkish::{lower, search_key};

/// The app's index, in its data folder.
pub const FILE: &str = "reverse.sqlite";
/// Raised when the index's shape or what goes in it changes: an index of another version is
/// built again.
const VERSION: i64 = 4;
/// How many letters of a word are kept.
const STEM: usize = 5;
/// An example counts this much against the meaning itself.
const EXAMPLE_WEIGHT: f64 = 0.25;
/// How many different words of a description are looked for: a pasted page would hold the window up.
const MOST_WORDS: usize = 30;
/// Words that say nothing of a meaning on their own, in Turkish lower case (compared before
/// folding: `şu` is one, `su` is water).
const STOPWORDS: &[&str] = &[
    "acaba",
    "ama",
    "ancak",
    "artık",
    "bazı",
    "belki",
    "ben",
    "beni",
    "benim",
    "bile",
    "bir",
    "biraz",
    "birbiri",
    "birbirine",
    "birçok",
    "birkaç",
    "biz",
    "bu",
    "buna",
    "bunu",
    "bunun",
    "da",
    "daha",
    "de",
    "defa",
    "değil",
    "diye",
    "en",
    "gibi",
    "hem",
    "hep",
    "her",
    "hiç",
    "ile",
    "ise",
    "için",
    "kadar",
    "ki",
    "kim",
    "mi",
    "mı",
    "mu",
    "mü",
    "ne",
    "neden",
    "nasıl",
    "o",
    "olan",
    "olarak",
    "olmak",
    "olur",
    "ona",
    "onu",
    "onun",
    "sen",
    "siz",
    "şu",
    "şey",
    "şeyi",
    "şeyler",
    "ve",
    "veya",
    "ya",
    "yani",
    "yerine",
    "ilgili",
    "türlü",
    "biçimde",
    "durum",
    "durumu",
    "nitelik",
    "özellik",
];

/// The words of a text, in Turkish lower case: runs of letters and digits, at least two letters
/// long, digits alone and [`STOPWORDS`] left out.
pub fn words(text: &str) -> Vec<String> {
    lower(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2 && !w.chars().all(|c| c.is_ascii_digit()))
        .filter(|w| !STOPWORDS.contains(w))
        .map(str::to_string)
        .collect()
}

/// A word as the index keeps it: folded ([`search_key`]) and cut to [`STEM`] letters.
pub fn stem(word: &str) -> String {
    search_key(word).chars().take(STEM).collect()
}

fn stems(text: &str) -> String {
    words(text)
        .iter()
        .map(|w| stem(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// What marks the dictionary an index was built from: its size and time. A changed file makes
/// the index stale.
pub fn source_key(gtsy: &Path) -> Option<String> {
    let m = std::fs::metadata(gtsy).ok()?;
    let t = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some(format!("{}:{t}", m.len()))
}

/// The word types a search can be kept to.
pub const KINDS: [&str; 5] = ["isim", "sıfat", "fiil", "zarf", "özel isim"];

/// The bit of a word type (a place in [`KINDS`]) in a meaning's set of them.
pub fn kind_bit(kind: usize) -> u8 {
    1 << kind
}

/// The word types a meaning is found under, as bits ([`kind_bit`]). TDK never says `fiil`: a
/// verb has the cases it takes for its label (`-i`, `nesnesiz`, `-e, -i`), and a phrase has
/// none, so one that ends as a verb does, and whose meaning does too, is taken for one. A label
/// can name several (`isim, -i`).
fn kinds_of(label: &str, headword: &str, text: &str, proper: bool) -> u8 {
    let bit = |k: &str| KINDS.iter().position(|x| *x == k).map_or(0, kind_bit);
    let verb = |s: &str| {
        let s = lower(s);
        let s = s.trim_end_matches(|c: char| !c.is_alphabetic());
        s.ends_with("mak") || s.ends_with("mek")
    };
    // `yenilmek (I)`
    let text = without_number(text.trim_end_matches('.'));
    if label.is_empty() {
        return if proper {
            bit("özel isim")
        } else if verb(headword) && verb(text) {
            bit("fiil")
        } else {
            0
        };
    }
    label
        .split(',')
        .map(str::trim)
        .map(|k| {
            if k.starts_with('-') || k == "nesnesiz" || k.ends_with("fiil") {
                bit("fiil")
            } else {
                bit(k)
            }
        })
        .fold(0, |all, k| all | k)
}

/// How TDK writes the number of a headword spelled like others, by [`crate::dict::Entry::number`].
const ROMAN: [&str; 9] = ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII"];

/// A word without the number that tells it from others spelled alike: `ekmek (II)` → `ekmek`.
fn without_number(word: &str) -> &str {
    word.strip_suffix(')')
        .and_then(|w| w.rsplit_once(" ("))
        .filter(|(_, n)| !n.is_empty() && ROMAN.contains(n))
        .map_or(word, |(w, _)| w)
}

/// The word type of a meaning, as it is shown: its group's, else its first tag that names one.
fn kind_of(m: &crate::dict::Meaning, proper: bool) -> String {
    let k = if m.kind.is_empty() {
        m.tags
            .iter()
            .find(|t| KINDS.contains(&t.as_str()) || t.as_str() == "isim")
            .cloned()
            .unwrap_or_default()
    } else {
        m.kind.clone()
    };
    if proper && k == "isim" {
        "özel isim".into()
    } else if k == "Belirtilmemiş" {
        // TDK's word for none given.
        String::new()
    } else {
        k
    }
}

/// Builds the index of `gtsy` at `out` (anything there is replaced): one row per meaning that
/// has text of its own (a meaning that only points to another word is left out). The number of
/// meanings.
pub fn build(gtsy: &Path, out: &Path) -> Result<usize, String> {
    let key = source_key(gtsy).ok_or("no offline dictionary")?;
    let src = Connection::open_with_flags(
        gtsy,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(out);
    let mut db = Connection::open(out).map_err(|e| e.to_string())?;
    db.execute_batch(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE docs(id INTEGER PRIMARY KEY, word TEXT NOT NULL, number INTEGER NOT NULL,
                           kind TEXT NOT NULL, kinds INTEGER NOT NULL, text TEXT NOT NULL);
         CREATE TABLE names(word TEXT NOT NULL, number INTEGER NOT NULL, names TEXT NOT NULL,
                            PRIMARY KEY (word, number)) WITHOUT ROWID;
         CREATE VIRTUAL TABLE fts USING fts5(meaning, example, content='',
                                             tokenize='unicode61 remove_diacritics 0');",
    )
    .map_err(|e| e.to_string())?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    {
        let mut doc = tx
            .prepare("INSERT INTO docs(id, word, number, kind, kinds, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
            .map_err(|e| e.to_string())?;
        let mut fts = tx
            .prepare("INSERT INTO fts(rowid, meaning, example) VALUES (?1, ?2, ?3)")
            .map_err(|e| e.to_string())?;
        let mut rows = src
            .prepare("SELECT data FROM gtsy WHERE status = 'ok'")
            .map_err(|e| e.to_string())?;
        let mut rows = rows.query([]).map_err(|e| e.to_string())?;
        // One answer can hold the entries of other spellings, which have rows of their own.
        let mut seen: HashSet<(String, String)> = HashSet::new();
        // The headwords that only point to another one (`agorafobi` to `alan korkusu`): they have
        // no meaning to find, so they are shown beside the word they point to.
        let mut names: HashMap<String, Vec<String>> = HashMap::new();
        // The headwords with a meaning, each with its number.
        let mut heads: HashSet<(String, usize)> = HashSet::new();
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let Ok(blob) = row.get::<_, Vec<u8>>(0) else {
                continue;
            };
            let Some(es) = inflate(&blob).as_deref().and_then(parse) else {
                continue;
            };
            for e in es {
                for m in &e.meanings {
                    let text = m.text.trim();
                    for t in m.targets.iter().filter(|t| **t != e.headword) {
                        let of = names.entry(t.clone()).or_default();
                        if !of.contains(&e.headword) {
                            of.push(e.headword.clone());
                        }
                    }
                    if text.is_empty() || !m.targets.is_empty() || text.starts_with('►') {
                        continue;
                    }
                    if !seen.insert((e.headword.clone(), text.to_string())) {
                        continue;
                    }
                    let example = m.example.as_ref().map_or("", |(t, _)| t.as_str());
                    n += 1;
                    let kind = kind_of(m, e.proper);
                    let kinds = kinds_of(&kind, &e.headword, text, e.proper);
                    let number = e.number as i64;
                    doc.execute(params![n as i64, e.headword, number, kind, kinds, text])
                        .map_err(|e| e.to_string())?;
                    heads.insert((e.headword.clone(), e.number));
                    fts.execute(params![n as i64, stems(text), stems(example)])
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        let mut st = tx
            .prepare("INSERT INTO names VALUES (?1, ?2, ?3)")
            .map_err(|e| e.to_string())?;
        for (word, number) in &heads {
            // One of several spelled alike can be pointed to by its number (`ekmek (II)`).
            let numbered = ROMAN.get(*number).map(|n| format!("{word} ({n})"));
            let mut once = HashSet::new();
            let of: Vec<&str> = [Some(word), numbered.as_ref()]
                .into_iter()
                .flatten()
                .filter_map(|w| names.get(w))
                .flatten()
                .map(String::as_str)
                .filter(|n| n != word && once.insert(*n))
                .collect();
            if !of.is_empty() {
                st.execute(params![word, *number as i64, of.join(", ")])
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    tx.execute_batch(&format!(
        "INSERT INTO meta VALUES ('version', '{VERSION}'); INSERT INTO meta VALUES ('meanings', '{n}');"
    ))
    .map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO meta VALUES ('source', ?1)", [&key])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    db.execute_batch("INSERT INTO fts(fts) VALUES ('optimize')")
        .map_err(|e| e.to_string())?;
    drop(db);
    // On the disk before it takes the old one's place: SQLite was told not to wait for that.
    std::fs::OpenOptions::new()
        .write(true)
        .open(out)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(n)
}

/// Puts a built index in the place of the old one (closed by then: Windows does not rename a file
/// SQLite has open) and opens it. `new` is gone afterwards either way.
pub fn put_in_place(new: &Path, path: &Path) -> Result<Engine, String> {
    if let Err(e) = std::fs::rename(new, path) {
        let _ = std::fs::remove_file(new);
        return Err(e.to_string());
    }
    Engine::open(path).ok_or_else(|| "the new index does not open".into())
}

/// One word found, with the meaning that fits best.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub word: String,
    pub kind: String,
    pub text: String,
    /// The headwords that only point to this one, joined with commas (`agorafobi`).
    pub names: String,
}

/// One meaning of the index, for the model's worker.
pub struct Doc {
    pub id: i64,
    pub word: String,
    /// Its word types ([`kind_bit`]).
    pub kinds: u8,
    pub text: String,
}

/// The opened index.
pub struct Engine {
    db: Connection,
    /// What [`source_key`] said of the dictionary it was built from.
    pub source: String,
    pub meanings: usize,
}

impl Engine {
    /// The index at `path`, if it is one of this version.
    pub fn open(path: &Path) -> Option<Engine> {
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        let meta = |k: &str| -> Option<String> {
            db.query_row("SELECT value FROM meta WHERE key = ?1", [k], |r| r.get(0))
                .optional()
                .ok()?
        };
        if meta("version")?.parse::<i64>().ok()? != VERSION {
            return None;
        }
        let source = meta("source")?;
        let meanings = meta("meanings")?.parse().ok()?;
        Some(Engine {
            db,
            source,
            meanings,
        })
    }

    /// Gives back the page cache, for a window out of sight.
    pub fn release_memory(&self) {
        crate::dict::shrink(&self.db);
    }

    /// The FTS5 query of a description: each word's stem as a prefix, any of them (the first
    /// [`MOST_WORDS`]).
    fn match_query(query: &str) -> Option<String> {
        let mut seen = HashSet::new();
        let terms: Vec<String> = words(query)
            .iter()
            .map(|w| stem(w))
            .filter(|s| seen.insert(s.clone()))
            .take(MOST_WORDS)
            .map(|s| format!("\"{}\"*", s.replace('"', "")))
            .collect();
        (!terms.is_empty()).then(|| terms.join(" OR "))
    }

    /// The words whose meanings share the most of the description's words, best first: BM25
    /// over the meanings, an example weighing [`EXAMPLE_WEIGHT`]. `kind` keeps one word type
    /// (a place in [`KINDS`]).
    pub fn search_words(&self, query: &str, kind: Option<usize>, limit: usize) -> Vec<Found> {
        let Some(q) = Engine::match_query(query) else {
            return Vec::new();
        };
        let sql = format!(
            "SELECT docs.word, docs.kind, docs.text, coalesce(names.names, '')
             FROM fts JOIN docs ON docs.id = fts.rowid
             LEFT JOIN names ON names.word = docs.word AND names.number = docs.number
             WHERE fts MATCH ?1 AND (?2 = 0 OR docs.kinds & ?2)
             ORDER BY bm25(fts, 1.0, {EXAMPLE_WEIGHT}) LIMIT ?3"
        );
        let Ok(mut st) = self.db.prepare_cached(&sql) else {
            return Vec::new();
        };
        let kind = kind.map_or(0, kind_bit);
        let rows = st.query_map(params![q, kind, (limit * 8) as i64], found);
        best_per_word(rows.into_iter().flatten().flatten(), limit)
    }

    /// The meanings with these numbers, in this order (the worker's answer).
    pub fn found(&self, ids: &[i64]) -> Vec<Found> {
        let Ok(mut st) = self.db.prepare_cached(
            "SELECT docs.word, docs.kind, docs.text, coalesce(names.names, '')
             FROM docs LEFT JOIN names ON names.word = docs.word AND names.number = docs.number
             WHERE docs.id = ?1",
        ) else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|id| st.query_row([id], found).ok())
            .collect()
    }

    /// Every meaning, in the index's order.
    pub fn docs(&self) -> Result<Vec<Doc>, String> {
        let mut st = self
            .db
            .prepare("SELECT id, word, kinds, text FROM docs ORDER BY id")
            .map_err(|e| e.to_string())?;
        st.query_map([], |r| {
            Ok(Doc {
                id: r.get(0)?,
                word: r.get(1)?,
                kinds: r.get(2)?,
                text: r.get(3)?,
            })
        })
        .and_then(Iterator::collect)
        .map_err(|e| e.to_string())
    }
}

fn found(r: &rusqlite::Row<'_>) -> rusqlite::Result<Found> {
    Ok(Found {
        word: r.get(0)?,
        kind: r.get(1)?,
        text: r.get(2)?,
        names: r.get(3)?,
    })
}

/// The first of each word, `limit` words at most.
fn best_per_word(found: impl Iterator<Item = Found>, limit: usize) -> Vec<Found> {
    let mut seen = HashSet::new();
    found
        .filter(|f| seen.insert(f.word.clone()))
        .take(limit)
        .collect()
}

#[cfg(test)]
mod tests;
