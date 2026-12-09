//! Align complete adjacent forms. Page sightings are deliberately not inputs to the alignment.

use super::*;

type Terms<'a> = HashSet<&'a str>;

fn terms(p: &str) -> Terms<'_> {
    const STOP: &[&str] = &[
        "bir", "ve", "veya", "ile", "için", "olan", "olarak", "bu", "şey", "kimse", "gibi", "vb",
        "da", "de", "bk", "olma", "durumu", "işi", "biçimde",
    ];
    p.split_whitespace()
        .filter(|t| !STOP.contains(t))
        .filter_map(|t| {
            let mut cs = t.char_indices();
            cs.nth(2)?;
            Some(cs.nth(2).map_or(t, |(i, _)| &t[..i]))
        })
        .collect()
}

/// The headword's own stems say nothing about which sense a gloss is: “Öğretmenin görevi” and
/// “Öğretmen olma durumu” share only the word being defined.
fn own_term(t: &str, head: &[&str]) -> bool {
    head.contains(&t)
}

fn senses_terms<'a>(p: &'a str, head: &[&str]) -> Terms<'a> {
    terms(p)
        .into_iter()
        .filter(|t| !own_term(t, head))
        .collect()
}

/// “Çevirmenin yaptığı iş”, “Boyacı olma durumu”: a gloss that only names the headword's role.
fn generic(p: &str) -> bool {
    ["iş", "işi", "durumu"]
        .iter()
        .any(|tail| p.rsplit_once(' ').is_some_and(|(_, last)| last == *tail))
}

/// What follows a cross-reference mark, when the gloss is a pointer.
fn pointer(s: &str) -> Option<&str> {
    let s = s.trim_start();
    Some(
        s.strip_prefix('►')
            .or_else(|| s.strip_prefix("bk."))
            .or_else(|| s.strip_prefix("343 "))?
            .trim(),
    )
}

/// A pointed-to word without the homograph number after it: “yaşlı (I)” is “yaşlı”.
fn without_number(t: &str) -> &str {
    t.rsplit_once('(')
        .filter(|(_, n)| {
            n.ends_with(')')
                && n.len() > 1
                && n[..n.len() - 1]
                    .chars()
                    .all(|c| "IVX0123456789".contains(c))
        })
        .map_or(t, |(text, _)| text.trim_end())
}

fn target(s: &str) -> Option<String> {
    let p = plain(without_number(pointer(s)?));
    (!p.is_empty()).then_some(p)
}

/// The words a pointer names, each without its homograph number: “► yaşlı (I), ihtiyar” and
/// “► yaşlı, ihtiyar (II)” point to the same words. A homograph number is TDK's numbering of the
/// target's entries, not part of this gloss's wording.
fn targets(s: &str) -> Option<Vec<String>> {
    let ts: Vec<String> = pointer(s)?
        .split([',', ';'])
        .map(|t| plain(without_number(t.trim())))
        .filter(|t| !t.is_empty())
        .collect();
    (!ts.is_empty()).then_some(ts)
}

/// The same gloss: the same words, or pointers to the same words whatever homograph numbers they
/// carry.
fn same_gloss(a: &Version, i: usize, b: &Version, j: usize) -> bool {
    a.plain[i] == b.plain[j]
        || targets(&a.texts[i]).is_some_and(|t| targets(&b.texts[j]) == Some(t))
}

fn names(p: &str, target: &str) -> bool {
    p.match_indices(target).any(|(at, _)| {
        (at == 0 || p.as_bytes()[at - 1] == b' ')
            && (at + target.len() == p.len() || p.as_bytes()[at + target.len()] == b' ')
    })
}

fn cross_ref(a: &Version, i: usize, b: &Version, j: usize) -> bool {
    target(&a.texts[i]).is_some_and(|t| names(&b.plain[j], &t))
        || target(&b.texts[j]).is_some_and(|t| names(&a.plain[i], &t))
}

