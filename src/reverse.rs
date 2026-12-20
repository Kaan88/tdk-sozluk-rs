//! Reverse search (the "Anlamdan bul" / "By meaning" tab): the words whose meaning a description fits, for a word one
//! cannot bring to mind ("korkmak açık yer" → `agorafobi`).
//!
//! Two rankings are merged ([`merge`], reciprocal rank fusion):
//!
//! - **Words** ([`Engine::search_words`]): SQLite FTS5 over every meaning and example of the offline
//!   dictionary, built by this app from `gtsy.sqlite` into its own `reverse.sqlite` ([`build`]).
//!   Turkish words take their endings on the stem, so each word is kept by its first five letters
//!   with Turkish letters folded to plain ones (`kemikleri` and `kemiğin` → `kemik`, `köpek` →
//!   `kopek`): a crude stemmer, but the one that holds up best for Turkish retrieval (F5
//!   stemming, Can et al. 2008). A shorter query word matches as a prefix.
//! - **Meaning** ([`Semantic`]): static word vectors (a model2vec model distilled to the words of
//!   the dictionary by `tools/build-reverse-vectors.py`, file [`VECTORS`]): a text is the mean of
//!   its words' vectors, and the meanings nearest the description's come first. It finds
//!   meanings that say it in other words. Without the file only the first ranking is used.
//!
//! The vectors of the meanings are made when the file is loaded (a mean of word vectors is
//! cheap), not kept on disk: a new dictionary needs nothing more than its own `reverse.sqlite`.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::dict::{inflate, parse};
use crate::turkish::{lower, search_key};

/// The app's index, in its data folder.
pub const FILE: &str = "reverse.sqlite";
/// The word vectors, in the data folder, when there are any.
pub const VECTORS: &str = "reverse-vectors.bin";
/// Raised when the index's shape or what goes in it changes: an index of another version is
/// built again.
const VERSION: i64 = 1;
/// How many letters of a word are kept.
const STEM: usize = 5;
/// An example counts this much against the meaning itself.
const EXAMPLE_WEIGHT: f64 = 0.25;
/// The least cosine of a meaning the vectors put forward: below it a meaning shares too little
/// with the description to show. Not tuned on a real model yet.
const MIN_SIMILARITY: f32 = 0.3;
/// Reciprocal rank fusion's constant: how little the first places weigh more than the next.
const RRF_K: f64 = 60.0;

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

/// The word type of a meaning: its group's, else its first tag that names one.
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
         CREATE TABLE docs(id INTEGER PRIMARY KEY, word TEXT NOT NULL, kind TEXT NOT NULL,
                           text TEXT NOT NULL);
         CREATE VIRTUAL TABLE fts USING fts5(meaning, example, content='',
                                             tokenize='unicode61 remove_diacritics 0');",
    )
    .map_err(|e| e.to_string())?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    {
        let mut doc = tx
            .prepare("INSERT INTO docs(id, word, kind, text) VALUES (?1, ?2, ?3, ?4)")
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
                    if text.is_empty() || !m.targets.is_empty() || text.starts_with('►') {
                        continue;
                    }
                    if !seen.insert((e.headword.clone(), text.to_string())) {
                        continue;
                    }
                    let example = m.example.as_ref().map_or("", |(t, _)| t.as_str());
                    n += 1;
                    doc.execute(params![n as i64, e.headword, kind_of(m, e.proper), text])
                        .map_err(|e| e.to_string())?;
                    fts.execute(params![n as i64, stems(text), stems(example)])
                        .map_err(|e| e.to_string())?;
                }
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
    Ok(n)
}

/// One word found, with the meaning that fits best.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub word: String,
    pub kind: String,
    pub text: String,
}

