//! How an entry used to read: the notes shown under it and the
//! bar for a spelling TDK no longer has. They come from `history.sqlite`, built by
//! `tools/build-history.py` and kept apart from `gtsy.sqlite`, which holds only the current entries.
//! The file is optional; without it the app shows entries as it always did.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::dict::{Entry, Lookup, inflate, keep_asked, parse};
use crate::lang::{en, tl};
use crate::tf;
use crate::turkish::{lower, year_ablative, year_locative};

mod lineage;
use lineage::{Sighting, meaning_notes};
#[cfg(test)]
mod audit;

/// The most lines the notes box holds.
const MAX_NOTES: usize = 4;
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
    first: String,
    last: String,
    word: String,
    texts: Vec<String>,
    plain: Vec<String>,
    /// `plain` without a leading “(marker)”: the words a gloss is about, for counting shared stems.
    core: Vec<String>,
}

impl Version {
    fn new(word: &str, first: String, last: String, texts: Vec<String>) -> Version {
        let plain = texts.iter().map(|t| plain(t)).collect();
        let core = texts.iter().map(|t| core(t)).collect();
        Version {
            first,
            last,
            word: word.into(),
            texts,
            plain,
            core,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Change {
    Added,
    Undecided,
    /// The only gloss then and now reads differently; no claim about which words carry over.
    Redefined,
    Reworded,
}

/// Positive observations on either side of a change. An undated live answer has no upper year.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Bracket {
    lo: String,
    hi: String,
}

impl Bracket {
    fn text(&self) -> String {
        let (mut lo, mut hi) = (year(&self.lo), year(&self.hi));
        // Never “between 2021 and 2019”, whatever went wrong upstream.
        if !hi.is_empty() && hi < lo {
            std::mem::swap(&mut lo, &mut hi);
        }
        if hi.is_empty() {
            tf!(
                "{} sonra",
                "after {}",
                if en() { lo } else { year_ablative(&lo) }
            )
        } else if lo == hi {
            tf!("{} içinde", "in {}", lo)
        } else {
            tf!("{}–{} arasında", "between {} and {}", lo, hi)
        }
    }
}

/// One line of the notes box. Kept as data, so a change of language rewords it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note(NoteKind);

#[derive(Clone, Debug, PartialEq, Eq)]
enum NoteKind {
    Spelling {
        old: String,
        new: String,
        edition: String,
        dates: Bracket,
    },
    Meaning {
        kind: Change,
        label: Option<String>,
        senses: Vec<SenseChange>,
        dates: Bracket,
        /// The years of the full copies inside `dates` that lack the entry: the line spans a gap,
        /// not one entry seen changing.
        missing: Vec<String>,
    },
    Removed {
        text: String,
        edition: String,
        dates: Bracket,
    },
    /// The changes that did not fit.
    More(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SenseChange {
    entry: usize,
    number: usize,
    old: Option<(String, String)>, // (edition that supplied the quote, quote)
}

/// A word TDK no longer spells so, and what replaced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldSpelling {
    pub typed: String,
    pub new: String,
    old: String,
    edition: String,
    dates: Bracket,
}

impl OldSpelling {
    pub fn text(&self) -> String {
        tf!(
            "{} Bugünkü yazım: {}",
            "{} Current spelling: {}",
            spelling_text(&self.old, &self.edition, &self.dates),
            self.new
        )
    }
}

fn spelling_text(old: &str, edition: &str, dates: &Bracket) -> String {
    let hi = year(&dates.hi);
    tf!(
        "{} “{}” diye yazılıyordu; en geç {} değişti.",
        "In {} it was spelled “{}”; the spelling changed by {}.",
        if en() {
            edition.to_owned()
        } else {
            year_locative(edition)
        },
        old,
        if en() { hi } else { year_locative(&hi) }
    )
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

/// “The 2019 copy does not have the entry.”, said after a line whose dates span copies without it.
fn missing_text(years: &[String]) -> String {
    let (and, one) = (if en() { "and" } else { "ve" }, years.len() == 1);
    let list = match years {
        [] => return String::new(),
        [only] => only.clone(),
        [head @ .., last] => format!("{} {and} {last}", head.join(", ")),
    };
    if en() {
        let (copy, does) = if one {
            ("copy", "does")
        } else {
            ("copies", "do")
        };
        format!(" The {list} {copy} {does} not have the entry.")
    } else {
        let copy = if one { "kopyasında" } else { "kopyalarında" };
        format!(" {list} {copy} madde yok.")
    }
}

fn meanings_note(
    label: Option<&str>,
    nums: &[usize],
    dates: &Bracket,
    kind: Change,
    missing: &[String],
) -> String {
    meanings_text(label, nums, dates, kind) + &missing_text(missing)
}

fn meanings_text(label: Option<&str>, nums: &[usize], dates: &Bracket, kind: Change) -> String {
    let list = number_list(nums);
    let one = nums.len() == 1;
    if kind == Change::Redefined {
        // Only ever one gloss, so no number to name.
        let text = tf!(
            "Tanım {} değişti.",
            "The definition changed {}.",
            dates.text()
        );
        return match label {
            Some(l) => format!("{l}: {text}"),
            None => text,
        };
    }
    let text = if en() {
        let verb = match kind {
            Change::Added => "added",
            Change::Undecided => "added or rewritten from scratch",
            Change::Reworded | Change::Redefined => "reworded",
        };
        let subject = if one { "Meaning" } else { "Meanings" };
        let be = if one { "was" } else { "were" };
        format!("{subject} {list} {be} {verb} {}.", dates.text())
    } else {
        let verb = match kind {
            Change::Added => "eklendi",
            Change::Undecided => "eklendi ya da baştan yazıldı",
            Change::Reworded | Change::Redefined => "yeniden yazıldı",
        };
        let plural = if one { "" } else { "lar" };
        format!("{list} anlam{plural} {} {verb}.", dates.text())
    };
    match label {
        Some(l) => format!("{l}: {text}"),
        None => text,
    }
}

impl Note {
    pub fn text(&self) -> String {
        match &self.0 {
            NoteKind::Spelling {
                old,
                edition,
                dates,
                ..
            } => spelling_text(old, edition, dates),
            NoteKind::Meaning {
                kind,
                label,
                senses,
                dates,
                missing,
            } => meanings_note(
                label.as_deref(),
                &senses.iter().map(|s| s.number).collect::<Vec<_>>(),
                dates,
                *kind,
                missing,
            ),
            NoteKind::Removed { text, edition, .. } => {
                let text = quote(text);
                let end = if text.ends_with(['.', '…', '!', '?']) {
                    ""
                } else {
                    "."
                };
                tf!(
                    "{} bir anlam bugünkü maddede yok: “{}”{}",
                    "A meaning from {} is absent from the current entry: “{}”{}",
                    if en() {
                        edition.clone()
                    } else {
                        format!("{}ki", year_locative(edition))
                    },
                    text,
                    end
                )
            }
            NoteKind::More(n) => tf!("…ve {} değişiklik daha.", "…and {} more changes.", n),
        }
    }

    /// The older wording a reworded line can show, a row for each meaning: "2019 · “text”" (with
    /// several meanings "1 · 2019 · “text”").
    pub fn old_rows(&self) -> Vec<String> {
        match &self.0 {
            NoteKind::Meaning { senses, .. } => senses
                .iter()
                .filter_map(|s| s.old.as_ref().map(|(year, t)| (s.number, year, t)))
                .map(|(n, year, t)| {
                    if senses.len() == 1 {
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
    let s = s.trim_start();
    let s = lower(
        &s.strip_prefix("343 ")
            .unwrap_or(s)
            .replace('►', " ")
            .replace("bk.", " "),
    );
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

/// A meaning's text as it is compared, without the “(marker)” that may lead it: “(ya'lnız) Sadece”
/// is about “sadece”.
fn core(s: &str) -> String {
    let t = s.trim_start();
    match t
        .strip_prefix('(')
        .and_then(|r| r.split_once(')'))
        .map(|(_, rest)| plain(rest))
    {
        Some(rest) if !rest.is_empty() => rest,
        _ => plain(s),
    }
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

/// An old meaning as TDK wrote it, without the cross-reference mark that may lead it.
fn old_wording(text: &str) -> String {
    let t = text.trim_start();
    t.strip_prefix('►')
        .or_else(|| t.strip_prefix("343 "))
        .unwrap_or(t)
        .trim()
        .to_string()
}

/// A meaning's first characters, cut with an ellipsis when it is longer.
fn quote(s: &str) -> String {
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
    /// How many spellings changed (`spellings` rows).
    pub spellings: u64,
    /// The dated copies it was built from (`meta` `copies`), and whether the web archive was.
    pub copies: String,
    pub wayback: bool,
    /// The file's size in bytes.
    pub size: u64,
}

impl History {
    pub fn open(data_dir: Option<&Path>) -> Option<History> {
        let path = find_history_db(data_dir)?;
        let mut h = Self::open_path(&path)?;
        h.size = std::fs::metadata(&path).map_or(0, |m| m.len());
        Some(h)
    }

    /// The sources for Settings: the copies' years, and the web archive when it was used.
    pub fn sources_text(&self) -> String {
        let years: Vec<&str> = self
            .copies
            .split(',')
            .map(|c| c.trim().split('-').next().unwrap_or(""))
            .filter(|y| !y.is_empty())
            .collect();
        let mut out = if years.is_empty() {
            "—".to_string()
        } else {
            tf!("{} kopyaları", "{} copies", years.join(", "))
        };
        if self.wayback {
            out.push_str(tl(" + web arşivi", " + web archive"));
        }
        out
    }

    /// The dates of the full copies (`meta` `copies`, “2007, 2019-06-06, …”). A copy date no form of
    /// a word covers is a copy that lacked the word: the builder joins forms of adjacent copies only.
    fn copy_dates(&self) -> Vec<String> {
        self.copies
            .split(',')
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn open_path(path: &Path) -> Option<History> {
        let conn = Connection::open_with_flags(
            path,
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
        // A mixed legacy row has neither a trustworthy copy text nor a copy bracket.
        // Keep it readable by old apps, but don't use it as evidence for the new notes.
        let lineage: String = conn
            .query_row("SELECT value FROM meta WHERE key = 'lineage'", [], |r| {
                r.get(0)
            })
            .ok()?;
        if lineage != "1" {
            return None;
        }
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
        let meta = |key: &str| {
            conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| {
                r.get::<_, String>(0)
            })
            .unwrap_or_default()
        };
        let copies = meta("copies");
        let wayback = meta("wayback") == "yes";
        let spellings = conn
            .query_row("SELECT COUNT(*) FROM spellings", [], |r| r.get::<_, i64>(0))
            .map_or(0, |n| n.max(0) as u64);
        Some(History {
            conn,
            words,
            built,
            spellings,
            copies,
            wayback,
            size: 0,
        })
    }

    fn versions(&self, word: &str) -> Vec<Version> {
        let Ok(mut st) = self
            .conn
            .prepare_cached("SELECT first, last, meanings FROM versions WHERE word = ?1 AND sources NOT LIKE '%Wayback%' ORDER BY first, last")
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
            .map(|(first, last, meanings)| {
                Version::new(
                    word,
                    first,
                    last,
                    serde_json::from_str(&meanings).unwrap_or_default(),
                )
            })
            .collect()
    }

    fn sightings(&self, word: &str) -> Vec<Sighting> {
        let Ok(mut st) = self
            .conn
            .prepare_cached("SELECT date, meanings FROM sightings WHERE word = ?1 ORDER BY date")
        else {
            return Vec::new();
        };
        st.query_map([word], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map(|rows| {
            rows.flatten()
                .filter_map(|(date, json)| {
                    Some(Sighting {
                        word: word.to_owned(),
                        date,
                        texts: serde_json::from_str(&json).ok()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
    }

    fn sibling_names(&self, word: &str) -> Vec<String> {
        let Ok(mut st) = self
            .conn
            .prepare_cached("SELECT word FROM siblings WHERE key = ?1 AND word != ?2")
        else {
            return Vec::new();
        };
        st.query_map([crate::turkish::sibling_key(word).as_str(), word], |r| {
            r.get(0)
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// (old spelling, copy edition quoting it, bounds) of every link to `word`.
    fn spelled_before(&self, word: &str) -> Vec<(String, String, Bracket)> {
        let Ok(mut st) = self.conn.prepare_cached(
            "SELECT old, last_old, first_new FROM spellings WHERE new = ?1 ORDER BY old",
        ) else {
            return Vec::new();
        };
        st.query_map([word], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Bracket {
                    lo: r.get(1)?,
                    hi: r.get(2)?,
                },
            ))
        })
        .map(|rows| {
            rows.flatten()
                .filter_map(|(old, bounds)| {
                    Some((old.clone(), self.spelling_edition(&old)?, bounds))
                })
                .collect()
        })
        .unwrap_or_default()
    }

    fn spelling_edition(&self, old: &str) -> Option<String> {
        let mut st = self
            .conn
            .prepare_cached("SELECT max(last) FROM versions WHERE word = ?1")
            .ok()?;
        let d = st.query_row([old], |r| r.get::<_, String>(0)).ok()?;
        Some(year(&d))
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
            .prepare_cached("SELECT old, new, last_old, first_new FROM spellings WHERE old = ?1 OR old = ?2 ORDER BY old, new")
            .ok()?;
        let mut rows = st
            .query_map([typed, l.as_str()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    Bracket {
                        lo: r.get(2)?,
                        hi: r.get(3)?,
                    },
                ))
            })
            .ok()?
            .flatten()
            .filter(|(old, new, _)| !is_headword(old) && is_headword(new));
        let (old, new, dates) = rows.next()?;
        if rows.next().is_some() {
            return None; // Several replacements: don't pick one arbitrarily.
        }
        let edition = self.spelling_edition(&old)?;
        Some(OldSpelling {
            typed: typed.to_owned(),
            new,
            old,
            edition,
            dates,
        })
    }
}

/// The current lookup's provenance and independent evidence of surviving spellings/senses.
pub struct Current<'a> {
    pub fetched: &'a str,
    pub is_headword: &'a dyn Fn(&str) -> bool,
    pub sibling_names: &'a dyn Fn(&str) -> Vec<String>,
    pub lookup: &'a dyn Fn(&str) -> Vec<Entry>,
}

/// Whether the “…bugünkü maddede yok” lines are shown. Off for this release: about 3% of them
/// were still false after three rounds of review, and word overlap cannot settle it. The
/// removal code, its tests and the gate's removal checks stay; they return when a person has read
/// every removal against its forms (TODO.md).
const SHOW_REMOVALS: bool = false;

pub fn notes(
    history: Option<&History>,
    replaced: Option<&Replaced>,
    word: &str,
    entries: &[Entry],
    current: Current<'_>,
) -> Vec<Note> {
    notes_with(SHOW_REMOVALS, history, replaced, word, entries, current)
}

fn notes_with(
    show_removals: bool,
    history: Option<&History>,
    replaced: Option<&Replaced>,
    word: &str,
    entries: &[Entry],
    current: Current<'_>,
) -> Vec<Note> {
    visible_notes(
        all_notes(history, replaced, word, entries, &current, show_removals),
        show_removals,
    )
}

/// What the box renders from all the notes found: removals dropped unless shown, then fitted.
fn visible_notes(mut out: Vec<Note>, show_removals: bool) -> Vec<Note> {
    if !show_removals {
        out.retain(|n| !matches!(n.0, NoteKind::Removed { .. }));
    }
    fit_notes(&mut out);
    out
}

fn fit_notes(out: &mut Vec<Note>) {
    if out.len() > MAX_NOTES {
        let more = out.len() - (MAX_NOTES - 1);
        out.truncate(MAX_NOTES - 1);
        out.push(Note(NoteKind::More(more)));
    }
}

/// Every note found, before the box is fitted. Removals are looked for only with `removals`.
fn all_notes(
    history: Option<&History>,
    replaced: Option<&Replaced>,
    word: &str,
    entries: &[Entry],
    current: &Current<'_>,
    removals: bool,
) -> Vec<Note> {
    let copies = history.map_or_else(Vec::new, History::copy_dates);
    let mut names = Vec::new();
    if entries.is_empty() {
        names.push(word.to_string());
    }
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
        for (old, edition, dates) in history.map_or_else(Vec::new, |h| h.spelled_before(n)) {
            if names.contains(&old) || (current.is_headword)(&old) {
                continue;
            }
            if !told.contains(&old) {
                out.push(Note(NoteKind::Spelling {
                    new: n.clone(),
                    old: old.clone(),
                    edition,
                    dates,
                }));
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
        let mut hist: Vec<Version> = Vec::new();
        let mut pages = Vec::new();
        let mut siblings = Vec::new();
        let olds = olds_of.get(head).map_or(&[][..], Vec::as_slice);
        // Multiple predecessors may be homonyms. Don't interleave their timelines.
        let unique = olds.iter().take(usize::from(olds.len() == 1));
        let mut sibling_names = (current.sibling_names)(head);
        for n in std::iter::once(*head).chain(unique.map(String::as_str)) {
            if let Some(h) = history {
                hist.extend(h.versions(n));
                pages.extend(h.sightings(n));
                sibling_names.extend(h.sibling_names(n));
            }
            hist.extend(replaced.map_or_else(Vec::new, |r| r.versions(n, &heads)));
        }
        hist.retain(|v| !v.texts.is_empty() && !v.last.is_empty());
        if hist.is_empty() {
            continue;
        }
        let key = crate::turkish::sibling_key(head);
        sibling_names.extend(heads.iter().map(|s| (*s).to_owned()));
        sibling_names.sort();
        sibling_names.dedup();
        for s in sibling_names
            .into_iter()
            .filter(|s| s != head && !olds.contains(s) && crate::turkish::sibling_key(s) == key)
        {
            if let Some(h) = history {
                siblings.extend(h.versions(&s));
            }
            let mut texts: Vec<String> = entries
                .iter()
                .filter(|e| e.headword == s)
                .flat_map(|e| e.meanings.iter().map(|m| m.text.clone()))
                .collect();
            if texts.is_empty() {
                texts.extend(
                    (current.lookup)(&s)
                        .into_iter()
                        .filter(|e| e.headword == s)
                        .flat_map(|e| e.meanings.into_iter().map(|m| m.text)),
                );
            }
            siblings.push(Version::new(&s, String::new(), String::new(), texts));
        }
        let hist = in_order(hist);
        let observed = day(current.fetched);
        out.extend(meaning_notes(
            group,
            many,
            hist,
            &lineage::Evidence {
                observed: &observed,
                siblings: &siblings,
                pages: &pages,
                lookup: current.lookup,
                copies: &copies,
                removals,
            },
        ));
    }
    out
}

/// The forms in the order they were seen. A form is a span of copies that agree; when another
/// observation (an answer `replaced.sqlite` kept, a form of the old spelling) falls inside that
/// span, the span is cut to the two copies that bound it, so no form starts before the one before
/// it ends and no bracket runs backwards (“between 2021 and 2019”).
fn in_order(hist: Vec<Version>) -> Vec<Version> {
    let ends: Vec<(String, String)> = hist
        .iter()
        .map(|v| (v.first.clone(), v.last.clone()))
        .collect();
    let mut out = Vec::with_capacity(hist.len());
    for (k, v) in hist.into_iter().enumerate() {
        let inside = |d: &String| v.first < *d && *d < v.last;
        let cut = ends
            .iter()
            .enumerate()
            .any(|(m, (first, last))| m != k && (inside(first) || inside(last)));
        if cut {
            let mut early = v.clone();
            early.last.clone_from(&v.first);
            let mut late = v;
            late.first.clone_from(&late.last);
            out.push(early);
            out.push(late);
        } else {
            out.push(v);
        }
    }
    out.sort_by(|a, b| a.last.cmp(&b.last).then(a.first.cmp(&b.first)));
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

    /// (old answer, fetched, replaced, now, whether the row is keyed as `word` is spelled) of the
    /// rows for `word`, newest replacement first: the word as stored, then in Turkish lower case.
    fn rows(&self, word: &str) -> Vec<(Vec<u8>, String, String, String, bool)> {
        let Ok(mut st) = self.conn.prepare(
            "SELECT data, fetched, replaced, now, word = ?1 FROM replaced
             WHERE word = ?1 OR word = ?2 ORDER BY replaced DESC",
        ) else {
            return Vec::new();
        };
        st.query_map([word, lower(word).as_str()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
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
            .filter(|(_, _, _, now, _)| now == "ok")
            .filter_map(|(data, fetched, _, _, as_spelled)| {
                let mut es = parse(&inflate(&data)?)?;
                // The lower-case row is another word's answer (“ırak” for “Irak”): it is a form of
                // `word` only through an entry spelled exactly so (the “ali” answer's “Ali”).
                if !as_spelled && !es.iter().any(|e| e.headword == word) {
                    return None;
                }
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
                let date = day(&fetched);
                Some(Version::new(word, date.clone(), date, texts))
            })
            .collect()
    }

    /// For a word TDK no longer has: its last entry.
    pub fn removed(&self, word: &str) -> Option<Removed> {
        let (data, fetched, replaced, _, _) = self
            .rows(word)
            .into_iter()
            .find(|(_, _, _, now, _)| now == "notfound")?;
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

    fn english() -> lang::Held {
        lang::hold(Lang::En)
    }

    fn notes(
        history: Option<&History>,
        replaced: Option<&Replaced>,
        word: &str,
        es: &[Entry],
        is_headword: impl Fn(&str) -> bool,
    ) -> Vec<Note> {
        super::notes_with(
            true,
            history,
            replaced,
            word,
            es,
            Current {
                fetched: "2026-12-02",
                is_headword: &is_headword,
                sibling_names: &|_| Vec::new(),
                lookup: &|_| Vec::new(),
            },
        )
    }

    fn db(versions: &[(&str, &str, &str, &str, &[&str])], spellings: &[[&str; 4]]) -> History {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE versions(word TEXT, first TEXT, last TEXT, sources TEXT, meanings TEXT);
             CREATE TABLE spellings(old TEXT, new TEXT, last_old TEXT, first_new TEXT);
             CREATE TABLE sightings(word TEXT, date TEXT, meanings TEXT, partial INTEGER);
             CREATE TABLE siblings(key TEXT, word TEXT);
             CREATE TABLE meta(key TEXT, value TEXT);
             INSERT INTO meta VALUES ('lineage', '1');",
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
            if !versions.iter().any(|v| v.0 == s[0]) {
                c.execute(
                    "INSERT INTO versions VALUES (?1, ?2, ?2, 'copy test', '[]')",
                    [s[0], s[2]],
                )
                .unwrap();
            }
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
            ["Meanings 3 and 4 were added between 2019 and 2023."]
        );
        lang::set(Lang::Tr);
        let tr: Vec<String> = notes(Some(&h), None, "alfa", &es, |_| false)
            .iter()
            .map(Note::text)
            .collect();
        assert_eq!(tr, ["3. ve 4. anlamlar 2019–2023 arasında eklendi."]);
        lang::set(Lang::En);
        let es = [entry("alfa", &[A, B, C])];
        assert_eq!(
            lines(&h, "alfa", &es),
            [
                "Meaning 3 was added between 2019 and 2023.",
                "A meaning from 2024 is absent from the current entry: “Helyum atomunun çekirdeği”."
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
                    "2019-06-06",
                    "2024-03-29",
                    "copy 2019,copy 2024",
                    &["Çünkü, şundan dolayı"],
                ),
            ],
            &[],
        );
        let es = [entry("zira", &["Çünkü, şundan dolayı"])];
        // "Çünkü, şundan dolayı" lost its clause after 2007 (reworded), and the other meaning went.
        assert_eq!(
            lines(&h, "zira", &es),
            [
                "A meaning from 2007 is absent from the current entry: “Dirsekten orta parmak ucuna kadar olan uzunluk ölçüsü, arşın…”"
            ]
        );
        lang::set(Lang::Tr);
        assert!(
            notes(Some(&h), None, "zira", &es, |_| false)[0]
                .text()
                .starts_with("2007'deki bir anlam bugünkü maddede yok")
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
            ["In 2007 it was spelled “hava alanı”; the spelling changed by 2019."]
        );
        lang::set(Lang::Tr);
        assert_eq!(
            notes(Some(&h), None, "havaalanı", &es, |_| false)[0].text(),
            "2007'de “hava alanı” diye yazılıyordu; en geç 2019'da değişti."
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
            ["In 2007 it was spelled “yeşilbiber”; the spelling changed by 2019."]
        );
        assert_eq!(
            lines(&h, "ünvan", &[]),
            ["In 2007 it was spelled “unvan”; the spelling changed by 2010."]
        );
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
            ["Meaning 1 was reworded between 2024 and 2026."]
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
            "In 2007 it was spelled “yeşilbiber”; the spelling changed by 2019. Current spelling: yeşil biber"
        );
        lang::set(Lang::Tr);
        assert_eq!(
            got.text(),
            "2007'de “yeşilbiber” diye yazılıyordu; en geç 2019'da değişti. Bugünkü yazım: yeşil biber"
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

    #[test]
    fn al_and_el_cross_references_do_not_depend_on_homograph_order() {
        let cases = [
            (
                "al",
                [
                    ("► kırmızı", "Kanın rengi, kızıl, kırmızı"),
                    ("► hile", "Aldatma, düzen, tuzak, hile"),
                ],
                "Yüze sürülen pembe düzgün, allık",
            ),
            (
                "el",
                [
                    ("► sahiplik", "Sahiplik, mülkiyet"),
                    ("► yabancı", "Yakınların dışında kalan kimse, yabancı"),
                ],
                "Aracı, vasıta",
            ),
        ];
        for (w, pairs, unrelated) in cases {
            let mut old = [unrelated, pairs[1].1, pairs[0].1];
            for _ in 0..2 {
                let h = db(&[(w, "2019", "2019", "copy 2019", &old)], &[]);
                for order in [[0, 1], [1, 0]] {
                    let entries = order.map(|i| entry(w, &[pairs[i].0]));
                    let got = notes(Some(&h), None, w, &entries, |_| false);
                    for n in got {
                        if let NoteKind::Meaning { senses, .. } = n.0 {
                            for s in senses {
                                assert_eq!(s.old.unwrap().1, pairs[order[s.entry - 1]].1);
                            }
                        }
                    }
                    assert_eq!(
                        notes(Some(&h), None, w, &entries, |_| false)
                            .iter()
                            .flat_map(Note::old_rows)
                            .count(),
                        2
                    );
                }
                old.reverse();
            }
        }
    }

    #[test]
    fn a_lookup_seeded_from_the_same_edition_does_not_prove_a_homograph_was_removed() {
        let h = db(
            &[(
                "kazı",
                "2024-03-29",
                "2024-03-29",
                "copy 2024",
                &["Kazma işi", "At etinden yapılmış sucuk"],
            )],
            &[],
        );
        assert!(
            super::notes_with(
                true,
                Some(&h),
                None,
                "kazı",
                &[entry("kazı", &["Kazma işi"])],
                Current {
                    fetched: "dump 2024-03-29",
                    is_headword: &|_| false,
                    sibling_names: &|_| Vec::new(),
                    lookup: &|_| Vec::new(),
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn a_legacy_mixed_archive_is_not_used_as_lineage_evidence() {
        let h = db(&[], &[]);
        h.conn.execute("DELETE FROM meta", []).unwrap();
        assert!(History::check(h.conn).is_none());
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
        assert_eq!(got(Some(&h), Some(&r)), ["Meaning 3 was added in 2026."]);
        assert_eq!(got(None, Some(&r)), ["Meaning 3 was added in 2026."]);
        // Without it, as before: the archive's newest form is 2024.
        assert_eq!(
            got(Some(&h), None),
            ["Meaning 3 was added between 2024 and 2026."]
        );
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
                "In 2007 it was spelled “hava alanı”; the spelling changed by 2019.",
                "The definition changed between 2007 and 2019."
            ]
        );
    }

    #[test]
    fn additions_and_losses_in_one_step_without_a_match_are_undecided() {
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
            ["Meanings 2 and 3 were added or rewritten from scratch between 2019 and 2023."]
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
            "A meaning from 2026 is absent from the current entry: “Kuzey Afrika'da yetişen bir bitki”."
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
    fn a_new_gloss_worded_like_an_old_one_may_be_a_split() {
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
            ["Meaning 2 was added or rewritten from scratch between 2019 and 2023."]
        );
    }

    #[test]
    fn taam_food_is_not_the_predecessor_of_the_act_of_eating() {
        let h = db(
            &[
                (
                    "taam",
                    "2007",
                    "2019-06-06",
                    "copy 2007,copy 2019",
                    &["Yemek, yiyecek"],
                ),
                (
                    "taam",
                    "2023-07-23",
                    "2023-07-23",
                    "copy 2023",
                    &["► yemek (I)", "Yemek yeme"],
                ),
            ],
            &[],
        );
        let got = notes(
            Some(&h),
            None,
            "taam",
            &[entry("taam", &["► yemek (I)", "Yemek yeme"])],
            |_| false,
        );
        assert_eq!(got[0].old_rows(), ["2019 · “Yemek, yiyecek”"]);
        assert!(matches!(&got[0].0, NoteKind::Meaning { senses, .. } if senses[0].number == 1));
        assert!(got.iter().skip(1).all(|n| n.old_rows().is_empty()));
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
    fn partial_disk_page_only_narrows_a_bracket_by_positive_exact_sightings() {
        let _lang = english();
        let old = "Omurları birbirine birleştiren ana madde";
        let new = "Omurları birbirine birleştiren kıkırdak madde";
        let other = "Disk atmada kullanılan tahta ağırşak";
        let e = [entry("disk", &[other, new])];
        let h = db(
            &[
                ("disk", "2007", "2007", "copy 2007", &[other, old]),
                (
                    "disk",
                    "2019-06-06",
                    "2024-03-29",
                    "copy 2019,copy 2024",
                    &[other, new],
                ),
            ],
            &[],
        );
        let add = |date, text| {
            h.conn
                .execute(
                    "INSERT INTO sightings VALUES ('disk', ?1, ?2, 1)",
                    rusqlite::params![date, serde_json::to_string(&[text]).unwrap()],
                )
                .unwrap();
        };
        let base = notes(Some(&h), None, "disk", &e, |_| false);
        assert_eq!(
            base[0].text(),
            "Meaning 2 was reworded between 2007 and 2019."
        );
        add("2014-01-01", other); // Absence of either relevant gloss is not evidence.
        add(
            "2018-01-01",
            "Omurları birbirine birleştiren kıkırdak benzeri madde",
        );
        assert_eq!(notes(Some(&h), None, "disk", &e, |_| false), base);
        add("2015-01-01", old);
        add("2017-01-01", new);
        let narrowed = notes(Some(&h), None, "disk", &e, |_| false);
        assert_eq!(
            narrowed[0].text(),
            "Meaning 2 was reworded between 2015 and 2017."
        );
        assert_eq!(narrowed[0].old_rows(), base[0].old_rows());
        add("2018-04-02", old); // Contradictory exact sightings do not invert the bracket.
        assert_eq!(notes(Some(&h), None, "disk", &e, |_| false), base);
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
        // With only a positional match nothing is said of which words carry over: the line says the
        // definition changed and shows what the one gloss read.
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
            got[1].text(),
            "The definition changed between 2007 and 2019."
        );
        assert_eq!(
            got[1].old_rows(),
            [format!("2007 \u{b7} \u{201c}{then}\u{201d}")]
        );
        // Other lines have nothing to show.
        assert!(got[0].old_rows().is_empty());
    }

    #[test]
    fn a_lone_gloss_that_shares_nothing_with_the_old_one_is_a_changed_definition() {
        let _lang = english();
        let h = db(
            &[
                (
                    "işkilli",
                    "2007",
                    "2007",
                    "copy 2007",
                    &["İşkil içinde bulunan, kuşkulu"],
                ),
                (
                    "işkilli",
                    "2019-06-06",
                    "2019-06-06",
                    "copy 2019",
                    &["Kuruntucu"],
                ),
                (
                    "işkilli",
                    "2023-07-23",
                    "2024-03-29",
                    "copy 2023",
                    &["► kuşkucu"],
                ),
            ],
            &[],
        );
        let es = [entry("işkilli", &["► kuşkucu"])];
        let got = notes(Some(&h), None, "işkilli", &es, |_| false);
        // The latest change is the one told: it names no sense number, and quotes what stood there.
        assert_eq!(got.len(), 1);
        assert_eq!(
            got[0].text(),
            "The definition changed between 2019 and 2023."
        );
        assert_eq!(got[0].old_rows(), ["2019 \u{b7} \u{201c}Kuruntucu\u{201d}"]);
        lang::set(Lang::Tr);
        assert_eq!(got[0].text(), "Tanım 2019–2023 arasında değişti.");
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
    fn surviving_content_can_hide_a_removal() {
        let _lang = english();
        let one = "Bir şeyin üst yanı";
        let two = "Bir şeyin üst yanı, yüzeyi";
        let h = db(&[("w", "2019", "2019", "copy 2019", &[one, two])], &[]);
        assert!(lines(&h, "w", &[entry("w", &[one])]).is_empty());
    }

    #[test]
    fn salon_and_son_nefes_are_not_removed_even_with_little_word_overlap() {
        let _lang = english();
        for (w, old, new, other) in [
            (
                "salon",
                "Bir evin en geniş bölümü",
                "Bir evde konukları ağırlamakta kullanılan en geniş oda",
                "Dükkân, mağaza",
            ),
            (
                "son nefes",
                "Ölümden önceki son anda alınan nefes",
                "Ölümden önce alınıp verilen soluk",
                "Hayatın sonu",
            ),
        ] {
            let h = db(
                &[
                    (w, "2007", "2007", "copy 2007", &[new, other, old]),
                    (w, "2019", "2019", "copy 2019", &[new, other]),
                ],
                &[],
            );
            assert!(lines(&h, w, &[entry(w, &[new, other])]).is_empty());
        }
    }

    #[test]
    fn son_nefes_a_returning_gloss_is_not_called_a_new_sense() {
        let _lang = english();
        let w = "son nefes";
        let old = "Ölümden önceki son anda alınan nefes";
        let kept = "Hayatın sonu";
        let new = "Ölümden önce alınıp verilen soluk";
        let h = db(
            &[
                (w, "2007", "2007", "copy 2007", &[old, kept]),
                (w, "2019", "2019", "copy 2019", &[kept]),
                (w, "2023", "2023", "copy 2023", &[new, kept]),
            ],
            &[],
        );
        assert_eq!(
            lines(&h, w, &[entry(w, &[new, kept])]),
            ["Meaning 1 was added or rewritten from scratch between 2019 and 2023.",]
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
            ["Ali 2: Meaning 2 was added between 2019 and 2023."]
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
            ["Meaning 2 was added between 2007 and 2019."]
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
            ["Meaning 1 was reworded between 2019 and 2023."]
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
                "Meaning 2 was added between 2019 and 2026.",
                "A meaning from 2019 is absent from the current entry: “Kuzey Afrika'da yetişen bir bitki”."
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
        assert_eq!(
            got(|_| false),
            ["In 2007 it was spelled “unvan”; the spelling changed by 2010."]
        );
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

    // ---- the review of 2026-11-30: each headword below is a real one, with its real glosses ----

    const Y07: (&str, &str) = ("2007", "copy 2007");
    const Y19: (&str, &str) = ("2019-06-06", "copy 2019");
    const Y23: (&str, &str) = ("2023-07-23", "copy 2023,copy 2024");

    /// Forms in the order 2007, 2019, 2023-2024 (a missing one is `None`), then what the app shows.
    fn real(word: &str, forms: [Option<&[&str]>; 3], now: &[&str]) -> Vec<Note> {
        let eds = [Y07, Y19, Y23];
        let last = ["2007", "2019-06-06", "2024-03-29"];
        // The archive keeps one row for copies that agree.
        let mut rows: Vec<(&str, &str, &str, String, &[&str])> = Vec::new();
        for (k, f) in forms.iter().enumerate() {
            let Some(ms) = f else { continue };
            match rows.last_mut() {
                Some(r) if r.4 == *ms => {
                    r.2 = last[k];
                    r.3 = format!("{},{}", r.3, eds[k].1);
                }
                _ => rows.push((word, eds[k].0, last[k], eds[k].1.to_string(), ms)),
            }
        }
        let rows: Vec<_> = rows
            .iter()
            .map(|(w, f, l, src, ms)| (*w, *f, *l, src.as_str(), *ms))
            .collect();
        let h = db(&rows, &[]);
        notes(Some(&h), None, word, &[entry(word, now)], |_| false)
    }

    /// What the notes say of sense `n`: its kind, and the quote it carries.
    fn of(notes: &[Note], n: usize) -> Option<(Change, Option<String>)> {
        notes.iter().find_map(|note| match &note.0 {
            NoteKind::Meaning { kind, senses, .. } => senses
                .iter()
                .find(|s| s.number == n)
                .map(|s| (*kind, s.old.as_ref().map(|(_, q)| q.clone()))),
            _ => None,
        })
    }

    fn removed(notes: &[Note]) -> Vec<String> {
        notes
            .iter()
            .filter_map(|n| match &n.0 {
                NoteKind::Removed { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn told_of(notes: &[Note], n: usize, old: &str) {
        let (kind, quote) = of(notes, n).unwrap_or_else(|| panic!("sense {n} has no note"));
        assert_eq!(kind, Change::Reworded, "sense {n}");
        assert_eq!(quote.as_deref(), Some(old), "sense {n}");
    }

    fn kind_of(notes: &[Note], n: usize) -> Option<Change> {
        of(notes, n).map(|x| x.0)
    }

    #[test]
    fn a_gloss_split_in_two_is_not_called_added() {
        // 1. şeyh, korunak, türemek, dimdik, kakımak, devce, hainlik.
        let got = real(
            "hainlik",
            [
                Some(&["Hain olma durumu veya haince davranış"]),
                Some(&["Hain olma durumu", "Haince davranış"]),
                Some(&["Hain olma durumu; çıyanlık", "Haince davranış", "► hıyanet"]),
            ],
            &["Hain olma durumu; çıyanlık", "Haince davranış", "► hıyanet"],
        );
        told_of(&got, 2, "Hain olma durumu veya haince davranış");
        assert_eq!(of(&got, 3), Some((Change::Added, None)));
        let got = real(
            "devce",
            [
                Some(&["Dev gibi, deve benzer"]),
                Some(&["Dev gibi", "(de'vce) Deve benzer bir biçimde"]),
                Some(&["Dev gibi", "(de'vce) Deve benzer bir biçimde"]),
            ],
            &["Dev gibi", "(de'vce) Deve benzer bir biçimde"],
        );
        told_of(&got, 1, "Dev gibi, deve benzer");
        told_of(&got, 2, "Dev gibi, deve benzer");
        let sheikh = [
            "Tarikat kurucusu, bir tarikatta en yüksek dereceye ulaşmış olan kimse",
            "Tarikat büyüğü veya tarikat kollarından birinin başında bulunan kimse",
            "Arap kabile ve aşireti başkanı",
        ];
        let ahi = "Ahi teşkilatında ve loncalarda bir esnaf birliğinin başı durumundaki kimse";
        let now = [sheikh[0], sheikh[1], sheikh[2], ahi];
        let got = real(
            "şeyh",
            [
                Some(&[
                    "Tarikat kurucusuna, bir tarikatta en yüksek dereceye ulaşmış olan kimseye, tarikat büyüklerine veya tarikat kollarından birinin başında bulunan kimseye verilen ad",
                    "Arap kabile ve aşireti başkanı",
                ]),
                Some(&sheikh),
                Some(&now),
            ],
            &now,
        );
        assert_eq!(kind_of(&got, 1), Some(Change::Reworded));
        assert_eq!(kind_of(&got, 2), Some(Change::Reworded));
        assert_eq!(of(&got, 4), Some((Change::Added, None)));
        let korunak = [
            "Tehlikeden kurtulmak, korunmak için yapılmış yer",
            "Sığınılan, saklanılan yapı, mağara gibi yer",
            "Koruyan, esirgeyen, saklayan kimse",
        ];
        let got = real(
            "korunak",
            [
                Some(&[
                    "Korunmak için yapılmış yer; sığınılan, saklanılan yapı, mağara gibi yer",
                    "Koruyan, esirgeyen, saklayan yer veya kimse",
                ]),
                Some(&korunak),
                None,
            ],
            &korunak,
        );
        for n in [1, 2, 3] {
            assert_eq!(kind_of(&got, n), Some(Change::Reworded), "korunak {n}");
        }
        let kak = [
            "Bir kimsenin yaptığı işin beğenilmediğini kendisine sert sözlerle söylemek",
            "Öfkelenmek, kızmak",
            "Darılmak",
        ];
        let got = real(
            "kakımak",
            [
                Some(&[
                    "Bir kimsenin yaptığı işin beğenilmediğini kendisine sert sözlerle söylemek; öfkelenmek, kızmak, darılmak, paylamak",
                ]),
                Some(&[kak[0], kak[1], kak[2], "Paylamak"]),
                Some(&[kak[0], kak[1], "► darılmak"]),
            ],
            &[kak[0], kak[1], "► darılmak"],
        );
        assert_eq!(kind_of(&got, 2), Some(Change::Reworded));
        assert_eq!(
            of(&got, 3),
            None,
            "a pointer to a synonym that was its own gloss"
        );
        let tur = [
            "Oluşmak, ortaya çıkmak, meydana çıkmak; gelmek",
            "Parçalanıp çoğalmak, üremek",
            "Bir yerde bir şey çoğalmak",
        ];
        let got = real(
            "türemek",
            [
                Some(&[
                    "Oluşmak, ortaya çıkmak, meydana çıkmak, parçalanıp çoğalmak",
                    "(bir kökten) Çıkmak",
                ]),
                Some(&[
                    "Oluşmak, ortaya çıkmak, meydana çıkmak",
                    "Parçalanıp çoğalmak, üremek",
                    "Çoğalmak",
                    "Bir kökten çıkmak",
                ]),
                Some(&tur),
            ],
            &tur,
        );
        assert_eq!(
            kind_of(&got, 2),
            Some(Change::Reworded),
            "türemek 2 came from a split gloss"
        );
        let dim = [
            "Çok dik; mum direk",
            "Sıkıntıları karşılayacak durumda olan, baş eğmeyen",
            "Çok dik bir biçimde",
            "► dosdoğru",
            "Kaskatı, çok sertleşmiş olarak",
            "Dikkatli, ısrarlı bir biçimde",
            "Dikkatli, ısrarlı (bakış)",
        ];
        let got = real(
            "dimdik",
            [
                Some(&[
                    "Çok dik (olarak)",
                    "Sağlıklı, zinde",
                    "Sıkıntıları karşılayacak durumda olan, baş eğmeyen, metin",
                    "(bakış için) Dikkatli, ısrarlı",
                    "Sağa sola sapmadan, dosdoğru",
                    "Kaskatı, çok sertleşmiş olarak",
                ]),
                Some(&[
                    "Çok dik, mum direk",
                    "Sağlıklı, zinde",
                    "Sıkıntıları karşılayacak durumda olan, baş eğmeyen, metin",
                    "Çok dik bir biçimde",
                    "Sağa sola sapmadan, dosdoğru",
                    "Kaskatı, çok sertleşmiş olarak",
                    "Dikkatli, ısrarlı (bakış)",
                ]),
                Some(&dim),
            ],
            &dim,
        );
        assert_ne!(
            kind_of(&got, 1),
            Some(Change::Added),
            "dimdik 1 grew out of an old gloss"
        );
    }

    #[test]
    fn a_half_of_a_split_is_not_added_or_rewritten_from_scratch() {
        // 2. tekel 1, seksener 1, verdi 1, kasaplık 1.
        let verdi = [
            "Bir borudan bir saniyede geçen suyun miktarı",
            "Bir iletken telden bir saniyede geçen elektriğin miktarı",
        ];
        let got = real(
            "verdi",
            [
                Some(&[
                    "Bir borudan bir saniyede geçen suyun veya bir iletken telden bir saniyede geçen elektriğin miktarı",
                ]),
                Some(&verdi),
                None,
            ],
            &verdi,
        );
        for n in [1, 2] {
            assert_eq!(kind_of(&got, n), Some(Change::Reworded), "verdi {n}");
        }
        let seksener = [
            "Seksen sayısının üleştirme sayı sıfatı",
            "Her birine seksen, her defasında sekseni bir arada olan",
        ];
        let got = real(
            "seksener",
            [
                Some(&[
                    "Seksen sayısının üleştirme sıfatı, her birine seksen, her defasında sekseni bir arada olan",
                ]),
                Some(&seksener),
                None,
            ],
            &seksener,
        );
        for n in [1, 2] {
            assert_eq!(kind_of(&got, n), Some(Change::Reworded), "seksener {n}");
        }
        let kasap = [
            "Kasap olma durumu, etçilik",
            "Kasabın yaptığı iş, etçilik",
            "Kesilmek üzere kesimevine gönderilen (hayvan)",
            "Kan dökücülük, hunharlık",
        ];
        let got = real(
            "kasaplık",
            [
                Some(&[
                    "Kasap olma durumu veya kasabın yaptığı iş",
                    "Kesim evine gönderilip kesilmek için ayrılmış (hayvan)",
                    "Kan dökücülük, hunharlık",
                ]),
                Some(&kasap),
                None,
            ],
            &kasap,
        );
        for n in [1, 2, 3] {
            assert_eq!(kind_of(&got, n), Some(Change::Reworded), "kasaplık {n}");
        }
        let tekel = [
            "Bir malın yapımının yalnızca bir kuruluşun elinde bulunduğu durum, inhisar, monopol",
            "Devletin herhangi bir üretim alanını elinde tutması, satışı tek elden yönetmesi ve fiyata hâkim olması durumu, inhisar, monopol",
            "Bir kişi veya kuruluşun herhangi bir alanda kazandığı büyük güç",
        ];
        let got = real(
            "tekel",
            [
                Some(&[
                    "Bir malın yapımının, tek bir kuruluşun elinde bulunduğu durum; herhangi bir üretim alanını devletin elinde tutma, satışı tek elden yönetme ve fiyata hâkim olma durumu, inhisar, monopol",
                    "Bir tek şeye tek başına sahip çıkma",
                ]),
                Some(&tekel),
                None,
            ],
            &tekel,
        );
        for n in [1, 2] {
            assert_eq!(kind_of(&got, n), Some(Change::Reworded), "tekel {n}");
        }
    }

    #[test]
    fn a_pointer_does_not_take_the_old_gloss_from_the_definition_that_names_it() {
        // 3. neden: sense 3 “► niçin” points to a synonym that ends the old definition of sense 1.
        let long = "Bir olayı doğuran başka bir olayı sormak için kullanılan bir söz";
        let last = "Bir varlığı veya olayı etkileyen, oluşturan, doğuran şey; sebep, illet";
        let now = [
            format!("{long}; ne"),
            "► niçin".to_string(),
            last.to_string(),
        ];
        let got = real(
            "neden",
            [
                None,
                Some(&[
                    &format!("{long}; niçin"),
                    "Bir varlığı veya olayı etkileyen, oluşturan, doğuran şey, sebep, illet",
                ]),
                Some(&[&now[0], &now[1], &now[2]]),
            ],
            &[&now[0], &now[1], &now[2]],
        );
        told_of(&got, 1, &format!("{long}; niçin"));
        assert_eq!(of(&got, 2), None, "the pointer has no note");
        // A gloss that is only synonyms is still what a pointer to one of them replaces.
        let got = real(
            "taam",
            [
                Some(&["Yemek, yiyecek"]),
                None,
                Some(&["► yemek (I)", "Yemek yeme"]),
            ],
            &["► yemek (I)", "Yemek yeme"],
        );
        assert_eq!(
            of(&got, 1).map(|x| x.1),
            Some(Some("Yemek, yiyecek".into()))
        );
    }

    #[test]
    fn the_headwords_own_stem_does_not_pair_glosses() {
        // 4. öğretmenlik, barcılık, denizcilik.
        let got = real(
            "öğretmenlik",
            [
                Some(&["Öğretmenin görevi"]),
                None,
                Some(&[
                    "Öğretmen olma durumu; muallimlik",
                    "Öğretmenin mesleği; muallimlik",
                ]),
            ],
            &[
                "Öğretmen olma durumu; muallimlik",
                "Öğretmenin mesleği; muallimlik",
            ],
        );
        for n in [1, 2] {
            assert_eq!(
                of(&got, n),
                Some((Change::Undecided, None)),
                "öğretmenlik {n}"
            );
        }
        for (w, old, now) in [
            (
                "barcılık",
                &["Barcı olma durumu", "Barcının işi veya mesleği"][..],
                "Barcının yaptığı iş",
            ),
            (
                "denizcilik",
                &[
                    "Denizlerde sefer yapma işi",
                    "Denizle, gemi işletmesiyle ilgili meslek",
                    "Deniz sporculuğu",
                ][..],
                "Denizcinin yaptığı iş",
            ),
        ] {
            let got = real(w, [Some(old), Some(&[now]), None], &[now]);
            assert_eq!(of(&got, 1), Some((Change::Undecided, None)), "{w}");
        }
    }

    #[test]
    fn a_year_is_the_year_not_an_edition() {
        // 6.
        let h = db(
            &[(
                "lâubalî",
                "2007",
                "2007",
                "copy 2007",
                &["Çekingen olmayan"],
            )],
            &[["lâubalî", "laubali", "2007", "2016-01-01"]],
        );
        let es = [entry("laubali", &["Çekingen olmayan"])];
        let got = {
            let _l = lang::hold(Lang::Tr);
            notes(Some(&h), None, "laubali", &es, |_| false)
        };
        let tr = {
            let _l = lang::hold(Lang::Tr);
            got[0].text()
        };
        assert_eq!(
            tr,
            "2007'de “lâubalî” diye yazılıyordu; en geç 2016'da değişti."
        );
        let _en = english();
        assert_eq!(
            got[0].text(),
            "In 2007 it was spelled “lâubalî”; the spelling changed by 2016."
        );
        let gone = "Kaldırılan anlam gizemi";
        let got = real(
            "w",
            [
                Some(&["Bir şeyin üst yanı", gone]),
                None,
                Some(&["Bir şeyin üst yanı"]),
            ],
            &["Bir şeyin üst yanı"],
        );
        assert_eq!(removed(&got), [gone]);
        assert_eq!(
            got[0].text(),
            "A meaning from 2007 is absent from the current entry: “Kaldırılan anlam gizemi”."
        );
        lang::set(Lang::Tr);
        assert_eq!(
            got[0].text(),
            "2007'deki bir anlam bugünkü maddede yok: “Kaldırılan anlam gizemi”."
        );
        lang::set(Lang::En);
        let got = real(
            "w",
            [
                None,
                Some(&["Bir şeyin üst yanı", gone]),
                Some(&["Bir şeyin üst yanı"]),
            ],
            &["Bir şeyin üst yanı"],
        );
        lang::set(Lang::Tr);
        assert_eq!(
            got[0].text(),
            "2019'daki bir anlam bugünkü maddede yok: “Kaldırılan anlam gizemi”."
        );
        lang::set(Lang::En);
    }

    #[test]
    fn the_quote_and_the_removal_carry_the_last_year_the_wording_was_seen() {
        let _lang = english();
        // 7. tevsi: the 2007 and 2019 copies agree, so the wording was last seen in 2019.
        let got = real(
            "tevsi",
            [
                Some(&["Genişletme, yayma"]),
                Some(&["Genişletme, yayma"]),
                Some(&["► genişletme", "► yayma"]),
            ],
            &["► genişletme", "► yayma"],
        );
        assert_eq!(
            got[0].old_rows()[0],
            "2019 \u{b7} \u{201c}Genişletme, yayma\u{201d}"
        );
        // kanıksamak: a sense still there in 2019 is not “from 2007”.
        let same = [
            "Çok tekrarlama sebebiyle etkilenmez olmak; alışmak",
            "Bıkkınlık getirmek, usanmak",
        ];
        let now = same[0];
        let got = real(
            "kanıksamak",
            [Some(&same), Some(&same), Some(&[now])],
            &[now],
        );
        assert!(got.iter().any(|n| n.text()
            == "A meaning from 2019 is absent from the current entry: “Bıkkınlık getirmek, usanmak”."));
    }

    #[test]
    fn an_undated_current_answer_names_no_bound_it_does_not_have() {
        let _lang = english();
        let (a, b) = ("Bir şeyin üst yanı", "Bir kuşun kanadı ve içi");
        let h = db(&[("w", "2024-03-29", "2024-03-29", "copy 2024", &[a])], &[]);
        let es = [entry("w", &[a, b])];
        let got = super::notes_with(
            true,
            Some(&h),
            None,
            "w",
            &es,
            Current {
                fetched: "",
                is_headword: &|_| false,
                sibling_names: &|_| Vec::new(),
                lookup: &|_| Vec::new(),
            },
        );
        assert_eq!(got[0].text(), "Meaning 2 was added after 2024.");
        lang::set(Lang::Tr);
        assert_eq!(got[0].text(), "2. anlam 2024'ten sonra eklendi.");
        lang::set(Lang::En);
    }

    #[test]
    fn what_the_lookup_shows_is_what_dates_the_notes() {
        // 8. Both databases hold the word: the crawl's file's row is the one the page shows.
        let entry = r#"[{"madde":"w","anlamlarListe":[{"anlam":"Bir şey"}]}]"#;
        let mk = |sql: &str| {
            let c = Connection::open_in_memory().unwrap();
            c.execute_batch(&format!(
                "CREATE TABLE gts(word TEXT PRIMARY KEY, status TEXT, data TEXT, json TEXT, fetched TEXT);
                 CREATE TABLE gtsy(word TEXT PRIMARY KEY, status TEXT, data TEXT, json TEXT, fetched TEXT); {sql}"
            ))
            .unwrap();
            c
        };
        let row = |table: &str, w: &str, at: &str| {
            format!("INSERT INTO {table} VALUES ('{w}', 'ok', '{entry}', '{entry}', '{at}');")
        };
        let crawl =
            mk(&(row("gtsy", "w", "2026-11-29 10:00:00")
                + &row("gtsy", "v", "2026-11-29 10:00:00")));
        let cache =
            mk(&(row("gtsy", "w", "2026-12-01 08:00:00")
                + &row("gtsy", "u", "2026-12-01 08:00:00")));
        let store = crate::dict::Store::from_connections(Some(crawl), Some(cache));
        assert_eq!(store.observed_at("w"), "2026-11-29 10:00:00");
        assert_eq!(store.observed_at("v"), "2026-11-29 10:00:00");
        assert_eq!(store.observed_at("u"), "2026-12-01 08:00:00");
        // An old file's row is not read: only the new file is the dictionary.
        let gts = mk(&row("gts", "w", "2026-12-05 00:00:00"));
        let store = crate::dict::Store::from_connections(Some(gts), None);
        assert_eq!(store.observed_at("w"), "");
        assert_eq!(store.observed_at("none"), "");
    }

    #[test]
    fn a_dated_answer_closes_the_bracket_and_a_stale_one_says_nothing() {
        // 8. With the crawl's date (not an empty one) the stale guard sees a real date.
        let _lang = english();
        let h = db(
            &[
                (
                    "w",
                    "2019-06-06",
                    "2019-06-06",
                    "copy 2019",
                    &["Bir şeyin üst yanı ile yüzeyi"],
                ),
                (
                    "w",
                    "2024-03-29",
                    "2024-03-29",
                    "copy 2024",
                    &["Bir şeyin üst yanı ile yüzü"],
                ),
            ],
            &[],
        );
        let es = [entry("w", &["Bir şeyin üst yanı ile yüzeyi ve dışı"])];
        let at = |fetched: &str| {
            super::notes_with(
                true,
                Some(&h),
                None,
                "w",
                &es,
                Current {
                    fetched,
                    is_headword: &|_| false,
                    sibling_names: &|_| Vec::new(),
                    lookup: &|_| Vec::new(),
                },
            )
        };
        assert_eq!(
            at("2026-11-29")[0].text(),
            "Meaning 1 was reworded between 2024 and 2026."
        );
        assert!(
            at("2020-01-01").is_empty(),
            "an answer older than the copy is no successor"
        );
    }

    #[test]
    fn a_lone_gloss_then_and_now_is_a_changed_definition_with_its_old_row() {
        // 9a. objektiflik, tereke, mimar.
        let _lang = english();
        let got = real(
            "tereke",
            [
                Some(&["Ölen bir kimseden kalan her şey, bırakıt"]),
                Some(&["Miras"]),
                Some(&["Miras"]),
            ],
            &["► miras"],
        );
        assert_eq!(got.len(), 1);
        assert_eq!(
            got[0].text(),
            "The definition changed between 2007 and 2019."
        );
        assert_eq!(
            got[0].old_rows(),
            ["2007 \u{b7} \u{201c}Ölen bir kimseden kalan her şey, bırakıt\u{201d}"]
        );
        let got = real(
            "objektiflik",
            [
                Some(&["Objektif olma durumu"]),
                Some(&["Nesnellik"]),
                Some(&["Nesnellik"]),
            ],
            &["► nesnellik"],
        );
        assert_eq!(
            got[0].text(),
            "The definition changed between 2007 and 2019."
        );
        let mimar = "Yapıları belirli ölçü ve kurallara göre tasarlayan kimse";
        let got = real(
            "mimar",
            [
                Some(&["Yapıların plânını yapıp bunların gerçekleşmesini sağlayan, yöneten kimse"]),
                Some(&["Yapıların planını hazırlayıp bunların gerçekleşmesini sağlayan kimse"]),
                Some(&[mimar]),
            ],
            &[mimar],
        );
        assert_eq!(got.len(), 1);
        assert_eq!(
            got[0].old_rows(),
            [
                "2019 \u{b7} \u{201c}Yapıların planını hazırlayıp bunların gerçekleşmesini sağlayan kimse\u{201d}"
            ]
        );
    }

    #[test]
    fn true_removals_show_and_the_doubtful_ones_stay_withheld() {
        // 9b. Shown: roba, halk, kırmak, eylemcilik, gösteriş.
        let roba = "Bir giyeceğin göğüsle omuz arasında kalan bölümüne eklenen parça";
        let got = real(
            "roba",
            [Some(&["Giysi, giyecek", roba]), Some(&[roba]), None],
            &[roba],
        );
        assert_eq!(removed(&got), ["Giysi, giyecek"]);
        let got = real(
            "eylemcilik",
            [
                Some(&[
                    "Eylemci olma durumu",
                    "İnsan hayatı ve düşüncesinde başlıca gerçekliğin etki ve eylem olduğunu öne süren öğreti ve dünya görüşü, aktivizm",
                ]),
                Some(&["Eylemci olma durumu"]),
                None,
            ],
            &["Eylemci olma durumu"],
        );
        assert_eq!(removed(&got).len(), 1);
        let got = real(
            "gösteriş",
            [
                None,
                Some(&[
                    "Gösterme işi",
                    "Göze çarpıcı nitelik, göz alıcılık",
                    "Görkem",
                ]),
                Some(&["Göstermek işi", "Göze çarpıcı nitelik; tumturak"]),
            ],
            &["Göstermek işi", "Göze çarpıcı nitelik; tumturak"],
        );
        assert_eq!(removed(&got), ["Görkem"]);
        let halk = "Aynı ülkede yaşayan, aynı kültür özelliklerine sahip olan, aynı uyruktaki insan topluluğu; cumhur, folk";
        let got = real(
            "halk",
            [
                Some(&[halk, "Aydınların dışında kalan topluluk"]),
                Some(&[halk]),
                None,
            ],
            &[halk],
        );
        assert_eq!(removed(&got), ["Aydınların dışında kalan topluluk"]);
        let got = real(
            "kırmak",
            [
                Some(&[
                    "Vurarak veya ezerek parçalamak",
                    "Daha iyi bir sonuç elde etmek",
                ]),
                Some(&["Vurarak veya ezerek parçalamak"]),
                None,
            ],
            &["Vurarak veya ezerek parçalamak"],
        );
        assert_eq!(removed(&got), ["Daha iyi bir sonuç elde etmek"]);
        // Withheld: the sense can live on in a sense that appeared, or in the pointer's target.
        let got = real(
            "tütsülemek",
            [
                Some(&[
                    "Türlü amaçlarla bir yeri tütsü dumanıyla doldurmak, tütsü yapmak",
                    "İçki içmek, sarhoş olmak",
                ]),
                Some(&["Türlü amaçlarla bir yeri tütsü dumanıyla doldurmak, tütsü yapmak"]),
                Some(&[
                    "Türlü amaçlarla bir yeri tütsü dumanıyla doldurmak; tütsü yapmak",
                    "Sarhoş etmek",
                ]),
            ],
            &[
                "Türlü amaçlarla bir yeri tütsü dumanıyla doldurmak; tütsü yapmak",
                "Sarhoş etmek",
            ],
        );
        assert!(removed(&got).is_empty());
        for (w, old, now) in [
            (
                "mazeret",
                &[
                    "Kendini veya başka birini özürlü göstermek için ileri sürülen sebep, özür",
                    "Bir kimseyi özürlü gösteren durum veya olay",
                ][..],
                &["► özür", "► bahane"][..],
            ),
            (
                "mahlas",
                &[
                    "Bir kimsenin ikinci adı",
                    "Şairlerin eserlerinde kullandıkları takma ad",
                ][..],
                &["► takma ad"][..],
            ),
            (
                "ozan",
                &["Halk şairi", "Şiir yazar kimse, şair"][..],
                &["► şair"][..],
            ),
            (
                "hamaliye",
                &["Taşıma ücreti", "Hamallık"][..],
                &["► hamallık"][..],
            ),
        ] {
            let got = real(w, [Some(old), None, Some(now)], now);
            assert!(removed(&got).is_empty(), "{w}");
        }
        for (w, old, now) in [
            (
                "işkilli",
                &["İşkil içinde bulunan, kuşkulu, kuruntucu, vesveseli, müvesvis"][..],
                &["► kuşkucu"][..],
            ),
            (
                "hamiş",
                &["Mektup kâğıdının boş bir yerine yazılan ek düşünce, çıkma, not (post scriptum)"]
                    [..],
                &["► çıkma"][..],
            ),
            (
                "ataş",
                &["Tutacak"][..],
                &["Kâğıtları birbirine tutturmak için kullanılan, telden yapılmış araç; tutturgaç"]
                    [..],
            ),
        ] {
            let got = real(w, [Some(old), None, Some(now)], now);
            assert!(removed(&got).is_empty(), "{w}");
        }
    }

    #[test]
    fn a_shared_word_in_the_last_open_place_is_no_evidence_of_a_rewording() {
        // 9c. çapkın 4.
        let now = [
            "Geçici aşklar ve ilişkiler peşinde koşan (kimse), hovarda",
            "Cinsellik hatırlatan",
            "Haylaz",
            "Okşayıcı bir seslenme sözü",
        ];
        let got = real(
            "çapkın",
            [
                Some(&[
                    "Geçici aşklar arkasında koşan",
                    "Cinsellik taşıyan veya hatırlatan",
                    "Haylaz",
                    "Okşayıcı bir söz gibi de kullanılır",
                ]),
                Some(&now),
                None,
            ],
            &now,
        );
        assert_eq!(of(&got, 4), Some((Change::Undecided, None)));
    }

    // ---- round 3 of the review (2026-11-30): false notes the round-2 rules introduced ----

    #[test]
    fn a_gloss_that_leans_on_its_neighbour_is_not_told_as_gone() {
        // 1(A). Kumandı, Alman, metro: “Bu boydan olan kimse” is “and this tribe's member”.
        let kum = "Kuzey Altaylarda yaşayan bir Türk halkı ve bu halkın soyundan olan kimse";
        let got = real(
            "Kumandı",
            [
                Some(&["Kuzey Altaylarda yaşayan bir Türk boyu ve bu boydan olan kimse"]),
                Some(&[
                    "Kuzey Altaylarda yaşayan bir Türk boyu",
                    "Bu boydan olan kimse",
                ]),
                Some(&[kum]),
            ],
            &[kum],
        );
        assert!(removed(&got).is_empty());
        let alman = "Almanya’da yaşayan, Cermen soyundan halk veya bu halkın soyundan olan kimse";
        let got = real(
            "Alman",
            [
                Some(&[
                    "Cermen soyundan olan halk ve bu halktan olan kimse",
                    "Alman halkına, Almanya'ya özgü olan şey",
                ]),
                Some(&["Cermen soyundan olan halk", "Bu halktan olan kimse"]),
                Some(&[alman]),
            ],
            &[alman],
        );
        assert!(removed(&got).is_empty());
        let metro = "Büyükşehirlerde semtler arasında işleyen, ulaşımı yerin altında sağlayan tren; yer altı treni";
        let got = real(
            "metro",
            [
                Some(&[
                    "Büyük şehirlerde semtler arasında işleyen yer altı demir yolu hattı",
                    "Bu hatta çalışan taşıt",
                ]),
                Some(&[metro]),
                None,
            ],
            &[metro],
        );
        assert!(removed(&got).is_empty());
    }

    #[test]
    fn several_senses_folded_into_one_rewritten_gloss_are_not_told_as_gone() {
        // 1(B). çevirmenlik, telaffuz, mırmır, atomcu, simülasyon.
        let now = "Çevirmenin yaptığı iş; çeviricilik, dilmaçlık, tercümanlık, mütercimlik";
        let got = real(
            "çevirmenlik",
            [
                Some(&["Çevirmen olma durumu, mütercimlik", "Çevirmenin görevi"]),
                Some(&[now]),
                None,
            ],
            &[now],
        );
        assert!(removed(&got).is_empty());
        let now = "Kelimenin ses, hece, ton ve vurgu bakımından söylenişi; sesletim, söyleyiş, artikülasyon";
        let got = real(
            "telaffuz",
            [None, Some(&["Söyleyiş", "Boğumlanma"]), Some(&[now])],
            &[now],
        );
        assert!(removed(&got).is_empty());
        let now = "Sularımızda yaşayan bir tür yılan balığı (Echelus myrus)";
        let got = real(
            "mırmır",
            [
                Some(&["Bir tür kedi", "Yüzgeçsiz, uzun çıplak gövdeli balık"]),
                Some(&[now]),
                None,
            ],
            &[now],
        );
        assert!(removed(&got).is_empty());
        let now = [
            "Atomla uğraşan kimse",
            "Atomculuk felsefesini benimseyen kimse",
        ];
        let got = real(
            "atomcu",
            [
                Some(&["Atomculuk yanlısı (kimse)", "Atomla ilgili"]),
                Some(&["Atomla uğraşan kimse"]),
                Some(&now),
            ],
            &now,
        );
        assert!(removed(&got).is_empty());
    }

    #[test]
    fn a_short_gloss_is_not_a_clause_of_the_long_one_beside_it() {
        // 1(C). kömür 2 “Siyah renkli” replaced “Koyu kara rengi belirtmek için kullanılır”.
        let long = "Karbonlu maddelerin kapalı ve havasız yerlerde için için yanmasından veya çok uzun süre derin toprak katmanları altında kalıp birtakım kimyasal değişmelere uğramasından oluşan, siyah renkli, bitkisel kaynaklı, içinde yüksek oranda karbon bulunan katı yakıt";
        let got = real(
            "kömür",
            [
                Some(&[long, "Koyu kara rengi belirtmek için kullanılır"]),
                Some(&[long, "Siyah renkli"]),
                Some(&[long, "Siyah renkli"]),
            ],
            &[long, "Siyah renkli"],
        );
        assert!(removed(&got).is_empty());
        assert_eq!(
            of(&got, 2),
            Some((Change::Undecided, None)),
            "not reworded from the coal gloss"
        );
        let mik = "Mıknatısla ilgili, kendinde mıknatıs özellikleri bulunan";
        let got = real(
            "manyetik",
            [
                Some(&[
                    mik,
                    "Yüzetine manyetik kayıt yoluyla bilginin depolanabildiği bir mıknatıslanabilir kaplaması olan plâk şekilli tabaka",
                ]),
                Some(&[mik, "Manyetik disk"]),
                Some(&[mik, "Mıknatıslanabilme özelliği olan ortam"]),
            ],
            &[mik, "Mıknatıslanabilme özelliği olan ortam"],
        );
        assert!(removed(&got).is_empty());
    }

    #[test]
    fn a_short_gloss_against_a_lone_role_gloss_is_not_told_as_gone() {
        // 1(D). boyacılık, fotoğrafçılık, çıkışma.
        for (w, old, now) in [
            (
                "boyacılık",
                &["Boya yapma veya satma işi", "Boyacının yaptığı iş"][..],
                "Boyacının yaptığı iş",
            ),
            (
                "fotoğrafçılık",
                &["Fotoğraf çekme yöntemi", "Fotoğrafçının mesleği"][..],
                "Fotoğrafçının yaptığı iş",
            ),
            (
                "çıkışma",
                &["Çıkışmak işi", "Birine sert sözler söylemek"][..],
                "Çıkışmak işi",
            ),
        ] {
            let got = real(w, [Some(old), Some(&[now]), None], &[now]);
            assert!(removed(&got).is_empty(), "{w}");
        }
    }

    #[test]
    fn one_shared_word_in_the_last_open_place_pairs_nothing() {
        // 2. keler 2 and yalnız 3 shared only “takım” and “(ya'lnız)”.
        let reptile = "Kertenkele, bukalemun gibi yerde sürünerek ilerleyen, beşer parmak ve dörder ayaklı, çok uzun kuyruklu sürüngenlerin ortak adı";
        let shark = "Köpek balıkları takımının kelergiller familyasından, ılık ve tropik denizlerde yaşayan, uzunluğu 1,5 metre kadar olan, bir defada 20 yavru doğuran bir tür balık; keler balığı (Rhina squatina)";
        let got = real(
            "keler",
            [
                Some(&["Sürüngenler sınıfının kelerler takımından olan hayvanların genel adı"]),
                Some(&[
                    "Köpek balıkları takımının kelergiller familyasından, ılık ve tropik denizlerde yaşayan, uzunluğu 1,5 metre kadar olan, bir defada 20 yavru doğuran bir tür balık, keler balığı (Rhina squatina)",
                ]),
                Some(&[reptile, shark]),
            ],
            &[reptile, shark],
        );
        for n in [1, 2] {
            let (kind, quote) = of(&got, n).unwrap_or((Change::Added, None));
            assert_ne!(kind, Change::Reworded, "keler {n}");
            assert_eq!(quote, None, "keler {n} quotes nothing it is not from");
        }
        let now = [
            "Yanında başkaları bulunmayan",
            "(ya'lnız) ► tek başına",
            "(ya'lnız) Sadece",
            "► yalnızca",
            "“Ama, fakat” anlamlarında bir söz",
            "Toplumsal ilişkilerden yoksun veya yoksun bırakılan kişi",
        ];
        let got = real(
            "yalnız",
            [
                Some(&[
                    "Yanında başkaları bulunmayan",
                    "Yanında başkaları olmayarak",
                    "Sadece, salt",
                    "Ama, şu kadar ki, ancak, fakat",
                    "Toplumsal ilişkilerden yoksun veya yoksun bırakılan kişi",
                ]),
                Some(&[
                    "Yanında başkaları bulunmayan",
                    "(ya'lnız) Yanında başkaları olmayarak",
                    "(ya'lnız) Yalnızca",
                    "Ama",
                    "Toplumsal ilişkilerden yoksun veya yoksun bırakılan kişi",
                ]),
                Some(&now),
            ],
            &now,
        );
        assert_ne!(
            of(&got, 3).map(|x| x.1),
            Some(Some("(ya'lnız) Yanında başkaları olmayarak".to_string())),
            "yalnız 3 is not that gloss reworded"
        );
    }

    #[test]
    fn a_gloss_word_for_word_in_an_older_copy_is_no_news() {
        // 3. Çağatayca 1: the 2023 copy lacks the homograph, the 2024 one has it as in 2019.
        let (a, b, c) = (
            "Adını Cengiz“in ikinci oğlu Çağatay”dan alan, Doğu Türkçesinin XV. yüzyılda oluşan yazı dili",
            "Bu Türkçeyle yazılmış olan",
            "► Çağatay Türkçesi",
        );
        let h = db(
            &[
                ("Çağatayca", "2007", "2007", "copy 2007", &[a]),
                (
                    "Çağatayca",
                    "2019-06-06",
                    "2019-06-06",
                    "copy 2019",
                    &[a, b],
                ),
                ("Çağatayca", "2023-07-23", "2023-07-23", "copy 2023", &[c]),
                (
                    "Çağatayca",
                    "2024-03-29",
                    "2024-03-29",
                    "copy 2024",
                    &[a, b, c],
                ),
            ],
            &[],
        );
        let got = notes(
            Some(&h),
            None,
            "Çağatayca",
            &[entry("Çağatayca", &[a, b, c])],
            |_| false,
        );
        for n in [1, 2] {
            assert_eq!(of(&got, n), None, "sense {n}");
        }
    }

    #[test]
    fn a_definition_changed_line_is_for_entries_with_one_gloss_today() {
        // 4. uydurmacılık, peşkeş.
        let now = [
            "Uydurmacının işi",
            "► palavracılık",
            "Kural dışı kelime uydurma işi",
        ];
        let got = real(
            "uydurmacılık",
            [
                Some(&["Uydurmacının işi"]),
                Some(&["Palavracılık"]),
                Some(&now),
            ],
            &now,
        );
        assert!(
            got.iter()
                .all(|n| n.old_rows().iter().all(|r| !r.contains("Uydurmacının işi")))
        );
        assert!(got.iter().all(|n| !matches!(
            &n.0,
            NoteKind::Meaning {
                kind: Change::Redefined,
                ..
            }
        )));
        let now = ["Yaranmak amacıyla uygunsuz olarak verilen şey", "► armağan"];
        let got = real(
            "peşkeş",
            [
                Some(&["Armağan"]),
                Some(&["Yaranmak amacıyla uygunsuz olarak verilen şey"]),
                Some(&now),
            ],
            &now,
        );
        assert!(got.iter().all(|n| !matches!(
            &n.0,
            NoteKind::Meaning {
                kind: Change::Redefined,
                ..
            }
        )));
    }

    #[test]
    fn a_gloss_that_moved_to_a_homograph_in_another_case_is_not_told_as_gone() {
        // manav / Manav: “Genellikle Romanya ve Bulgaristan'dan göç etmiş kimse” went to the proper name.
        let _lang = english();
        let (a, b, c) = (
            "Meyve ve sebze satan yer",
            "Meyve ve sebze satan kimse",
            "Genellikle Romanya ve Bulgaristan'dan göç etmiş kimse",
        );
        let h = db(
            &[
                ("manav", "2007", "2007", "copy 2007", &[a, b, c]),
                ("manav", "2019-06-06", "2024-03-29", "copy 2019", &[a, b]),
                (
                    "Manav",
                    "2019-06-06",
                    "2024-03-29",
                    "copy 2019",
                    &["Balkanlardan göç etmiş, genellikle Marmara bölgesinde yaşayan bir topluluk"],
                ),
            ],
            &[],
        );
        let es = [entry("manav", &[a, b])];
        let got = super::notes_with(
            true,
            Some(&h),
            None,
            "manav",
            &es,
            Current {
                fetched: "2026-11-29",
                is_headword: &|_| false,
                sibling_names: &|_| vec!["Manav".to_string()],
                lookup: &|_| Vec::new(),
            },
        );
        assert!(removed(&got).is_empty(), "{got:?}");
    }

    #[test]
    fn open_upper_bound_is_not_narrowed_by_a_later_sense() {
        let b = |lo: &str, hi: &str| Bracket {
            lo: lo.into(),
            hi: hi.into(),
        };
        let mut d = b("2010", "");
        lineage::widen(&mut d, &b("2005", "2019"));
        assert_eq!(d, b("2005", ""));
        let mut d = b("2010", "2015");
        lineage::widen(&mut d, &b("2012", ""));
        assert_eq!(d, b("2010", ""));
        lineage::widen(&mut d, &b("2012", "2019"));
        assert_eq!(d, b("2010", ""));
        let mut d = b("2010", "2015");
        lineage::widen(&mut d, &b("2012", "2019"));
        assert_eq!(d, b("2010", "2019"));
    }

    #[test]
    fn visible_set_drops_removals_before_fitting() {
        let removed = || {
            Note(NoteKind::Removed {
                text: "x".into(),
                edition: "2007".into(),
                dates: Bracket {
                    lo: "2007".into(),
                    hi: "2019".into(),
                },
            })
        };
        let spelling = || {
            Note(NoteKind::Spelling {
                old: "a".into(),
                new: "b".into(),
                edition: "2007".into(),
                dates: Bracket {
                    lo: "2007".into(),
                    hi: "2019".into(),
                },
            })
        };
        let mut all: Vec<Note> = (0..MAX_NOTES).map(|_| removed()).collect();
        all.extend((0..=MAX_NOTES).map(|_| spelling()));
        let got = visible_notes(all, false);
        assert_eq!(got.len(), MAX_NOTES, "{got:?}");
        assert!(matches!(got.last().unwrap().0, NoteKind::More(n) if n == 2));
        assert!(!got.iter().any(|n| matches!(n.0, NoteKind::Removed { .. })));
    }

    #[test]
    fn no_removal_line_is_shown_in_this_release() {
        // The display is off (SHOW_REMOVALS); the notes behind it are still found.
        let _lang = english();
        let one = "Bir şeyin üst yanı";
        let h = db(
            &[
                (
                    "w",
                    "2007",
                    "2007",
                    "copy 2007",
                    &[one, "Kaldırılan anlam gizemi"],
                ),
                ("w", "2019-06-06", "2024-03-29", "copy 2019", &[one]),
            ],
            &[],
        );
        let es = [entry("w", &[one])];
        let cur = || Current {
            fetched: "2026-11-29",
            is_headword: &|_| false,
            sibling_names: &|_| Vec::new(),
            lookup: &|_| Vec::new(),
        };
        let shown = super::notes(Some(&h), None, "w", &es, cur());
        assert!(
            shown
                .iter()
                .all(|n| !matches!(n.0, NoteKind::Removed { .. })),
            "{shown:?}"
        );
        assert!(shown.is_empty());
        let all = super::notes_with(true, Some(&h), None, "w", &es, cur());
        assert_eq!(removed(&all), ["Kaldırılan anlam gizemi"]);
    }

    #[test]
    fn one_shared_stem_pairs_a_rewording_only_when_it_is_the_whole_shorter_gloss() {
        // mafya 2 and mırmır share one stem with an unrelated old gloss; abece and lehimlemek are
        // the whole of their short gloss.
        let got = real(
            "mafya",
            [
                Some(&[
                    "Gizli örgüt",
                    "Bu örgüte mensup olan kimse ve başka bir söz",
                ]),
                None,
                Some(&[
                    "Çıkar amacıyla kurulan gizli suç örgütü",
                    "Bu örgüte mensup olan kimse",
                ]),
            ],
            &[
                "Çıkar amacıyla kurulan gizli suç örgütü",
                "Bu örgüte mensup olan kimse",
            ],
        );
        assert_ne!(
            of(&got, 2).and_then(|x| x.1),
            Some("Gizli örgüt".to_string())
        );
        let now = "Sularımızda yaşayan bir tür yılan balığı (Echelus myrus)";
        let got = real(
            "mırmır",
            [
                Some(&["Bir tür kedi", "Yüzgeçsiz, uzun çıplak gövdeli balık"]),
                Some(&[now]),
                None,
            ],
            &[now],
        );
        assert_ne!(
            of(&got, 1).and_then(|x| x.1),
            Some("Bir tür kedi".to_string())
        );
        let got = real(
            "abece",
            [
                Some(&["Başlangıç"]),
                None,
                Some(&["Bir şeyin başlangıç noktası ve ilk adımı"]),
            ],
            &["Bir şeyin başlangıç noktası ve ilk adımı"],
        );
        told_of(&got, 1, "Başlangıç");
        let got = real(
            "lehimlemek",
            [
                Some(&["Bağlamak"]),
                None,
                Some(&["Madeni parçaları lehimle bağlamak"]),
            ],
            &["Madeni parçaları lehimle bağlamak"],
        );
        told_of(&got, 1, "Bağlamak");
    }

    // ---- the review of 2026-12-09 ----

    const COPIES: &str = "2007, 2019-06-06, 2023-07-23, 2024-03-29";

    fn meaning_notes_of(got: &[Note]) -> Vec<(&Change, &Bracket, &Vec<String>)> {
        got.iter()
            .filter_map(|n| match &n.0 {
                NoteKind::Meaning {
                    kind,
                    dates,
                    missing,
                    ..
                } => Some((kind, dates, missing)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_pointer_that_gained_or_lost_a_homograph_number_is_the_same_gloss() {
        // H1: “► yaşlı (I)” and “► yaşlı” point to the same word.
        for (then, now) in [
            ("► yaşlı (I)", "► yaşlı"),
            ("► yaşlı", "► yaşlı (II)"),
            ("► yaşlı (I), ihtiyar", "► yaşlı, ihtiyar (II)"),
        ] {
            let h = db(
                &[(
                    "koca",
                    "2019-06-06",
                    "2024-03-29",
                    "copy 2019,copy 2023,copy 2024",
                    &["Eş, erkek eş", then],
                )],
                &[],
            );
            let es = [entry("koca", &["Eş, erkek eş", now])];
            let got = notes(Some(&h), None, "koca", &es, |_| false);
            assert!(got.is_empty(), "{then} → {now}: {got:?}");
        }
        // Another word pointed to is still a change.
        let h = db(
            &[(
                "koca",
                "2019-06-06",
                "2019-06-06",
                "copy 2019",
                &["► yaşlı (I)"],
            )],
            &[],
        );
        let got = notes(
            Some(&h),
            None,
            "koca",
            &[entry("koca", &["► ihtiyar"])],
            |_| false,
        );
        assert!(!got.is_empty());
    }

    #[test]
    fn a_replaced_answer_inside_a_span_of_copies_never_dates_a_change_backwards() {
        // H3: the archive saw [A, B] in 2019 and 2024; TDK's answer kept from 2021 read [A, C].
        let _lang = english();
        let h = db(
            &[(
                "w",
                "2019-06-06",
                "2024-03-29",
                "copy 2019,copy 2023,copy 2024",
                &[A, B],
            )],
            &[],
        );
        let r = replaced_db(&[("w", "2021-05-01 10:00:00", "2026-12-01", "ok", &[A, C])]);
        let got = notes(Some(&h), Some(&r), "w", &[entry("w", &[A, D])], |_| false);
        assert!(!got.is_empty());
        for (_, dates, _) in meaning_notes_of(&got) {
            assert!(dates.hi.is_empty() || dates.lo <= dates.hi, "{dates:?}");
        }
        for n in &got {
            assert!(!n.text().contains("2021 and 2019"), "{}", n.text());
        }
        // And a bracket that comes in backwards is still read forwards.
        let b = Bracket {
            lo: "2021-05-01".into(),
            hi: "2019-06-06".into(),
        };
        assert_eq!(b.text(), "between 2019 and 2021");
    }

    #[test]
    fn a_lower_case_words_old_answer_is_not_a_form_of_the_capitalised_one() {
        // H4: lower("Irak") is “ırak”, another word.
        let r = replaced_db(&[(
            "ırak",
            "2026-11-28 04:00:00",
            "2026-12-01",
            "ok",
            &["Uzak", "Uzakta bulunan"],
        )]);
        let es = [entry("Irak", &["Asya'da bir ülke"])];
        let got = notes(None, Some(&r), "Irak", &es, |_| false);
        assert!(got.is_empty(), "{got:?}");
        // The rule's own case: the answer for “ali” holds “Ali” spelled exactly so.
        let r = replaced_entries(&[(
            "ali",
            "2026-11-28 04:00:00",
            "2026-12-01",
            "ok",
            vec![("ali", &[A][..]), ("Ali", &[B][..])],
        )]);
        let got = notes(None, Some(&r), "Ali", &[entry("Ali", &[C])], |_| false);
        assert!(!got.is_empty(), "Ali's old form is in the ali answer");
    }

    #[test]
    fn a_lead_gloss_turned_pointer_does_not_depend_on_other_glosses_changing() {
        // H5: whether “Genişletme, yayma” → “► genişletme” is told must not turn on whether the
        // other gloss changed in between (which splits the entry's forms).
        type Rows<'a> = &'a [(&'a str, &'a str, &'a str, &'a str, &'a [&'a str])];
        let told = |versions: Rows<'_>, now: &[&str]| {
            let mut h = db(versions, &[]);
            h.copies = COPIES.into();
            let got = notes(Some(&h), None, "tevsi", &[entry("tevsi", now)], |_| false);
            of(&got, 1).is_some()
        };
        let lead = "Genişletme, yayma";
        let now = ["► genişletme", "Üçüncü öteki"];
        let one: Rows<'_> = &[
            (
                "tevsi",
                "2007",
                "2019-06-06",
                "copy 2007,copy 2019",
                &[lead, "Üçüncü öteki"],
            ),
            (
                "tevsi",
                "2023-07-23",
                "2024-03-29",
                "copy 2023,copy 2024",
                &now,
            ),
        ];
        let split: Rows<'_> = &[
            (
                "tevsi",
                "2007",
                "2007",
                "copy 2007",
                &[lead, "Birinci öteki"],
            ),
            (
                "tevsi",
                "2019-06-06",
                "2019-06-06",
                "copy 2019",
                &[lead, "İkinci öteki"],
            ),
            (
                "tevsi",
                "2023-07-23",
                "2024-03-29",
                "copy 2023,copy 2024",
                &now,
            ),
        ];
        assert_eq!([told(one, &now), told(split, &now)], [true, true]);
        // A lead gloss reworded before it became a pointer (bazen) stays untold, split or not.
        let (l1, l2) = ("Ara sıra, arada bir, kimi vakit", "Ara sıra, kimileyin");
        let now = ["► ara sıra", "Üçüncü öteki"];
        let one: Rows<'_> = &[
            ("tevsi", "2007", "2007", "copy 2007", &[l1, "Üçüncü öteki"]),
            (
                "tevsi",
                "2019-06-06",
                "2019-06-06",
                "copy 2019",
                &[l2, "Üçüncü öteki"],
            ),
            (
                "tevsi",
                "2023-07-23",
                "2024-03-29",
                "copy 2023,copy 2024",
                &now,
            ),
        ];
        let split: Rows<'_> = &[
            ("tevsi", "2007", "2007", "copy 2007", &[l1, "Birinci öteki"]),
            (
                "tevsi",
                "2019-06-06",
                "2019-06-06",
                "copy 2019",
                &[l2, "İkinci öteki"],
            ),
            (
                "tevsi",
                "2023-07-23",
                "2023-07-23",
                "copy 2023",
                &["► ara sıra", "Dördüncü öteki"],
            ),
            ("tevsi", "2024-03-29", "2024-03-29", "copy 2024", &now),
        ];
        assert_eq!([told(one, &now), told(split, &now)], [false, false]);
    }

    #[test]
    fn a_change_across_a_copy_without_the_entry_says_so() {
        // z12: present in 2007, missing from the 2019 copy, back in 2023.
        let _lang = english();
        let old = "Bir şeyin başlangıç noktası";
        let new = "Bir şeyin başlangıç noktası ve ilk adımı olan yer";
        let mut h = db(
            &[
                (
                    "abece",
                    "2007",
                    "2007",
                    "copy 2007",
                    &["Başlangıç noktası, ilk"],
                ),
                (
                    "abece",
                    "2023-07-23",
                    "2024-03-29",
                    "copy 2023,copy 2024",
                    &[new],
                ),
            ],
            &[],
        );
        h.copies = COPIES.into();
        let got = notes(Some(&h), None, "abece", &[entry("abece", &[new])], |_| {
            false
        });
        let lines: Vec<_> = got.iter().map(Note::text).collect();
        assert_eq!(
            lines,
            [
                "Meaning 1 was reworded between 2007 and 2023. The 2019 copy does not have the entry."
            ]
        );
        // The language is already held (by `english`): switch it, never take the lock twice.
        lang::set(Lang::Tr);
        let tr = got[0].text();
        lang::set(Lang::En);
        assert!(tr.ends_with(" 2019 kopyasında madde yok."), "{tr}");
        // With the 2019 copy holding it, nothing more is said.
        let mut h = db(
            &[
                (
                    "abece",
                    "2007",
                    "2019-06-06",
                    "copy 2007,copy 2019",
                    &["Başlangıç noktası, ilk"],
                ),
                (
                    "abece",
                    "2023-07-23",
                    "2024-03-29",
                    "copy 2023,copy 2024",
                    &[new],
                ),
            ],
            &[],
        );
        h.copies = COPIES.into();
        let got = notes(Some(&h), None, "abece", &[entry("abece", &[new])], |_| {
            false
        });
        assert!(meaning_notes_of(&got).iter().all(|(_, _, m)| m.is_empty()));
        assert!(!got[0].text().contains("copy"), "{}", got[0].text());
        let _ = old;
    }

    #[test]
    fn hidden_removals_cost_no_lookup() {
        // z24: with the removal lines off, the pointers' targets are not looked up for them.
        let one = "Bir şeyin üst yanı";
        let h = db(
            &[
                (
                    "w",
                    "2007",
                    "2007",
                    "copy 2007",
                    &[one, "Kaldırılan anlam gizemi"],
                ),
                ("w", "2019-06-06", "2024-03-29", "copy 2019", &[one]),
            ],
            &[],
        );
        let es = [entry("w", &[one, "► başka"])];
        let asked = std::cell::Cell::new(0);
        let lookup = |_: &str| {
            asked.set(asked.get() + 1);
            vec![entry("başka", &["Kaldırılan anlam gizemi değil"])]
        };
        let cur = || Current {
            fetched: "2026-11-29",
            is_headword: &|_| false,
            sibling_names: &|_| Vec::new(),
            lookup: &lookup,
        };
        super::notes(Some(&h), None, "w", &es, cur());
        assert_eq!(asked.get(), 0);
        super::notes_with(true, Some(&h), None, "w", &es, cur());
        assert!(asked.get() > 0, "the removal path still runs for the gate");
    }
}