// A pointer to one of the explicitly listed synonyms outranks a merely similar phrase.
// For example taam's “Yemek, yiyecek” is the food sense, not the act “Yemek yeme”.
fn synonym_ref(a: &Version, i: usize, b: &Version, j: usize, short_only: bool) -> bool {
    let points = |reference: &str, defined: &str| {
        target(reference).is_some_and(|t| {
            // A long definition ending in a synonym is a definition first (“…söz; niçin”).
            if short_only
                && defined
                    .split([',', ';'])
                    .any(|part| part.split_whitespace().count() > 2)
            {
                return false;
            }
            let mut parts = defined.split([',', ';']);
            let Some(first) = parts.next() else {
                return false;
            };
            let Some(second) = parts.next() else {
                return false;
            };
            std::iter::once(first)
                .chain(std::iter::once(second))
                .chain(parts)
                .map(plain)
                .any(|synonym| synonym == t)
        })
    };
    points(&a.texts[i], &b.texts[j]) || points(&b.texts[j], &a.texts[i])
}

/// Reviewed continuity where the complete editions and the partial gloss are unambiguous but
/// their words alone do not align. Match the attested text, not every future gloss of these words.
fn reviewed(a: &Version, i: usize, b: &Version, j: usize) -> bool {
    let (p, q) = (a.plain[i].as_str(), b.plain[j].as_str());
    (a.word == "bademcik"
        && b.word == "bademcik"
        && p == "ağız boşluğunun sonunda iki yana yerleşmiş badem biçiminde"
        && q.starts_with("boğazın iki yanında solunum yoluna ve yutağa ")
        && q.ends_with("badem şeklindeki ağ dokusu kesecikleri"))
        || (a.word == "hava alanı"
            && b.word == "havaalanı"
            && p == "uçakların kalkıp inmesi için yapılmış düz açık ve asfaltlanmış geniş yer uçak alanı"
            && q == "içerisindeki bina tesis ve donatımlar dahil uçakların iniş kalkış ve yer hareketlerini yaparken kullanabilmeleri amacıyla belirlenmiş ülke içindeki uçuşların yapıldığı saha")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Match {
    Exact,
    ShortSynonym,
    SynonymReference,
    Reference,
    Similar,
    Words,
    /// Made of part of an older gloss that has other successors.
    Split,
    /// Made of part of an older gloss that is still there unchanged: nothing new.
    Covered,
    Slot,
}

struct Step {
    from: Vec<Option<(usize, Match)>>,
    /// New glosses with no successor that still share words with an old gloss taken by another:
    /// which of the two is the newcomer cannot be told.
    contested: Vec<bool>,
    lost: Vec<usize>,
    gained: bool,
}

fn align(a: &Version, b: &Version) -> Step {
    let mut from = vec![None; b.texts.len()];
    let mut used = vec![false; a.texts.len()];
    let (head_a, head_b) = (plain(&a.word), plain(&b.word));
    let head: Vec<&str> = terms(&head_a).into_iter().chain(terms(&head_b)).collect();
    let ta: Vec<_> = a.core.iter().map(|p| senses_terms(p, &head)).collect();
    let tb: Vec<_> = b.core.iter().map(|p| senses_terms(p, &head)).collect();
    for how in [
        Match::Exact,
        Match::ShortSynonym,
        Match::Similar,
        Match::SynonymReference,
        Match::Reference,
        Match::Words,
    ] {
        let mut candidates = Vec::new();
        for (i, p) in a
            .plain
            .iter()
            .enumerate()
            .filter(|(i, p)| !used[*i] && !p.is_empty())
        {
            for (j, q) in b
                .plain
                .iter()
                .enumerate()
                .filter(|(j, q)| from[*j].is_none() && !q.is_empty())
            {
                let score = match how {
                    Match::Exact if same_gloss(a, i, b, j) => 1.0,
                    Match::ShortSynonym if synonym_ref(a, i, b, j, true) => 1.0,
                    Match::SynonymReference if synonym_ref(a, i, b, j, false) => 1.0,
                    Match::Similar if alike(p, q) => dice(p, q).max(0.01),
                    Match::Reference if cross_ref(a, i, b, j) || reviewed(a, i, b, j) => 1.0,
                    Match::Words => {
                        let shared = ta[i].intersection(&tb[j]).count();
                        let small = ta[i].len().min(tb[j].len());
                        // One shared stem pairs only when it is the whole of the shorter gloss
                        // (abece “Başlangıç”); otherwise two are needed.
                        if (shared >= 2 && shared * 2 >= small) || (shared == 1 && small == 1) {
                            // Among plausible candidates prefer more shared words, not a lone
                            // generic five-letter stem covering the whole of a short gloss.
                            shared as f32 + 2.0 * shared as f32 / (ta[i].len() + tb[j].len()) as f32
                        } else {
                            0.0
                        }
                    }
                    _ => 0.0,
                };
                if score > 0.0 {
                    candidates.push((score, i.abs_diff(j), i, j));
                }
            }
        }
        if how == Match::Words {
            // Equally good pairs cannot be told apart by their place in the list.
            let best = |key: fn(&(f32, usize, usize, usize)) -> usize| {
                let mut best: HashMap<usize, (f32, usize)> = HashMap::new();
                for c in &candidates {
                    let e = best.entry(key(c)).or_insert((c.0, 0));
                    if c.0 > e.0 {
                        *e = (c.0, 0);
                    }
                    if c.0 == e.0 {
                        e.1 += 1;
                    }
                }
                best
            };
            let (by_new, by_old) = (best(|c| c.3), best(|c| c.2));
            let tied = |c: &(f32, usize, usize, usize)| {
                by_new[&c.3].1 > 1 && by_new[&c.3].0 == c.0
                    || by_old[&c.2].1 > 1 && by_old[&c.2].0 == c.0
            };
            let ambiguous: HashSet<_> = candidates
                .iter()
                .filter(|c| tied(c))
                .flat_map(|c| [(true, c.3), (false, c.2)])
                .collect();
            candidates.retain(|c| {
                !ambiguous.contains(&(true, c.3)) && !ambiguous.contains(&(false, c.2))
            });
        }
        candidates.sort_unstable_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then(a.1.cmp(&b.1))
                .then(a.2.cmp(&b.2))
                .then(a.3.cmp(&b.3))
        });
        for (_, _, i, j) in candidates {
            if !used[i] && from[j].is_none() {
                used[i] = true;
                from[j] = Some((i, how));
            }
        }
    }
    // The one old gloss and the one new gloss left in the same place: only that nothing else is
    // left to pair them with, and a shared word is no evidence. It goes before any split, so a
    // short new gloss is not taken for a clause of a long sibling (kömür “Siyah renkli”).
    let unpaired: Vec<_> = (0..used.len()).filter(|&i| !used[i]).collect();
    let fresh: Vec<_> = (0..from.len()).filter(|&j| from[j].is_none()).collect();
    if let ([i], [j]) = (&unpaired[..], &fresh[..])
        && i == j
        && used.len() == from.len()
        && !a.plain[*i].is_empty()
        && !b.plain[*j].is_empty()
    {
        from[*j] = Some((*i, Match::Slot));
        used[*i] = true;
    }
    // A gloss that holds most of another gloss's words and more is that gloss cut in two.
    let open: Vec<_> = (0..from.len())
        .filter(|&j| from[j].is_none() && !b.plain[j].is_empty())
        .collect();
    // For a split the whole of each gloss counts, the headword's own stem too; but the stem alone
    // never makes one (“Öğretmen olma durumu” is not a part of “Öğretmenin görevi”).
    let (fa, fb): (Vec<_>, Vec<_>) = (
        a.core.iter().map(|p| terms(p)).collect(),
        b.core.iter().map(|p| terms(p)).collect(),
    );
    for j in open {
        let mut best = Vec::new();
        if fb[j].len() >= 2 {
            for i in (0..used.len()).filter(|&i| fa[i].len() >= fb[j].len()) {
                let shared = fa[i].intersection(&fb[j]).count();
                if shared * 5 >= fb[j].len() * 3 && ta[i].intersection(&tb[j]).next().is_some() {
                    best.push((shared, i));
                }
            }
        }
        if best.is_empty() {
            // Or its first clause is how a longer old gloss begins (“Kasap olma durumu; …”).
            let first = plain(b.texts[j].split([',', ';']).next().unwrap_or_default());
            if first.split(' ').count() >= 2 {
                for (i, old) in a.plain.iter().enumerate() {
                    if old
                        .strip_prefix(&first)
                        .is_some_and(|rest| rest.starts_with(' '))
                    {
                        best.push((1, i));
                    }
                }
            }
        }
        best.sort_unstable_by(|x, y| y.cmp(x));
        if let Some(&(top, i)) = best.first()
            && best.get(1).is_none_or(|(next, _)| *next < top)
        {
            let kept = from
                .iter()
                .any(|f| matches!(f, Some((k, Match::Exact)) if *k == i));
            from[j] = Some((i, if kept { Match::Covered } else { Match::Split }));
            used[i] = true;
        }
    }
    let contested = (0..from.len())
        .map(|j| {
            from[j].is_none()
                && ta.iter().any(|t| {
                    let shared = t.intersection(&tb[j]).count();
                    shared > 0 && shared * 2 >= t.len().min(tb[j].len())
                })
        })
        .collect();
    let lost: Vec<_> = (0..used.len()).filter(|&i| !used[i]).collect();
    let gained: Vec<_> = (0..from.len()).filter(|&j| from[j].is_none()).collect();
    Step {
        contested,
        lost,
        gained: gained.iter().any(|&j| from[j].is_none()),
        from,
    }
}