/// The opened index, and the meaning vectors when they are loaded.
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

    /// The FTS5 query of a description: each word's stem as a prefix, any of them.
    fn match_query(query: &str) -> Option<String> {
        let mut seen = HashSet::new();
        let terms: Vec<String> = words(query)
            .iter()
            .map(|w| stem(w))
            .filter(|s| seen.insert(s.clone()))
            .map(|s| format!("\"{}\"*", s.replace('"', "")))
            .collect();
        (!terms.is_empty()).then(|| terms.join(" OR "))
    }

    /// The words whose meanings share the most of the description's words, best first: BM25
    /// over the meanings, an example weighing [`EXAMPLE_WEIGHT`]. `kind` keeps one word type.
    pub fn search_words(&self, query: &str, kind: Option<&str>, limit: usize) -> Vec<Found> {
        let Some(q) = Engine::match_query(query) else {
            return Vec::new();
        };
        let sql = format!(
            "SELECT docs.word, docs.kind, docs.text FROM fts JOIN docs ON docs.id = fts.rowid
             WHERE fts MATCH ?1 AND (?2 IS NULL OR docs.kind = ?2)
             ORDER BY bm25(fts, 1.0, {EXAMPLE_WEIGHT}) LIMIT ?3"
        );
        let Ok(mut st) = self.db.prepare_cached(&sql) else {
            return Vec::new();
        };
        let rows = st.query_map(params![q, kind, (limit * 8) as i64], |r| {
            Ok(Found {
                word: r.get(0)?,
                kind: r.get(1)?,
                text: r.get(2)?,
            })
        });
        best_per_word(rows.into_iter().flatten().flatten(), limit)
    }

    /// Every meaning: (word, kind, text), in the index's order, for [`Semantic::new`].
    fn meanings(&self) -> Vec<(String, String, String)> {
        let Ok(mut st) = self
            .db
            .prepare("SELECT word, kind, text FROM docs ORDER BY id")
        else {
            return Vec::new();
        };
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }
}

/// The first of each word, `limit` words at most.
fn best_per_word(found: impl Iterator<Item = Found>, limit: usize) -> Vec<Found> {
    let mut seen = HashSet::new();
    found
        .filter(|f| seen.insert(f.word.clone()))
        .take(limit)
        .collect()
}

/// Merges rankings by reciprocal rank fusion: a word scores `1 / (60 + place)` in each list it is
/// in, and the scores add. A word in both lists rises above one high in only one. Ties keep the
/// order of the first list.
pub fn merge(lists: &[Vec<Found>], limit: usize) -> Vec<Found> {
    let mut score: HashMap<String, f64> = HashMap::new();
    let mut first: Vec<Found> = Vec::new();
    for list in lists {
        for (rank, f) in list.iter().enumerate() {
            let s = score.entry(f.word.clone()).or_insert_with(|| {
                first.push(f.clone());
                0.0
            });
            *s += 1.0 / (RRF_K + rank as f64 + 1.0);
        }
    }
    let mut out: Vec<(usize, Found)> = first.into_iter().enumerate().collect();
    out.sort_by(|(i, a), (j, b)| {
        score[&b.word]
            .partial_cmp(&score[&a.word])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(i.cmp(j))
    });
    out.into_iter().map(|(_, f)| f).take(limit).collect()
}

// ---- meaning vectors ----------------------------------------------------------------------

/// The start of a vectors file.
const MAGIC: &[u8; 8] = b"SZVEC1\n\0";
/// The most a vectors file may be: a broken one stops here.
const MAX_VECTORS: u64 = 1 << 30;

/// Static word vectors: for each word form (Turkish lower case) and each stem (`~` and
/// [`stem`]'s form), a vector of `dim` numbers kept as bytes with a scale per row.
///
/// The file: [`MAGIC`], `dim` and `count` (u32, little-endian), then `count` names (a u16 length
/// and UTF-8), then `count * dim` signed bytes, then `count` scales (f32).
pub struct Vectors {
    pub dim: usize,
    index: HashMap<String, u32>,
    data: Vec<i8>,
    scales: Vec<f32>,
}

