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

fn target(s: &str) -> Option<String> {
    let s = s.trim_start();
    let t = s
        .strip_prefix('►')
        .or_else(|| s.strip_prefix("bk."))
        .or_else(|| s.strip_prefix("343 "))?
        .trim();
    let t = t
        .rsplit_once('(')
        .filter(|(_, n)| {
            n.ends_with(')')
                && n[..n.len() - 1]
                    .chars()
                    .all(|c| "IVX0123456789".contains(c))
        })
        .map_or(t, |(text, _)| text);
    let p = plain(t);
    (!p.is_empty()).then_some(p)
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
fn synonym_ref(a: &Version, i: usize, b: &Version, j: usize) -> bool {
    let points = |reference: &str, defined: &str| {
        target(reference).is_some_and(|t| {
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
    SynonymReference,
    Reference,
    Similar,
    Words,
    Slot,
}

struct Step {
    from: Vec<Option<(usize, Match)>>,
    lost: Vec<usize>,
    gained: bool,
}

fn align(a: &Version, b: &Version) -> Step {
    let mut from = vec![None; b.texts.len()];
    let mut used = vec![false; a.texts.len()];
    let ta: Vec<_> = a.plain.iter().map(|p| terms(p)).collect();
    let tb: Vec<_> = b.plain.iter().map(|p| terms(p)).collect();
    for how in [
        Match::Exact,
        Match::SynonymReference,
        Match::Similar,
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
                    Match::Exact if p == q => 1.0,
                    Match::SynonymReference if synonym_ref(a, i, b, j) => 1.0,
                    Match::Similar if alike(p, q) => dice(p, q).max(0.01),
                    Match::Reference if cross_ref(a, i, b, j) || reviewed(a, i, b, j) => 1.0,
                    Match::Words => {
                        let shared = ta[i].intersection(&tb[j]).count();
                        let small = ta[i].len().min(tb[j].len());
                        if shared > 0 && shared * 2 >= small {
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
    let mut lost: Vec<_> = (0..used.len()).filter(|&i| !used[i]).collect();
    let gained: Vec<_> = (0..from.len()).filter(|&j| from[j].is_none()).collect();
    if let ([i], [j]) = (&lost[..], &gained[..])
        && i == j
        && used.len() == from.len()
        && !a.plain[*i].is_empty()
        && !b.plain[*j].is_empty()
    {
        from[*j] = Some((*i, Match::Slot));
        lost.clear();
    }
    Step {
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

fn same_opening(p: &str, q: &str) -> bool {
    let mut p = p.split_whitespace();
    let mut q = q.split_whitespace();
    matches!((p.next(), q.next(), p.next(), q.next()), (Some(a), Some(b), Some(c), Some(d))
        if a == b && a.chars().count() >= 5 && c.chars().count() >= 4 && d.chars().count() >= 4
            && (c.starts_with(d) || d.starts_with(c)))
}

/// Collect the latest change on each current sense's lineage, then old senses with no successor.
pub(super) fn meaning_notes(
    entries: &[(usize, &Entry)],
    many: bool,
    mut chain: Vec<Version>,
    observed: &str,
    siblings: &[Version],
    pages: &[Sighting],
    lookup: &dyn Fn(&str) -> Vec<Entry>,
) -> Vec<Note> {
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
    for (j0, &(entry, number, _)) in meta.iter().enumerate() {
        if now.plain[j0].is_empty() {
            continue;
        }
        let (mut j, mut change) = (j0, None);
        let mut returned = false;
        let mut same_lead = target(&now.texts[j0]);
        let mut ancestors = 0;
        for (k, step) in steps.iter().enumerate().rev() {
            let (a, b) = (&chain[k], &chain[k + 1]);
            if a.last == b.first && !matches!(step.from[j], Some((_, Match::Exact))) {
                // Different answers stamped with the same edition/day are not successive
                // observations. In particular a seeded lookup can lack some of its homographs.
                break;
            }
            match step.from[j] {
                Some((i, how)) => {
                    ancestors += 1;
                    if same_lead.as_ref().is_some_and(|lead| {
                        a.plain[i] != *lead
                            && !a.texts[i]
                                .split_once(',')
                                .is_some_and(|(first, _)| plain(first) == *lead)
                    }) {
                        same_lead = None;
                    }
                    if change.is_some() && a.plain[i] == now.plain[j0] {
                        returned = true;
                    }
                    if how != Match::Exact && change.is_none() {
                        // A bare slot match protects against false additions/removals. It cannot
                        // establish that the same sense was rewritten rather than replaced.
                        let kind = if how == Match::Slot {
                            Change::Undecided
                        } else {
                            Change::Reworded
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
                    if change.is_none()
                        && !already_named
                        && !old_component
                        && !siblings
                            .iter()
                            .any(|s| !s.last.is_empty() && s.first <= a.last && matches(b, j, s))
                    {
                        // Even if all old senses have an assigned successor, a second gloss
                        // resembling an older one may be a split or a returning sense.
                        let older_match = chain[..=k].iter().any(|v| {
                            matches(b, j, v) || v.plain.iter().any(|p| same_opening(p, &b.plain[j]))
                        });
                        let one_then_and_now = a.texts.len() == 1 && now.texts.len() == 1;
                        let kind = if step.lost.is_empty() && !older_match && !one_then_and_now {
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
        let Some((kind, k, i, j)) =
            change.filter(|_| !returned && !(ancestors >= 3 && same_lead.is_some()))
        else {
            continue;
        };
        let (a, b) = (&chain[k], &chain[k + 1]);
        let narrowed = bounds(a, i, b, Some(j), pages);
        let baseline = Bracket {
            lo: a.last.clone(),
            hi: b.first.clone(),
        };
        let (dates, senses) = groups
            .entry((kind, entry, baseline))
            .or_insert_with(|| (narrowed.clone(), Vec::new()));
        if narrowed.lo < dates.lo {
            dates.lo = narrowed.lo;
        }
        if narrowed.hi > dates.hi || narrowed.hi.is_empty() {
            dates.hi = narrowed.hi;
        }
        let old = i
            .filter(|_| kind == Change::Reworded)
            .map(|i| (year(&a.first), old_wording(&a.texts[i])));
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
                dates,
            })
        })
        .collect();

    if !steps.iter().any(|s| !s.gained && !s.lost.is_empty()) {
        return out;
    }
    // A generic action gloss can still cover an old, narrower sense. An unresolved pointer
    // likewise cannot establish an absence. Err on the side of not reporting a removal.
    if now.plain.iter().any(|p| {
        [" işi", " olma durumu"].iter().any(|tail| {
            p.split_once(tail)
                .is_some_and(|(what, _)| what.split_whitespace().count() <= 2)
        })
    }) {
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
    let current: Terms<'_> = now.plain.iter().flat_map(|p| terms(p)).collect();
    let redirected: Terms<'_> = redirected.iter().flat_map(|p| terms(p)).collect();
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
        for &i in &step.lost {
            let p = &a.plain[i];
            let ts = terms(p);
            if p.is_empty()
                || ts.len() < 2
                || target(&a.texts[i]).is_some()
                || ["karşıtı", "eş anlamlısı"].contains(&p.as_str())
                // Overlap below the proposed 60% threshold can still carry the entire sense:
                // e.g. “Bir evin en geniş bölümü” vs. the modern guest room gloss under salon.
                || ts.iter().any(|t| current.contains(t) || redirected.contains(t))
                || a.texts[i].ends_with('…')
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
                edition: year(&a.first),
                dates: bounds(a, Some(i), b, None, pages),
            }));
        }
    }
    out
}