#[derive(Clone, Debug)]
pub(super) struct Sighting {
    pub word: String,
    pub date: String,
    pub texts: Vec<String>,
}

fn bounds(
    old: &Version,
    i: Option<usize>,
    new: &Version,
    j: Option<usize>,
    pages: &[Sighting],
) -> Bracket {
    let baseline = Bracket {
        lo: old.last.clone(),
        hi: new.first.clone(),
    };
    let mut narrowed = baseline.clone();
    for p in pages
        .iter()
        .filter(|p| p.date > baseline.lo && (baseline.hi.is_empty() || p.date < baseline.hi))
    {
        if let Some(i) = i
            && p.word == old.word
            && p.date > narrowed.lo
            && p.texts.contains(&old.texts[i])
        {
            narrowed.lo.clone_from(&p.date);
        }
        if let Some(j) = j
            && p.word == new.word
            && (narrowed.hi.is_empty() || p.date < narrowed.hi)
            && p.texts.contains(&new.texts[j])
        {
            narrowed.hi.clone_from(&p.date);
        }
    }
    if !narrowed.hi.is_empty() && narrowed.lo >= narrowed.hi {
        baseline
    } else {
        narrowed
    }
}

fn matches(a: &Version, i: usize, b: &Version) -> bool {
    let p = &a.plain[i];
    b.plain
        .iter()
        .enumerate()
        .any(|(j, q)| p == q || alike(p, q) || cross_ref(a, i, b, j))
}