impl Vectors {
    pub fn read(path: &Path) -> Result<Vectors, String> {
        let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        f.take(MAX_VECTORS + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_VECTORS {
            return Err("the vectors file is larger than expected".into());
        }
        Vectors::parse(&bytes)
    }

    pub fn parse(b: &[u8]) -> Result<Vectors, String> {
        let bad = || "not a vectors file".to_string();
        if b.len() < 16 || &b[..8] != MAGIC {
            return Err(bad());
        }
        let u32_at = |i: usize| -> Option<u32> {
            Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
        };
        let dim = u32_at(8).ok_or_else(bad)? as usize;
        let count = u32_at(12).ok_or_else(bad)? as usize;
        if dim == 0 || dim > 4096 {
            return Err(bad());
        }
        let mut at = 16;
        let mut index = HashMap::with_capacity(count);
        for i in 0..count {
            let len =
                u16::from_le_bytes(b.get(at..at + 2).ok_or_else(bad)?.try_into().unwrap()) as usize;
            at += 2;
            let name =
                std::str::from_utf8(b.get(at..at + len).ok_or_else(bad)?).map_err(|_| bad())?;
            at += len;
            index.insert(name.to_string(), i as u32);
        }
        let n = count.checked_mul(dim).ok_or_else(bad)?;
        let data: Vec<i8> = b
            .get(at..at + n)
            .ok_or_else(bad)?
            .iter()
            .map(|&x| x as i8)
            .collect();
        at += n;
        let scales: Vec<f32> = b
            .get(at..at + 4 * count)
            .ok_or_else(bad)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect();
        if at + 4 * count != b.len() {
            return Err(bad());
        }
        Ok(Vectors {
            dim,
            index,
            data,
            scales,
        })
    }

    /// The row of a word: its own form, else its stem's.
    fn row(&self, word: &str) -> Option<usize> {
        self.index
            .get(word)
            .or_else(|| self.index.get(&format!("~{}", stem(word))))
            .map(|&i| i as usize)
    }

    /// A text's vector: the mean of its words' vectors, of length one. `None` when no word of it
    /// is known.
    pub fn embed(&self, text: &str) -> Option<Vec<f32>> {
        let mut v = vec![0.0_f32; self.dim];
        let mut n = 0;
        for w in words(text) {
            if let Some(r) = self.row(&w) {
                let s = self.scales[r];
                for (a, &x) in v
                    .iter_mut()
                    .zip(&self.data[r * self.dim..(r + 1) * self.dim])
                {
                    *a += f32::from(x) * s;
                }
                n += 1;
            }
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        (n > 0 && norm > 0.0).then(|| v.into_iter().map(|x| x / norm).collect())
    }
}

/// The meanings' vectors, made from [`Vectors`] when loaded: one row of bytes per meaning
/// (the unit vector times 127).
pub struct Semantic {
    vectors: Vectors,
    rows: Vec<i8>,
    /// Each row's meaning: (word, kind, text).
    meanings: Vec<(String, String, String)>,
}

impl Semantic {
    /// The vectors of every meaning of `engine`'s index. A meaning none of whose words is known
    /// gets a row of zeros and is never near.
    pub fn new(engine: &Engine, vectors: Vectors) -> Semantic {
        let meanings = engine.meanings();
        let dim = vectors.dim;
        let mut rows = vec![0_i8; meanings.len() * dim];
        for (i, (_, _, text)) in meanings.iter().enumerate() {
            if let Some(v) = vectors.embed(text) {
                for (d, x) in rows[i * dim..(i + 1) * dim].iter_mut().zip(v) {
                    *d = (x * 127.0).round().clamp(-127.0, 127.0) as i8;
                }
            }
        }
        Semantic {
            vectors,
            rows,
            meanings,
        }
    }

    /// Bytes held, for the Settings page.
    pub fn size(&self) -> usize {
        self.rows.len() + self.vectors.data.len() + 4 * self.vectors.scales.len()
    }

    /// The words whose meanings are nearest the description's, best first.
    pub fn search(&self, query: &str, kind: Option<&str>, limit: usize) -> Vec<Found> {
        let Some(q) = self.vectors.embed(query) else {
            return Vec::new();
        };
        let dim = self.vectors.dim;
        let mut scored: Vec<(f32, usize)> = self
            .rows
            .chunks_exact(dim)
            .enumerate()
            .filter(|(i, _)| kind.is_none_or(|k| self.meanings[*i].1 == k))
            .map(|(i, row)| {
                let dot: f32 = row.iter().zip(&q).map(|(&a, b)| f32::from(a) * b).sum();
                (dot, i)
            })
            .filter(|(s, _)| *s >= MIN_SIMILARITY * 127.0)
            .collect();
        let keep = (limit * 8).min(scored.len());
        if keep == 0 {
            return Vec::new();
        }
        scored.select_nth_unstable_by(keep - 1, |a, b| b.0.total_cmp(&a.0));
        scored.truncate(keep);
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        best_per_word(
            scored.into_iter().map(|(_, i)| {
                let (word, kind, text) = &self.meanings[i];
                Found {
                    word: word.clone(),
                    kind: kind.clone(),
                    text: text.clone(),
                }
            }),
            limit,
        )
    }
}

/// Both rankings merged, or the words' alone without vectors.
pub fn search(
    engine: &Engine,
    semantic: Option<&Semantic>,
    query: &str,
    kind: Option<&str>,
    limit: usize,
) -> Vec<Found> {
    let by_words = engine.search_words(query, kind, limit * 2);
    match semantic {
        Some(sem) => merge(&[by_words, sem.search(query, kind, limit * 2)], limit),
        None => by_words.into_iter().take(limit).collect(),
    }
}

#[cfg(test)]
mod tests;
