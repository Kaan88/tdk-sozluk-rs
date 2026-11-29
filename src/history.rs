//! How an entry used to read: the notes shown under it ("Meaning 3 was added after 2019") and the
//! bar for a spelling TDK no longer has. They come from `history.sqlite`, built by
//! `tools/build-history.py` and kept apart from `gts.sqlite`, which holds only the current entries.
//! The file is optional; without it the app shows entries as it always did.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::dict::{Entry, Lookup, inflate, keep_asked, parse};
use crate::lang::{en, tl};
use crate::tf;
use crate::turkish::{lower, year_ablative, year_dative};

/// The most lines the notes box holds.
const MAX_NOTES: usize = 4;
/// The most removed meanings told of.
const MAX_REMOVED: usize = 2;
/// How alike two meanings' texts are (Dice coefficient on letter pairs) for the one to be the other
/// reworded.
const SIMILAR: f32 = 0.6;
/// A removed meaning is quoted up to this many characters.
const QUOTE: usize = 60;

/// Where `history.sqlite` may be: `$SOZLUK_HISTORY` (an explicit choice), the app's data folder
/// (where downloads land, so a stale copy beside the program cannot hide them), beside the program.
pub fn find_history_db(data_dir: Option<&Path>) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    pick_history(
        std::env::var_os("SOZLUK_HISTORY").map(PathBuf::from),
        data_dir,
        exe.as_deref().and_then(Path::parent),
    )
}

/// The first of the three places that has the file, in that order.
fn pick_history(
    env: Option<PathBuf>,
    data_dir: Option<&Path>,
    exe_dir: Option<&Path>,
) -> Option<PathBuf> {
    let c = env
        .into_iter()
        .chain(data_dir.map(|d| d.join("history.sqlite")))
        .chain(exe_dir.map(|d| d.join("history.sqlite")));
    c.into_iter().find(|p| p.is_file())
}

/// One form an entry had.
#[derive(Clone, Debug)]
struct Version {
    last: String,
    sources: String,
    texts: Vec<String>,
    plain: Vec<String>,
}

impl Version {
    fn new(last: String, sources: String, texts: Vec<String>) -> Version {
        let plain = texts.iter().map(|t| plain(t)).collect();
        Version {
            last,
            sources,
            texts,
            plain,
        }
    }

    /// A copy of the site's page only can miss homographs, so what it lacks proves nothing.
    fn wayback_only(&self) -> bool {
        self.sources.split(',').all(|s| s.trim() == "Wayback")
    }
}

/// How a word's spelling changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Respelt {
    /// It was two words and is one now.
    Apart,
    /// It was one word and is two now.
    Together,
    Other,
}

/// One line of the notes box. Kept as data, so a change of language rewords it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Written differently until `year`.
    Spelling {
        how: Respelt,
        old: String,
        year: String,
    },
    /// Meanings (numbered as the page numbers them; `label` names the entry when there are several)
    /// that were not there in the forms up to `year`.
    Added {
        label: Option<String>,
        nums: Vec<usize>,
        year: String,
    },
    /// `olds` are the meanings' texts, as TDK wrote them in the form the note dates from, one for
    /// each number (what the click on the line shows).
    Reworded {
        label: Option<String>,
        nums: Vec<usize>,
        year: String,
        olds: Vec<String>,
    },
    Removed {
        text: String,
        year: String,
    },
    /// The changes that did not fit.
    More(usize),
}

/// A word TDK no longer spells so, and what replaced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldSpelling {
    pub typed: String,
    pub new: String,
    pub year: String,
}

impl OldSpelling {
    pub fn text(&self) -> String {
        tf!(
            "\u{201c}{0}\u{201d} {1} böyle yazılıyordu; bugün: {2}",
            "\u{201c}{0}\u{201d} was written this way until {1}; today: {2}",
            self.typed,
            until(&self.year),
            self.new
        )
    }
}

/// "until 2019": the bare year after the English "until", "2019'a kadar" in Turkish.
fn until(year: &str) -> String {
    if en() {
        year.to_string()
    } else {
        format!("{} kadar", year_dative(year))
    }
}

/// The numbers as a sentence: `3`, `3 and 4`, `1, 3 and 4` (Turkish `3. ve 4.`).
fn number_list(nums: &[usize]) -> String {
    let (and, dot) = if en() { ("and", "") } else { ("ve", ".") };
    let item = |n: &usize| format!("{n}{dot}");
    match nums {
        [] => String::new(),
        [one] => item(one),
        [head @ .., last] => format!(
            "{} {and} {}",
            head.iter().map(item).collect::<Vec<_>>().join(", "),
            item(last)
        ),
    }
}

/// "Meanings 3 and 4 were added after 2019."
fn meanings_note(label: &Option<String>, nums: &[usize], year: &str, reworded: bool) -> String {
    let list = number_list(nums);
    let one = nums.len() == 1;
    let text = if en() {
        let verb = if reworded { "reworded" } else { "added" };
        if one {
            format!("Meaning {list} was {verb} after {year}.")
        } else {
            format!("Meanings {list} were {verb} after {year}.")
        }
    } else {
        let verb = if reworded {
            "yeniden yazıldı"
        } else {
            "eklendi"
        };
        let plural = if one { "" } else { "lar" };
        format!("{list} anlam{plural} {} sonra {verb}.", year_ablative(year))
    };
    match label {
        Some(l) => format!("{l}: {text}"),
        None => text,
    }
}

impl Note {
    pub fn text(&self) -> String {
        match self {
            Note::Spelling { how, old, year } => match how {
                Respelt::Apart => tf!(
                    "{1} ayrı yazılıyordu: \u{201c}{0}\u{201d}.",
                    "Written as two words until {1}: \u{201c}{0}\u{201d}.",
                    old,
                    until(year)
                ),
                Respelt::Together => tf!(
                    "{1} bitişik yazılıyordu: \u{201c}{0}\u{201d}.",
                    "Written as one word until {1}: \u{201c}{0}\u{201d}.",
                    old,
                    until(year)
                ),
                Respelt::Other => tf!(
                    "{1} \u{201c}{0}\u{201d} diye yazılıyordu.",
                    "Written \u{201c}{0}\u{201d} until {1}.",
                    old,
                    until(year)
                ),
            },
            Note::Added { label, nums, year } => meanings_note(label, nums, year, false),
            Note::Reworded {
                label, nums, year, ..
            } => meanings_note(label, nums, year, true),
            Note::Removed { text, year } => tf!(
                "{1} sonra bir anlam çıkarıldı: \u{201c}{0}\u{201d}.",
                "A meaning was removed after {1}: \u{201c}{0}\u{201d}.",
                text,
                if en() {
                    year.clone()
                } else {
                    year_ablative(year)
                }
            ),
            Note::More(n) => tf!("…ve {} değişiklik daha.", "…and {} more changes.", n),
        }
    }