/// Most of the words of `b`'s gloss `j` stand in one gloss of `v`, and not only the headword's own.
fn within(b: &Version, j: usize, v: &Version) -> bool {
    let head = plain(&b.word);
    let head: Vec<&str> = terms(&head).into_iter().collect();
    let new = terms(&b.core[j]);
    new.len() >= 2
        && v.core.iter().any(|p| {
            let old = terms(p);
            let shared: Vec<_> = old.intersection(&new).collect();
            old.len() >= new.len()
                && shared.len() * 5 >= new.len() * 3
                && shared.iter().any(|t| !own_term(t, &head))
        })
}

fn same_opening(p: &str, q: &str) -> bool {
    let mut p = p.split_whitespace();
    let mut q = q.split_whitespace();
    matches!((p.next(), q.next(), p.next(), q.next()), (Some(a), Some(b), Some(c), Some(d))
        if a == b && a.chars().count() >= 5 && c.chars().count() >= 4 && d.chars().count() >= 4
            && (c.starts_with(d) || d.starts_with(c)))
}

/// The full copies dated strictly inside `dates` that hold no form of the chain: the entry was not
/// in them, so the line must not read as one entry changing continuously across them.
fn missing_from(copies: &[String], chain: &[Version], dates: &Bracket) -> Vec<String> {
    copies
        .iter()
        .filter(|d| {
            dates.lo < **d
                && (dates.hi.is_empty() || **d < dates.hi)
                && !chain.iter().any(|v| v.first <= **d && **d <= v.last)
        })
        .map(|d| year(d))
        .collect()
}

/// What the meaning notes are drawn from besides the forms themselves.
pub(super) struct Evidence<'a> {
    pub observed: &'a str,
    pub siblings: &'a [Version],
    pub pages: &'a [Sighting],
    pub lookup: &'a dyn Fn(&str) -> Vec<Entry>,
    /// The dates of the archive's full copies (`meta` `copies`).
    pub copies: &'a [String],
    /// Whether the removals are looked for at all (`SHOW_REMOVALS`, or the gate).
    pub removals: bool,
}

/// Collect the latest change on each current sense's lineage, then old senses with no successor.
pub(super) fn meaning_notes(
    entries: &[(usize, &Entry)],
    many: bool,
    mut chain: Vec<Version>,
    evidence: &Evidence<'_>,
) -> Vec<Note> {
    let Evidence {
        observed,
        siblings,
        pages,
        lookup,
        copies,
        removals,
    } = *evidence;
    let Some(last) = chain.last() else {
        return Vec::new();
    };
    if !observed.is_empty() && observed < last.last.as_str() {
        // A stale dictionary cannot be the successor of a newer edition.
        return Vec::new();
    }
    let mut meta = Vec::new();
    let mut texts = Vec::new();
    for (ei, e) in entries {
        for (mi, m) in e.meanings.iter().enumerate() {
            meta.push((*ei + 1, mi + 1, &e.headword));
            texts.push(m.text.clone());
        }
    }
    let now = Version::new(
        &entries[0].1.headword,
        observed.into(),
        observed.into(),
        texts,
    );
    if now.plain.iter().all(String::is_empty) {
        return Vec::new();
    }
    chain.push(now);
    let now = chain.last().unwrap();
    let steps: Vec<_> = chain.windows(2).map(|w| align(&w[0], &w[1])).collect();
    // The copy bracket keys the group; changing the evidence must not change how the lines group
    // or how many fit in the box. Enclose the bounds of all its senses, rather than intersecting.
    type Groups = BTreeMap<(Change, usize, Bracket), (Bracket, Vec<SenseChange>)>;
    let mut groups = Groups::new();
    // (step, current sense) of every sense with no ancestor to name: where the sense appeared.
    let mut births = Vec::new();
    for (j0, &(entry, number, _)) in meta.iter().enumerate() {
        if now.plain[j0].is_empty() {
            continue;
        }
        let (mut j, mut change) = (j0, None);
        let mut returned = false;
        let mut same_lead = target(&now.texts[j0]);
        // The wordings this sense had before: they change only when this gloss is rewritten.
        let mut wordings: HashSet<&str> = HashSet::new();
        for (k, step) in steps.iter().enumerate().rev() {
            let (a, b) = (&chain[k], &chain[k + 1]);
            if a.last == b.first && !matches!(step.from[j], Some((_, Match::Exact))) {
                // Different answers stamped with the same edition/day are not successive
                // observations. In particular a seeded lookup can lack some of its homographs.
                break;
            }
            match step.from[j] {
                Some((_, Match::Covered)) => break,
                Some((i, how)) => {
                    if same_lead.as_ref().is_some_and(|lead| {
                        a.plain[i] != *lead
                            && !a.texts[i]
                                .split_once(',')
                                .is_some_and(|(first, _)| plain(first) == *lead)
                    }) {
                        same_lead = None;
                    }
                    wordings.insert(&a.plain[i]);
                    if change.is_some() && a.plain[i] == now.plain[j0] {
                        returned = true;
                    }
                    if how != Match::Exact && change.is_none() {
                        // A bare slot match protects against false additions/removals. It cannot
                        // establish that the same sense was rewritten rather than replaced.
                        let kind = if how != Match::Slot {
                            Change::Reworded
                        } else if a.texts.len() == 1 && b.texts.len() == 1 && now.texts.len() == 1 {
                            // The only gloss then and the only gloss now: whatever else it is, the
                            // definition is no longer the one it was.
                            Change::Redefined
                        } else {
                            Change::Undecided
                        };
                        change = Some((kind, k, Some(i), j));
                    }
                    j = i;
                }
                None => {
                    let already_named =
                        target(&b.texts[j]).is_some_and(|t| a.plain.iter().any(|p| names(p, &t)));
                    // A synonym split off as its own gloss has not appeared for the first time.
                    let old_component = chain[..=k].iter().any(|v| {
                        v.texts
                            .iter()
                            .any(|t| t.split([',', ';']).any(|part| plain(part) == b.plain[j]))
                    });
                    // Word for word in an older copy: it has been there, whatever copy lacked it.
                    let word_for_word = chain[..=k]
                        .iter()
                        .any(|v| v.plain.iter().any(|p| *p == b.plain[j]));
                    if change.is_none()
                        && !already_named
                        && !old_component
                        && !word_for_word
                        && !siblings
                            .iter()
                            .any(|s| !s.last.is_empty() && s.first <= a.last && matches(b, j, s))
                    {
                        // Even if all old senses have an assigned successor, a second gloss
                        // resembling an older one may be a split or a returning sense.
                        let older_match = chain[..=k].iter().any(|v| {
                            matches(b, j, v)
                                || v.plain.iter().any(|p| same_opening(p, &b.plain[j]))
                                || within(b, j, v)
                        });
                        let one_then_and_now = a.texts.len() == 1 && now.texts.len() == 1;
                        let kind = if step.lost.is_empty()
                            && !step.contested[j]
                            && !older_match
                            && !one_then_and_now
                        {
                            Change::Added
                        } else {
                            Change::Undecided
                        };
                        change = Some((kind, k, None, j));
                    }
                    break;
                }
            }
        }
        // A long-standing lead gloss reduced to a pointer to the same word/phrase carries no
        // new definition (e.g. the two editions starting with “Ara sıra,” → “► ara sıra”).
        // Long-standing is counted in the wordings the sense itself went through (bazen: “Ara sıra,
        // arada bir, kimi vakit”, “Ara sıra, kimileyin”, “► ara sıra”), not in forms of the entry:
        // those multiply whenever another gloss changes.
        let long_lead = same_lead.is_some() && wordings.len() >= 3;
        let Some((kind, k, i, j)) = change.filter(|_| !returned && !long_lead) else {
            continue;
        };
        if matches!(kind, Change::Added | Change::Undecided) {
            births.push((k, j0));
        }
        let (a, b) = (&chain[k], &chain[k + 1]);
        let narrowed = bounds(a, i, b, Some(j), pages);
        let baseline = Bracket {
            lo: a.last.clone(),
            hi: b.first.clone(),
        };
        let (dates, senses) = groups
            .entry((kind, entry, baseline))
            .or_insert_with(|| (narrowed.clone(), Vec::new()));
        widen(dates, &narrowed);
        let old = i
            .filter(|_| matches!(kind, Change::Reworded | Change::Redefined))
            .map(|i| (year(&a.last), old_wording(&a.texts[i])));
        senses.push(SenseChange { entry, number, old });
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    // Reserve the most useful lines for the recent quoted changes. Sort on the copy dates
    // (not pages), so a capture cannot change which lines make it into a four-line box.
    groups.sort_by_key(|((kind, entry, dates), _)| {
        (
            std::cmp::Reverse(*kind),
            std::cmp::Reverse(dates.lo.clone()),
            *entry,
        )
    });
    let mut out: Vec<_> = groups
        .into_iter()
        .map(|((kind, _, _), (dates, senses))| {
            let entry = senses[0].entry;
            Note(NoteKind::Meaning {
                kind,
                label: many.then(|| format!("{} {entry}", now.word)),
                senses,
                missing: missing_from(copies, &chain, &dates),
                dates,
            })
        })
        .collect();

    // Removal lines are not shown this release: don't spend a lookup on them.
    if !removals {
        return out;
    }

    if !steps.iter().any(|s| !s.gained && !s.lost.is_empty()) {
        return out;
    }
    // A pointer alone says nothing of what the entry means: no sense can be called gone from it.
    if now.texts.iter().all(|t| target(t).is_some()) {
        return out;
    }
    let mut redirected = Vec::new();
    for word in now.texts.iter().filter_map(|t| target(t)) {
        let resolved: Vec<_> = lookup(&word)
            .into_iter()
            .flat_map(|e| e.meanings)
            .filter(|m| target(&m.text).is_none())
            .map(|m| plain(&m.text))
            .filter(|p| !p.is_empty())
            .collect();
        if resolved.is_empty() {
            return out;
        }
        redirected.extend(resolved);
    }
    let head_words = plain(&now.word);
    let head: Vec<&str> = terms(&head_words).into_iter().collect();
    let now_terms: Vec<_> = now.core.iter().map(|p| senses_terms(p, &head)).collect();
    let current: Terms<'_> = now_terms.iter().flatten().copied().collect();
    let redirected: Terms<'_> = redirected
        .iter()
        .flat_map(|p| senses_terms(p, &head))
        .collect();
    let sibling_terms: HashSet<&str> = siblings
        .iter()
        .filter(|s| s.last.is_empty() || s.last > chain[0].last)
        .flat_map(|s| s.core.iter().flat_map(|p| terms(p)))
        .collect();
    let mut told = HashSet::new();
    for (k, step) in steps
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, step)| !step.gained)
    {
        let (a, b) = (&chain[k], &chain[k + 1]);
        if a.last == b.first {
            continue;
        }
        // A gloss that went while a sibling was rewritten beyond recognition (or the entry was
        // folded into one rewritten gloss) may live on in it: say nothing of absences there.
        let counterpart =
            |j: usize| matches!(step.from[j], Some((_, Match::Exact | Match::Similar)));
        if b.plain
            .iter()
            .enumerate()
            .any(|(j, q)| !q.is_empty() && !counterpart(j))
            || (b.texts.len() == 1 && !a.plain.contains(&b.plain[0]))
        {
            continue;
        }
        for &i in &step.lost {
            let p = &a.plain[i];
            let ts = senses_terms(&a.core[i], &head);
            let shares = |other: &Terms<'_>| ts.iter().any(|t| other.contains(t));
            if p.is_empty()
                || ts.is_empty()
                // “Bu boydan olan kimse”: it leans on the gloss before it, which is still there.
                || p.starts_with("bu ")
                // A short gloss against a lone “X'in yaptığı iş” survivor is that sense folded in.
                || (terms(p).len() <= 5 && now.plain.iter().all(|q| generic(q)))
                // It may have moved to a homograph spelled in another case (manav, Manav).
                || ts.iter().filter(|t| sibling_terms.contains(*t)).count() >= 2
                || target(&a.texts[i]).is_some()
                || ["karşıtı", "eş anlamlısı"].contains(&p.as_str())
                || a.texts[i].ends_with('…')
                // Most of its words are still there.
                || ts.iter().filter(|t| current.contains(*t)).count() * 5 >= ts.len() * 3
                // What it said may live on in a pointer's target.
                || shares(&redirected)
                // A sense that appeared when or after it went may be its return.
                || births.iter().any(|&(born, j0)| born >= k && shares(&now_terms[j0]))
                // A current gloss that reads like it and shares a word with it can carry the whole
                // sense: “Bir evin en geniş bölümü” vs. the guest room gloss under salon.
                || now.plain.iter().zip(&now_terms).any(|(q, t)| shares(t) && dice(p, q) >= 0.3)
                || chain[k + 1..]
                    .iter()
                    .chain(
                        siblings
                            .iter()
                            .filter(|s| s.last.is_empty() || s.last > a.last),
                    )
                    .any(|v| matches(a, i, v))
                || !told.insert(p)
            {
                continue;
            }
            out.push(Note(NoteKind::Removed {
                text: old_wording(&a.texts[i]),
                edition: year(&a.last),
                dates: bounds(a, Some(i), b, None, pages),
            }));
        }
    }
    out
}

/// Merge a later sense's bounds into its group's. The lower bound only moves earlier. An empty
/// upper bound is open (no later dated observation): it stays open, and it opens a dated one.
pub(super) fn widen(dates: &mut Bracket, narrowed: &Bracket) {
    if narrowed.lo < dates.lo {
        dates.lo = narrowed.lo.clone();
    }
    if !dates.hi.is_empty() && (narrowed.hi.is_empty() || narrowed.hi > dates.hi) {
        dates.hi = narrowed.hi.clone();
    }
}