    /// The older wording a reworded line can show, a row for each meaning: "2019 · “text”" (with
    /// several meanings "1 · 2019 · “text”").
    pub fn old_rows(&self) -> Vec<String> {
        match self {
            Note::Reworded {
                nums, year, olds, ..
            } => nums
                .iter()
                .zip(olds)
                .filter(|(_, t)| !t.is_empty())
                .map(|(n, t)| {
                    if nums.len() == 1 {
                        format!("{year} \u{b7} \u{201c}{t}\u{201d}")
                    } else {
                        format!("{n} \u{b7} {year} \u{b7} \u{201c}{t}\u{201d}")
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// The year of a date (`2019-06-06` → `2019`).
fn year(date: &str) -> String {
    date.chars().take(4).collect()
}

// ---- comparing meanings ---------------------------------------------------------------------

/// A meaning's text as it is compared: no "►" or "bk.", Turkish lower case, no circumflexes, every
/// run of other characters one space.
fn plain(s: &str) -> String {
    let s = lower(&s.replace('►', " ").replace("bk.", " "));
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars() {
        let c = match c {
            'â' => 'a',
            'î' => 'i',
            'û' => 'u',
            'ô' => 'o',
            c => c,
        };
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

/// 2·(pairs in common) / (pairs of a + pairs of b), on pairs of neighbouring characters.
fn dice(a: &str, b: &str) -> f32 {
    fn pairs(s: &str) -> HashMap<(char, char), usize> {
        let cs: Vec<char> = s.chars().collect();
        let mut m = HashMap::new();
        for w in cs.windows(2) {
            *m.entry((w[0], w[1])).or_insert(0) += 1;
        }
        m
    }
    let (pa, pb) = (pairs(a), pairs(b));
    let total: usize = pa.values().sum::<usize>() + pb.values().sum::<usize>();
    if total == 0 {
        return 0.0;
    }
    let common: usize = pa
        .iter()
        .map(|(k, n)| (*n).min(pb.get(k).copied().unwrap_or(0)))
        .sum();
    2.0 * common as f32 / total as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Match {
    None,
    Similar,
    Exact,
}

/// Whether two meanings read alike: a Dice coefficient of at least `SIMILAR`, or one only the start of
/// the other (a clause dropped or added at the end).
fn alike(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let starts = short.len() >= 4
        && long
            .strip_prefix(short)
            .is_some_and(|rest| rest.starts_with(' '));
    starts || dice(a, b) >= SIMILAR
}

/// How well the meaning `p` is found among `plains` (an exact match wins over a similar one).
fn find_in(p: &str, plains: &[String]) -> Match {
    if plains.iter().any(|q| q == p) {
        Match::Exact
    } else if plains.iter().any(|q| alike(p, q)) {
        Match::Similar
    } else {
        Match::None
    }
}

/// The notes on the meanings of `entries` from the forms `hist` (oldest first) had.
///
/// `entries` are the page's entries that share one headword, each with its place among all of the
/// page's (`many`: there are several, so the notes name the entry). `hist` holds only the forms of
/// that headword: forms of another one are not its own.
fn meaning_notes(entries: &[(usize, &Entry)], many: bool, hist: &[Version]) -> Vec<Note> {
    if hist.is_empty() {
        return Vec::new();
    }
    let last = hist.len() - 1;
    // The meanings as the page numbers them: each entry from 1.
    let mut cur: Vec<(Option<String>, usize, String)> = Vec::new();
    for (ei, e) in entries {
        let label = many.then(|| format!("{} {}", e.headword, ei + 1));
        for (mi, m) in e.meanings.iter().enumerate() {
            cur.push((label.clone(), mi + 1, plain(&m.text)));
        }
    }
    // (reworded, entry, number, year, form it was added after, the old text) of each meaning that
    // changed.
    let mut changed: Vec<Changed> = Vec::new();
    for (i, (label, n, p)) in cur.iter().enumerate() {
        if p.is_empty() {
            continue;
        }
        // An old meaning that another of today's meanings has as it is cannot be this one's old
        // wording: a new meaning worded like an old one is an addition.
        let eligible =
            |q: &String| q == p || !cur.iter().enumerate().any(|(j, c)| j != i && c.2 == *q);
        let m: Vec<Match> = hist
            .iter()
            .map(|v| {
                let own: Vec<String> = v.plain.iter().filter(|q| eligible(q)).cloned().collect();
                find_in(p, &own)
            })
            .collect();
        // Added after the newest form that lacks it: a copy of the site's page only can miss
        // homographs, so its gaps prove nothing.
        let missing = (0..=last)
            .rev()
            .find(|&v| m[v] == Match::None && !hist[v].wayback_only());
        let mut old = None;
        let (reworded, at) = match missing {
            Some(v) => (false, v),
            None => {
                // Reworded after the newest form that only has something like it, unless an older
                // form has it as it is (the text went back).
                // A copy of the site's page only can have parse artefacts: it does not count.
                let Some(similar) = (0..=last)
                    .rev()
                    .find(|&v| m[v] == Match::Similar && !hist[v].wayback_only())
                else {
                    continue;
                };
                if (0..similar).any(|v| m[v] == Match::Exact) {
                    continue;
                }
                // What it was worded as: the likeliest of that form's meanings.
                let form = &hist[similar];
                old = form
                    .plain
                    .iter()
                    .zip(&form.texts)
                    .filter(|(q, _)| eligible(q) && alike(p, q))
                    .max_by(|a, b| dice(p, a.0).total_cmp(&dice(p, b.0)))
                    .map(|(_, t)| old_wording(t));
                (true, similar)
            }
        };
        changed.push(Changed {
            reworded,
            label: label.clone(),
            n: *n,
            year: year(&hist[at].last),
            at,
            old,
        });
    }

    // Removed: a meaning of some form that neither today's entry nor any newer form has, not even
    // reworded. A copy of the site's page only says nothing of what it lacks.
    let cur_plains: Vec<String> = cur.into_iter().map(|c| c.2).collect();
    let mut removed: Vec<(usize, String, Note)> = Vec::new();
    for (v, form) in hist.iter().enumerate().rev() {
        if form.wayback_only() {
            continue;
        }
        for (text, p) in form.texts.iter().zip(&form.plain) {
            // A meaning that the old form itself has as it is, besides this one, is no rewording
            // of it: a similar survivor does not hide its removal.
            let others = |q: &&String| *q == p || !form.plain.contains(*q);
            let now: Vec<String> = cur_plains.iter().filter(others).cloned().collect();
            let gone = !p.is_empty()
                && find_in(p, &now) == Match::None
                && hist[v + 1..].iter().all(|w| {
                    let newer: Vec<String> = w.plain.iter().filter(others).cloned().collect();
                    find_in(p, &newer) == Match::None
                });
            if gone {
                removed.push((
                    v,
                    old_wording(text),
                    Note::Removed {
                        text: quote(text),
                        year: year(&form.last),
                    },
                ));
            }
        }
    }

    // One meaning rewritten shows as one added and one removed in the same step: tell it once, as
    // reworded. Only within one step: the meaning added after the form the removed one was in. The
    // k-th added meaning pairs with the k-th removed one.
    removed.retain(
        |(v, text, _)| match changed.iter_mut().find(|c| !c.reworded && c.at == *v) {
            Some(c) => {
                c.reworded = true;
                c.old = Some(text.clone());
                false
            }
            None => true,
        },
    );
    let removed: Vec<Note> = removed.into_iter().map(|r| r.2).take(MAX_REMOVED).collect();

    // (reworded, entry, year) → the numbers and old texts; added sorts before reworded.
    type Group = BTreeMap<(bool, Option<String>, String), Vec<(usize, String)>>;
    let mut groups: Group = BTreeMap::new();
    for c in changed {
        groups
            .entry((c.reworded, c.label, c.year))
            .or_default()
            .push((c.n, c.old.unwrap_or_default()));
    }
    let mut out: Vec<Note> = groups
        .into_iter()
        .map(|((reworded, label, year), got)| {
            let (nums, olds): (Vec<usize>, Vec<String>) = got.into_iter().unzip();
            if reworded {
                Note::Reworded {
                    label,
                    nums,
                    year,
                    olds,
                }
            } else {
                Note::Added { label, nums, year }
            }
        })
        .collect();
    out.extend(removed);
    out
}

/// A meaning that changed: whether it is told as reworded (else added), which entry and number,
/// the year of the form the note dates from (`at`, its index), and the old text.
struct Changed {
    reworded: bool,
    label: Option<String>,
    n: usize,
    year: String,
    at: usize,
    old: Option<String>,
}

/// An old meaning as TDK wrote it, without the cross-reference mark that may lead it.
fn old_wording(text: &str) -> String {
    text.replace('►', "").trim().to_string()
}

/// A meaning's first characters, cut with an ellipsis when it is longer.
fn quote(s: &str) -> String {
    let s = s.replace('►', "");
    let s = s.trim();
    if s.chars().count() > QUOTE {
        let cut: String = s.chars().take(QUOTE).collect();
        format!("{}…", cut.trim_end())
    } else {
        s.to_string()
    }
}

// ---- the database ---------------------------------------------------------------------------

/// `history.sqlite`, open read-only.
pub struct History {
    conn: Connection,
    /// How many headwords it has, and when it was built (`meta`), for the Settings tab.
    pub words: u64,
    pub built: String,
}

impl History {
    pub fn open(data_dir: Option<&Path>) -> Option<History> {
        let path = find_history_db(data_dir)?;
        let conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        History::check(conn)
    }

    /// Gives back the database's page cache ([`crate::dict::shrink`]).
    pub fn release_memory(&self) {
        crate::dict::shrink(&self.conn);
    }

    /// A file that is not a history database is no history: no notes rather than an error at
    /// every word.
    fn check(conn: Connection) -> Option<History> {
        conn.prepare("SELECT last, sources, meanings FROM versions WHERE word = ''")
            .ok()?;
        conn.prepare("SELECT old, new, first_new FROM spellings WHERE new = ''")
            .ok()?;
        let words = conn
            .query_row("SELECT COUNT(DISTINCT word) FROM versions", [], |r| {
                r.get::<_, i64>(0)
            })
            .map_or(0, |n| n.max(0) as u64);
        let built = conn
            .query_row("SELECT value FROM meta WHERE key = 'built'", [], |r| {
                r.get::<_, String>(0)
            })
            .map(|b| day(&b))
            .unwrap_or_default();
        Some(History { conn, words, built })
    }

    fn versions(&self, word: &str) -> Vec<Version> {
        let Ok(mut st) = self
            .conn
            .prepare("SELECT last, sources, meanings FROM versions WHERE word = ?1")
        else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map([word], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) else {
            return Vec::new();
        };
        rows.flatten()
            .map(|(last, sources, meanings)| {
                Version::new(
                    last,
                    sources,
                    serde_json::from_str(&meanings).unwrap_or_default(),
                )
            })
            .collect()
    }

    /// (old, first_new) of each spelling row whose `new` is `word`.
    fn spelled_before(&self, word: &str) -> Vec<(String, String)> {
        let Ok(mut st) = self
            .conn
            .prepare("SELECT old, first_new FROM spellings WHERE new = ?1 ORDER BY first_new")
        else {
            return Vec::new();
        };
        st.query_map([word], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// For a word TDK does not have: the spelling that replaced it, if that is a headword.
    pub fn old_spelling(
        &self,
        typed: &str,
        is_headword: impl Fn(&str) -> bool,
    ) -> Option<OldSpelling> {
        let l = lower(typed);
        let mut st = self
            .conn
            .prepare("SELECT old, new, first_new FROM spellings WHERE old = ?1 OR old = ?2")
            .ok()?;
        let rows: Vec<(String, String, String)> = st
            .query_map([typed, l.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .ok()?
            .flatten()
            .collect();
        let mut seen = HashSet::new();
        rows.into_iter()
            .filter(|(old, new, _)| lower(old) == l && seen.insert(new.clone()))
            .find(|(_, new, _)| is_headword(new))
            .map(|(_, new, first_new)| OldSpelling {
                typed: typed.to_string(),
                new,
                year: year(&first_new),
            })
    }
}

/// The notes for the entries open under `word`: at most four lines, the last one counting what
/// did not fit. `history` is the archive, `replaced` the newer entries the server keeps;
/// `is_headword` says whether a spelling is a headword today (then it was not "written so until"
/// some year: it still is, and its forms are its own).
///
/// The meanings are compared entry by entry, each only with the forms of its own headword (and of
/// the spellings that gave way to it): `ali` and `Ali` are not compared with each other's.
pub fn notes(
    history: Option<&History>,
    replaced: Option<&Replaced>,
    word: &str,
    entries: &[Entry],
    is_headword: impl Fn(&str) -> bool,
) -> Vec<Note> {
    let mut names = vec![word.to_string()];
    for e in entries {
        if !names.contains(&e.headword) {
            names.push(e.headword.clone());
        }
    }
    let mut out = Vec::new();
    let mut told: Vec<String> = Vec::new();
    // Each name's old spellings.
    let mut olds_of: HashMap<&str, Vec<String>> = HashMap::new();
    for n in &names {
        let mut olds = Vec::new();
        for (old, first_new) in history.map_or_else(Vec::new, |h| h.spelled_before(n)) {
            if is_headword(&old) {
                continue;
            }
            if !told.contains(&old) {
                let how = match (old.contains(' '), n.contains(' ')) {
                    (true, false) => Respelt::Apart,
                    (false, true) => Respelt::Together,
                    _ => Respelt::Other,
                };
                out.push(Note::Spelling {
                    how,
                    old: old.clone(),
                    year: year(&first_new),
                });
                told.push(old.clone());
            }
            olds.push(old);
        }
        olds_of.insert(n, olds);
    }
    // The entries of each headword, in the order they appear.
    let many = entries.len() > 1;
    let mut groups: Vec<(&str, Vec<(usize, &Entry)>)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        match groups.iter_mut().find(|g| g.0 == e.headword) {
            Some(g) => g.1.push((i, e)),
            None => groups.push((&e.headword, vec![(i, e)])),
        }
    }
    let heads: Vec<&str> = groups.iter().map(|g| g.0).collect();
    for (head, group) in &groups {
        // The old spellings' forms count as the word's own.
        let mut hist: Vec<Version> = Vec::new();
        let olds = olds_of.get(head).map_or(&[][..], Vec::as_slice);
        for n in std::iter::once(*head).chain(olds.iter().map(String::as_str)) {
            hist.extend(history.map_or_else(Vec::new, |h| h.versions(n)));
            hist.extend(replaced.map_or_else(Vec::new, |r| r.versions(n, &heads)));
        }
        hist.sort_by(|a, b| a.last.cmp(&b.last));
        out.extend(meaning_notes(group, many, &hist));
    }
    if out.len() > MAX_NOTES {
        let more = out.len() - (MAX_NOTES - 1);
        out.truncate(MAX_NOTES - 1);
        out.push(Note::More(more));
    }
    out
}

/// The entries the server saw TDK replace or remove, as `replaced.sqlite` (read-only).
pub struct Replaced {
    conn: Connection,
}

/// An entry TDK no longer has, as it was last seen.
#[derive(Clone, Debug)]
pub struct Removed {
    /// `Lookup::Found` of the old entries, so the page draws them like current ones.
    pub lookup: Lookup,
    pub fetched: String,
    pub replaced: String,
}

/// A date as shown: `dump 2024-03-29` and `2026-12-01 04:35:54` both become the day.
fn day(s: &str) -> String {
    s.trim()
        .trim_start_matches("dump")
        .trim()
        .chars()
        .take(10)
        .collect()
}

impl Removed {
    pub fn notice(&self) -> String {
        tf!(
            "TDK'de artık yok. Son görülme: {}; kaldırılma: {}.",
            "TDK no longer has this entry. Last seen: {}; removed: {}.",
            day(&self.fetched),
            day(&self.replaced)
        )
    }
}

impl Replaced {
    pub fn open(data_dir: Option<&Path>) -> Option<Replaced> {
        let path = data_dir?.join("replaced.sqlite");
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        Replaced::check(conn)
    }

    /// Gives back the database's page cache ([`crate::dict::shrink`]).
    pub fn release_memory(&self) {
        crate::dict::shrink(&self.conn);
    }

    fn check(conn: Connection) -> Option<Replaced> {
        conn.prepare("SELECT data, fetched, replaced, now FROM replaced WHERE word = ''")
            .ok()?;
        Some(Replaced { conn })
    }

    /// (old answer, fetched, replaced, now) of the rows for `word`, newest replacement first: the
    /// word as stored, then in Turkish lower case.
    fn rows(&self, word: &str) -> Vec<(Vec<u8>, String, String, String)> {
        let Ok(mut st) = self.conn.prepare(
            "SELECT data, fetched, replaced, now FROM replaced
             WHERE word = ?1 OR word = ?2 ORDER BY replaced DESC",
        ) else {
            return Vec::new();
        };
        st.query_map([word, lower(word).as_str()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// The entries of the rows where the entry changed, as forms it had: seen last when TDK
    /// gave that answer (`fetched`), so a meaning that differs from it was changed after then.
    ///
    /// `heads` are the headwords on the page: an old answer with only an entry spelled as another
    /// of them has no form of `word`.
    fn versions(&self, word: &str, heads: &[&str]) -> Vec<Version> {
        self.rows(word)
            .into_iter()
            .filter(|(_, _, _, now)| now == "ok")
            .filter_map(|(data, fetched, _, _)| {
                let mut es = parse(&inflate(&data)?)?;
                // TDK's answer for a word brings others spelled like it (`hala`: `hâlâ`): only
                // the entries of this word are its forms, as in the lookup.
                // Exactly as spelled, when there are any: `ali` and `Ali` are two entries of one
                // answer, and neither is the other's form.
                if es.iter().any(|e| e.headword == word) {
                    es.retain(|e| e.headword == word);
                } else {
                    keep_asked(&mut es, word);
                    // An entry spelled exactly as another headword of the page is that one's.
                    es.retain(|e| !heads.contains(&e.headword.as_str()));
                    if es.is_empty() {
                        return None;
                    }
                }
                let texts = es
                    .iter()
                    .flat_map(|e| e.meanings.iter().map(|m| m.text.clone()))
                    .collect();
                Some(Version::new(day(&fetched), "replaced".into(), texts))
            })
            .collect()
    }

    /// For a word TDK no longer has: its last entry.
    pub fn removed(&self, word: &str) -> Option<Removed> {
        let (data, fetched, replaced, _) = self
            .rows(word)
            .into_iter()
            .find(|(_, _, _, now)| now == "notfound")?;
        let entries = parse(&inflate(&data)?)?;
        Some(Removed {
            lookup: Lookup::Found(entries),
            fetched,
            replaced,
        })
    }
}

/// Where `history.sqlite` may be put, as this platform names the places.
fn no_history_text() -> &'static str {
    if cfg!(windows) {
        tl(
            "history.sqlite bulunamadı; geçmiş notları gösterilmez. Dosyayı sozluk.exe'nin yanına ya da %LOCALAPPDATA%\\sozluk klasörüne koyun ya da SOZLUK_HISTORY'yi ayarlayın.",
            "No history.sqlite found, so there are no history notes. Put the file next to sozluk.exe or in %LOCALAPPDATA%\\sozluk, or set SOZLUK_HISTORY.",
        )
    } else if cfg!(target_os = "macos") {
        tl(
            "history.sqlite bulunamadı; geçmiş notları gösterilmez. Dosyayı sozluk'un yanına ya da ~/Library/Application Support/sozluk klasörüne koyun ya da SOZLUK_HISTORY'yi ayarlayın.",
            "No history.sqlite found, so there are no history notes. Put the file next to sozluk or in ~/Library/Application Support/sozluk, or set SOZLUK_HISTORY.",
        )
    } else {
        tl(
            "history.sqlite bulunamadı; geçmiş notları gösterilmez. Dosyayı sozluk'un yanına ya da ~/.local/share/sozluk ($XDG_DATA_HOME/sozluk) klasörüne koyun ya da SOZLUK_HISTORY'yi ayarlayın.",
            "No history.sqlite found, so there are no history notes. Put the file next to sozluk or in ~/.local/share/sozluk ($XDG_DATA_HOME/sozluk), or set SOZLUK_HISTORY.",
        )
    }
}

/// What the Settings tab says of the history database: when it is there, what it holds; when it is
/// not, that it will come with the dictionary, or where to put it.
pub fn status_text(h: Option<&History>, downloads: bool) -> String {
    match h {
        Some(h) => {
            let words = crate::draw::fmt_n(h.words);
            if h.built.is_empty() {
                tf!("Geçmiş: {} sözcük", "History: {} words", words)
            } else {
                tf!(
                    "Geçmiş: {} sözcük, {}",
                    "History: {} words, built {}",
                    words,
                    h.built
                )
            }
        }
        None if downloads => tl(
            "Geçmiş notları için history.sqlite, sözlükle birlikte indirilecek.",
            "history.sqlite will be downloaded with the dictionary.",
        )
        .to_string(),
        None => no_history_text().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dict::Meaning;
    use crate::lang::{self, Lang};
    use std::sync::{Mutex, MutexGuard};

    /// The interface language is global: a test that names one holds this, and leaves Turkish.
    static LANG: Mutex<()> = Mutex::new(());

    struct InLang(#[allow(dead_code)] MutexGuard<'static, ()>);

    impl Drop for InLang {
        fn drop(&mut self) {
            lang::set(Lang::Tr);
        }
    }

    fn english() -> InLang {
        let g = InLang(LANG.lock().unwrap_or_else(|e| e.into_inner()));
        lang::set(Lang::En);
        g
    }

    fn db(versions: &[(&str, &str, &str, &str, &[&str])], spellings: &[[&str; 4]]) -> History {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE versions(word TEXT, first TEXT, last TEXT, sources TEXT, meanings TEXT);
             CREATE TABLE spellings(old TEXT, new TEXT, last_old TEXT, first_new TEXT);",
        )
        .unwrap();
        for (w, first, last, src, ms) in versions {
            c.execute(
                "INSERT INTO versions VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![w, first, last, src, serde_json::to_string(ms).unwrap()],
            )
            .unwrap();
        }
        for s in spellings {
            c.execute("INSERT INTO spellings VALUES (?1, ?2, ?3, ?4)", s)
                .unwrap();
        }
        History::check(c).unwrap()
    }

    fn entry(word: &str, ms: &[&str]) -> Entry {
        Entry {
            headword: word.to_string(),
            meanings: ms
                .iter()
                .map(|t| Meaning {
                    text: t.to_string(),
                    ..Meaning::default()
                })
                .collect(),
            ..Entry::default()
        }
    }

    fn lines(h: &History, word: &str, es: &[Entry]) -> Vec<String> {
        notes(Some(h), None, word, es, |_| false)
            .iter()
            .map(Note::text)
            .collect()
    }

    const A: &str = "Yunan alfabesinin birinci harfi";
    const B: &str = "Kuzey Afrika'da yetişen bir bitki";
    const C: &str = "Herhangi bir toplulukta çeşitli özellikleri olan";
    const D: &str = "Helyum atomunun çekirdeği";

    #[test]
    fn meanings_added_after_a_year() {
        let _lang = english();
        let h = db(
            &[
                ("alfa", "2019-06-06", "2019-06-06", "copy 2019", &[A, B]),
                (
                    "alfa",
                    "2023-07-23",
                    "2024-03-29",
                    "copy 2023,copy 2024",
                    &[A, B, C, D],
                ),
            ],
            &[],
        );
        let es = [entry("alfa", &[A, B, C, D])];
        assert_eq!(
            lines(&h, "alfa", &es),
            ["Meanings 3 and 4 were added after 2019."]
        );
        lang::set(Lang::Tr);
        let tr: Vec<String> = notes(Some(&h), None, "alfa", &es, |_| false)
            .iter()
            .map(Note::text)
            .collect();
        assert_eq!(tr, ["3. ve 4. anlamlar 2019'dan sonra eklendi."]);
        lang::set(Lang::En);
        let es = [entry("alfa", &[A, B, C])];
        assert_eq!(
            lines(&h, "alfa", &es),
            [
                "Meaning 3 was added after 2019.",
                "A meaning was removed after 2024: “Helyum atomunun çekirdeği”."
            ]
        );
    }

    #[test]
    fn a_meaning_that_went_is_told_once() {
        let _lang = english();
        let two = "Dirsekten orta parmak ucuna kadar olan uzunluk ölçüsü, arşın ve başka bir şey";
        let h = db(
            &[
                (
                    "zira",
                    "2007",
                    "2007",
                    "copy 2007",
                    &[two, "Çünkü, şundan dolayı"],
                ),
                (
                    "zira",
                    "2010-04-15",
                    "2024-03-29",
                    "Wayback,copy 2019",
                    &["Çünkü"],
                ),
            ],
            &[],
        );
        let es = [entry("zira", &["Çünkü"])];
        // "Çünkü, şundan dolayı" lost its clause after 2007 (reworded), and the other meaning went.
        assert_eq!(
            lines(&h, "zira", &es),
            [
                "Meaning 1 was reworded after 2007.",
                "A meaning was removed after 2007: “Dirsekten orta parmak ucuna kadar olan uzunluk ölçüsü, arşın…”."
            ]
        );
        lang::set(Lang::Tr);
        assert!(
            notes(Some(&h), None, "zira", &es, |_| false)[1]
                .text()
                .starts_with("2007'den sonra bir anlam")
        );
    }

    #[test]
    fn a_copy_of_the_site_cannot_show_a_removal() {
        let _lang = english();
        let h = db(
            &[(
                "x",
                "2016",
                "2016",
                "Wayback",
                &["Bir şey", "Başka bir şey"],
            )],
            &[],
        );
        assert!(lines(&h, "x", &[entry("x", &["Bir şey"])]).is_empty());
    }

    #[test]
    fn a_spelling_brings_its_old_forms() {
        let _lang = english();
        let old = "İçerisindeki bina ve donatımlar";
        let h = db(
            &[
                ("hava alanı", "2007", "2007", "copy 2007", &[old]),
                ("havaalanı", "2019-06-06", "2024-03-29", "copy 2019", &[old]),
            ],
            &[["hava alanı", "havaalanı", "2007", "2019-06-01"]],
        );
        let es = [entry("havaalanı", &[old])];
        assert_eq!(
            lines(&h, "havaalanı", &es),
            ["Written as two words until 2019: “hava alanı”."]
        );
        lang::set(Lang::Tr);
        assert_eq!(
            notes(Some(&h), None, "havaalanı", &es, |_| false)[0].text(),
            "2019'a kadar ayrı yazılıyordu: “hava alanı”."
        );
        let h = db(
            &[],
            &[
                ["yeşilbiber", "yeşil biber", "2007", "2019-06-01"],
                ["unvan", "ünvan", "2007", "2010"],
            ],
        );
        lang::set(Lang::En);
        assert_eq!(
            lines(&h, "yeşil biber", &[]),
            ["Written as one word until 2019: “yeşilbiber”."]
        );
        assert_eq!(lines(&h, "ünvan", &[]), ["Written “unvan” until 2010."]);
    }

    #[test]
    fn a_reworded_meaning() {
        let _lang = english();
        let before = "Yakmayacak derecede ısısı olan, yakmayacak kadar sıcak";
        let after = "Yakmayacak derecede ısısı olan, yakmayacak biçimde sıcak";
        let h = db(
            &[(
                "sıcak",
                "2007",
                "2024-03-29",
                "copy 2007,copy 2024",
                &[before, A],
            )],
            &[],
        );
        let es = [entry("sıcak", &[after, A])];
        assert_eq!(
            lines(&h, "sıcak", &es),
            ["Meaning 1 was reworded after 2024."]
        );
    }

    #[test]
    fn a_word_without_history_has_no_notes() {
        let _lang = english();
        let h = db(&[("alfa", "2019", "2024", "copy 2019", &[A])], &[]);
        assert!(lines(&h, "beta", &[entry("beta", &[A])]).is_empty());
        // Nor does an entry that has not changed.
        assert!(lines(&h, "alfa", &[entry("alfa", &[A])]).is_empty());
    }

    #[test]
    fn more_than_four_lines_are_counted() {
        let _lang = english();
        let h = db(
            &[
                ("w", "2007", "2007", "copy 2007", &[A]),
                ("w", "2019", "2019", "copy 2019", &[A, B]),
            ],
            &[
                ["w1", "w", "2000", "2008"],
                ["w2", "w", "2000", "2009"],
                ["w3", "w", "2000", "2010"],
            ],
        );
        let got = lines(&h, "w", &[entry("w", &[A, B, C])]);
        assert_eq!(got.len(), MAX_NOTES);
        assert_eq!(got[3], "…and 2 more changes.");
    }

    #[test]
    fn an_old_spelling_points_to_the_new_one() {
        let _lang = english();
        let h = db(&[], &[["yeşilbiber", "yeşil biber", "2007", "2019-06-01"]]);
        let got = h
            .old_spelling("Yeşilbiber", |w| w == "yeşil biber")
            .unwrap();
        lang::set(Lang::En);
        assert_eq!(
            got.text(),
            "“Yeşilbiber” was written this way until 2019; today: yeşil biber"
        );
        lang::set(Lang::Tr);
        assert_eq!(
            got.text(),
            "“Yeşilbiber” 2019'a kadar böyle yazılıyordu; bugün: yeşil biber"
        );
        assert!(h.old_spelling("yeşilbiber", |_| false).is_none());
    }

    #[test]
    fn meanings_are_compared_plainly() {
        assert_eq!(plain("► Hâlâ, (bk.) İyi-KÖTÜ!"), "hala iyi kötü");
        assert!(dice("yakmayacak sıcak", "yakmayacak sıcak") > 0.99);
        assert!(dice("kuzey afrika", "helyum atomu") < SIMILAR);
        assert_eq!(dice("a", "b"), 0.0);
    }

    fn replaced_db(rows: &[(&str, &str, &str, &str, &[&str])]) -> Replaced {
        let rows: Vec<_> = rows
            .iter()
            .map(|(w, f, r, n, ms)| (*w, *f, *r, *n, vec![(*w, *ms)]))
            .collect();
        replaced_entries(&rows)
    }

    /// A row's answer: its entries, each (headword, meanings).
    type Answer<'a> = Vec<(&'a str, &'a [&'a str])>;

    /// Like `replaced_db`, but a row's answer may hold several entries.
    fn replaced_entries(rows: &[(&str, &str, &str, &str, Answer)]) -> Replaced {
        use std::io::Write;
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE replaced(word TEXT, data BLOB, fetched TEXT, replaced TEXT, now TEXT,
                                   PRIMARY KEY(word, fetched))",
        )
        .unwrap();
        for (word, fetched, replaced, now, entries) in rows {
            let es: Vec<serde_json::Value> = entries
                .iter()
                .map(|(head, meanings)| {
                    let ms: Vec<serde_json::Value> = meanings
                        .iter()
                        .map(|m| serde_json::json!({ "anlam": m }))
                        .collect();
                    serde_json::json!({ "madde": head, "anlamlarListe": ms })
                })
                .collect();
            let json = serde_json::Value::Array(es).to_string();
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            z.write_all(json.as_bytes()).unwrap();
            c.execute(
                "INSERT INTO replaced VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![word, z.finish().unwrap(), fetched, replaced, now],
            )
            .unwrap();
        }
        Replaced::check(c).unwrap()
    }

    #[test]
    fn an_entry_tdk_removed_is_shown_with_its_dates() {
        let _lang = english();
        let r = replaced_db(&[
            (
                "eskisöz",
                "dump 2024-03-29",
                "2026-12-01 03:00:00",
                "notfound",
                &[A],
            ),
            ("eskisöz", "dump 2023-07-23", "2024-01-01", "notfound", &[B]),
            ("kitap", "dump 2024-03-29", "2026-12-01", "ok", &[B]),
        ]);
        let got = r.removed("Eskisöz").expect("found in lower case");
        assert_eq!(
            got.notice(),
            "TDK no longer has this entry. Last seen: 2024-03-29; removed: 2026-12-01."
        );
        let Lookup::Found(es) = &got.lookup else {
            panic!("the old entry is shown as an entry");
        };
        assert_eq!(es[0].meanings[0].text, A);
        lang::set(Lang::Tr);
        assert_eq!(
            got.notice(),
            "TDK'de artık yok. Son görülme: 2024-03-29; kaldırılma: 2026-12-01."
        );
        // A row where the entry only changed is no removal.
        assert!(r.removed("kitap").is_none());
        assert!(r.removed("yok").is_none());
    }

    #[test]
    fn a_replaced_entry_is_the_newest_form_the_notes_compare_with() {
        let _lang = english();
        let r = replaced_db(&[("alfa", "2026-11-28 04:00:00", "2026-12-01", "ok", &[A, B])]);
        let h = db(
            &[("alfa", "2019", "2024-03-29", "copy 2019,copy 2024", &[A, B])],
            &[],
        );
        let es = [entry("alfa", &[A, B, C])];
        let got = |h: Option<&History>, r: Option<&Replaced>| -> Vec<String> {
            notes(h, r, "alfa", &es, |_| false)
                .iter()
                .map(Note::text)
                .collect()
        };
        assert_eq!(got(Some(&h), Some(&r)), ["Meaning 3 was added after 2026."]);
        assert_eq!(got(None, Some(&r)), ["Meaning 3 was added after 2026."]);
        // Without it, as before: the archive's newest form is 2024.
        assert_eq!(got(Some(&h), None), ["Meaning 3 was added after 2024."]);
        assert!(got(None, None).is_empty());
    }

    #[test]
    fn a_meaning_rewritten_beyond_recognition_is_told_once() {
        let _lang = english();
        let then = "Uçakların kalkıp inmesi için yapılmış düz, açık ve asfaltlanmış alan";
        let now = "İçerisindeki bina, tesis ve donatımlar dâhil uçakların iniş, kalkış ve yer hareketlerini yaparken kullanılan saha";
        assert!(dice(&plain(then), &plain(now)) < SIMILAR);
        let h = db(
            &[
                ("hava alanı", "2007", "2007", "copy 2007", &[then]),
                ("havaalanı", "2019-06-06", "2024-03-29", "copy 2019", &[now]),
            ],
            &[["hava alanı", "havaalanı", "2007", "2019-06-01"]],
        );
        assert_eq!(
            lines(&h, "havaalanı", &[entry("havaalanı", &[now])]),
            [
                "Written as two words until 2019: “hava alanı”.",
                "Meaning 1 was reworded after 2007."
            ]
        );
    }

    #[test]
    fn added_and_removed_in_one_step_pair_up_in_order() {
        let _lang = english();
        let h = db(
            &[
                ("w", "2019", "2019", "copy 2019", &[A, B]),
                ("w", "2023", "2024", "copy 2023", &[A, C, D]),
            ],
            &[],
        );
        assert_eq!(
            lines(&h, "w", &[entry("w", &[A, C, D])]),
            [
                "Meaning 3 was added after 2019.",
                "Meaning 2 was reworded after 2019."
            ]
        );
    }

    #[test]
    fn the_other_entries_of_a_replaced_answer_are_not_its_forms() {
        let _lang = english();
        // TDK's answer for "hala" also holds "hâlâ", as the lookup keeps only "hala".
        let r = replaced_entries(&[(
            "hala",
            "2026-11-28 04:00:00",
            "2026-12-01",
            "ok",
            vec![("hala", &[A][..]), ("hâlâ", &[B][..])],
        )]);
        let es = [entry("hala", &[A])];
        let got: Vec<String> = notes(None, Some(&r), "hala", &es, |_| false)
            .iter()
            .map(Note::text)
            .collect();
        assert!(got.is_empty(), "{got:?}");
        // With no entry spelled so, the whole answer is the word's.
        let es = [entry("hâla", &[A])];
        let r = replaced_entries(&[(
            "hâla",
            "2026-11-28",
            "2026-12-01",
            "ok",
            vec![("hala", &[A, B][..])],
        )]);
        assert_eq!(
            notes(None, Some(&r), "hâla", &es, |_| false)[0].text(),
            "A meaning was removed after 2026: “Kuzey Afrika'da yetişen bir bitki”."
        );
        // Two entries of one answer, ali and Ali: each is compared with its own.
        let r = replaced_entries(&[(
            "ali",
            "2026-11-28 04:00:00",
            "2026-12-01",
            "ok",
            vec![("ali", &[A][..]), ("Ali", &[B, C][..])],
        )]);
        let es = [entry("ali", &[A]), entry("Ali", &[B, C])];
        let got: Vec<String> = notes(None, Some(&r), "ali", &es, |_| false)
            .iter()
            .map(Note::text)
            .collect();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn a_new_meaning_worded_like_an_old_one_is_an_addition() {
        let _lang = english();
        let one = "Bir şeyin üst yanı";
        let two = "Bir şeyin üst yanı, yüzeyi";
        let h = db(
            &[
                ("w", "2019", "2019", "copy 2019", &[one]),
                ("w", "2023", "2024", "copy 2023", &[one, two]),
            ],
            &[],
        );
        assert_eq!(
            lines(&h, "w", &[entry("w", &[one, two])]),
            ["Meaning 2 was added after 2019."]
        );
    }

    #[test]
    fn a_copy_of_the_site_cannot_show_a_rewording() {
        let _lang = english();
        let before = "Yakmayacak derecede ısısı olan, yakmayacak kadar sıcak";
        let after = "Yakmayacak derecede ısısı olan, yakmayacak biçimde sıcak";
        let h = db(
            &[
                ("sıcak", "2014", "2014", "Wayback", &[before]),
                ("sıcak", "2019", "2024", "copy 2019", &[after]),
            ],
            &[],
        );
        assert!(lines(&h, "sıcak", &[entry("sıcak", &[after])]).is_empty());
    }

    #[test]
    fn a_reworded_line_carries_the_old_wording_and_its_year() {
        let _lang = english();
        let before = "Yakmayacak derecede ısısı olan, yakmayacak kadar sıcak";
        let after = "Yakmayacak derecede ısısı olan, yakmayacak biçimde sıcak";
        let h = db(
            &[
                ("sıcak", "2007", "2019", "copy 2007,copy 2019", &[before, A]),
                ("sıcak", "2023", "2024", "copy 2023,copy 2024", &[after, A]),
            ],
            &[],
        );
        let got = notes(
            Some(&h),
            None,
            "sıcak",
            &[entry("sıcak", &[after, A])],
            |_| false,
        );
        assert_eq!(got.len(), 1);
        assert_eq!(
            got[0].old_rows(),
            [format!("2019 \u{b7} \u{201c}{before}\u{201d}")]
        );
        // A rewriting beyond recognition (added and removed, told once): the removed text.
        let then = "Uçakların kalkıp inmesi için yapılmış düz, açık ve asfaltlanmış alan";
        let now = "İçerisindeki bina, tesis ve donatımlar dâhil uçakların iniş, kalkış ve yer hareketlerini yaparken kullanılan saha";
        let h = db(
            &[
                ("hava alanı", "2007", "2007", "copy 2007", &[then]),
                ("havaalanı", "2019-06-06", "2024-03-29", "copy 2019", &[now]),
            ],
            &[["hava alanı", "havaalanı", "2007", "2019-06-01"]],
        );
        let got = notes(
            Some(&h),
            None,
            "havaalanı",
            &[entry("havaalanı", &[now])],
            |_| false,
        );
        assert_eq!(
            got[1].old_rows(),
            [format!("2007 \u{b7} \u{201c}{then}\u{201d}")]
        );
        // Other lines have nothing to show.
        assert!(got[0].old_rows().is_empty());
    }

    #[test]
    fn an_old_answer_of_another_headword_is_not_this_ones_form() {
        let _lang = english();
        // TDK had only "Ali" [B, C], then added "ali" [A]: the row for "ali" holds the old answer.
        let r = replaced_entries(&[(
            "ali",
            "2026-11-28 04:00:00",
            "2026-12-01",
            "ok",
            vec![("Ali", &[B, C][..])],
        )]);
        let es = [entry("ali", &[A]), entry("Ali", &[B, C])];
        let got: Vec<String> = notes(None, Some(&r), "ali", &es, |_| false)
            .iter()
            .map(Note::text)
            .collect();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn a_similar_survivor_does_not_hide_a_removal() {
        let _lang = english();
        let one = "Bir şeyin üst yanı";
        let two = "Bir şeyin üst yanı, yüzeyi";
        let h = db(&[("w", "2019", "2019", "copy 2019", &[one, two])], &[]);
        assert_eq!(
            lines(&h, "w", &[entry("w", &[one])]),
            ["A meaning was removed after 2019: “Bir şeyin üst yanı, yüzeyi”."]
        );
    }

    #[test]
    fn two_headwords_are_each_compared_with_their_own_forms() {
        let _lang = english();
        let h = db(
            &[
                ("ali", "2019", "2019", "copy 2019", &[A]),
                ("ali", "2023", "2024-03-29", "copy 2023", &[A]),
                ("Ali", "2019", "2019", "copy 2019", &[B]),
                ("Ali", "2023", "2024-03-29", "copy 2023", &[B, C]),
            ],
            &[],
        );
        let es = [entry("ali", &[A]), entry("Ali", &[B, C])];
        assert_eq!(
            lines(&h, "ali", &es),
            ["Ali 2: Meaning 2 was added after 2019."]
        );
        // Unchanged entries are no news, whatever the other headword's forms are.
        let h = db(
            &[
                ("ali", "2019", "2019", "copy 2019", &[A]),
                ("Ali", "2019", "2024-03-29", "copy 2019", &[B, C]),
            ],
            &[],
        );
        assert!(lines(&h, "ali", &es).is_empty());
    }

    #[test]
    fn a_copy_of_the_site_cannot_show_an_addition_either() {
        let _lang = english();
        let h = db(
            &[
                ("x", "2007", "2007", "copy 2007", &[A]),
                ("x", "2019", "2019", "copy 2019", &[A, B]),
                ("x", "2023", "2023", "Wayback", &[A]),
            ],
            &[],
        );
        assert_eq!(
            lines(&h, "x", &[entry("x", &[A, B])]),
            ["Meaning 2 was added after 2007."]
        );
        let h = db(
            &[
                ("y", "2019", "2019", "copy 2019", &[A, B]),
                ("y", "2023", "2023", "Wayback", &[A]),
            ],
            &[],
        );
        assert!(lines(&h, "y", &[entry("y", &[A, B])]).is_empty());
    }

    #[test]
    fn a_meaning_reworded_before_the_newest_forms_is_told() {
        let _lang = english();
        let before = "Yakmayacak derecede ısısı olan, yakmayacak kadar sıcak";
        let after = "Yakmayacak derecede ısısı olan, yakmayacak biçimde sıcak";
        let h = db(
            &[
                ("sıcak", "2007", "2019", "copy 2007,copy 2019", &[before]),
                ("sıcak", "2023", "2024", "copy 2023,copy 2024", &[after]),
            ],
            &[],
        );
        assert_eq!(
            lines(&h, "sıcak", &[entry("sıcak", &[after])]),
            ["Meaning 1 was reworded after 2019."]
        );
        // The text going back to an older wording is no rewording.
        let h = db(
            &[
                ("sıcak", "2007", "2007", "copy 2007", &[after]),
                ("sıcak", "2010", "2019", "copy 2010", &[before]),
                ("sıcak", "2023", "2024", "copy 2023", &[after]),
            ],
            &[],
        );
        assert!(lines(&h, "sıcak", &[entry("sıcak", &[after])]).is_empty());
    }

    #[test]
    fn added_and_removed_in_different_steps_do_not_pair_up() {
        let _lang = english();
        let h = db(
            &[
                ("w", "2019-01-01", "2019-01-01", "copy 2019", &[A, B]),
                ("w", "2019-06-01", "2019-06-01", "copy 2019", &[A]),
            ],
            &[],
        );
        assert_eq!(
            lines(&h, "w", &[entry("w", &[A, C])]),
            [
                "Meaning 2 was added after 2019.",
                "A meaning was removed after 2019: “Kuzey Afrika'da yetişen bir bitki”."
            ]
        );
    }

    #[test]
    fn a_spelling_that_is_a_headword_is_no_old_one() {
        let _lang = english();
        let h = db(&[], &[["unvan", "ünvan", "2007", "2010"]]);
        let got = |is: fn(&str) -> bool| -> Vec<String> {
            notes(Some(&h), None, "ünvan", &[], is)
                .iter()
                .map(Note::text)
                .collect()
        };
        assert_eq!(got(|_| false), ["Written “unvan” until 2010."]);
        assert!(got(|w| w == "unvan").is_empty());
    }

    #[test]
    fn the_data_folder_comes_before_the_program_s_own() {
        let root = std::env::temp_dir().join(format!("sozluk-pick-{}", std::process::id()));
        let (env, data, exe) = (root.join("env"), root.join("data"), root.join("exe"));
        for d in [&env, &data, &exe] {
            std::fs::create_dir_all(d).unwrap();
        }
        let file = |d: &Path| d.join("history.sqlite");
        std::fs::write(file(&exe), b"").unwrap();
        assert_eq!(
            pick_history(None, Some(&data), Some(&exe)),
            Some(file(&exe))
        );
        std::fs::write(file(&data), b"").unwrap();
        assert_eq!(
            pick_history(None, Some(&data), Some(&exe)),
            Some(file(&data))
        );
        std::fs::write(file(&env), b"").unwrap();
        assert_eq!(
            pick_history(Some(file(&env)), Some(&data), Some(&exe)),
            Some(file(&env))
        );
        assert_eq!(pick_history(Some(root.join("none")), None, None), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
