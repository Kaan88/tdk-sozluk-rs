//! The line check: every word of a text against the headword index. A word is in TDK as typed
//! or by its stem, differs from the written form, is one of two TDK words whose meaning decides
//! (hala / hâlâ, yeraltı / yer altı), a name, or not found.

use crate::dict::Index;
use crate::turkish::{capitalize, is_capitalized, is_word_char, lower};

/// Written together by mistake, with the TDK form (Yazım Kılavuzu; these are phrases, not
/// headwords, so the index alone cannot say). The same list as the subtitle skill's `sfx.py`.
const JOINED: &[(&str, &str)] = &[
    ("hiçbirşey", "hiçbir şey"),
    ("herşey", "her şey"),
    ("birşey", "bir şey"),
    ("şuan", "şu an"),
    ("birsürü", "bir sürü"),
    ("değilmi", "değil mi"),
    ("herkez", "herkes"),
    ("yanlız", "yalnız"),
    ("tabiki", "tabii ki"),
];

const COLLOQUIAL_LOCATIVES: &[(&str, &str)] =
    &[("burda", "burada"), ("şurda", "şurada"), ("orda", "orada")];

/// Both spellings are TDK headwords, and the plain one is often typed for the other. Only these
/// are flagged: the generic rule would flag `ama` (âmâ), `dahi`, `tabii`, `metin` on every line.
const MEANING_PAIRS: &[&str] = &[
    "hala", "kar", "karlı", "hal", "alem", "adet", "aşık", "dahil", "hakim", "bekar", "yar",
    "fani", "varis", "milli",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// In TDK, as typed or by this stem.
    Ok(Option<String>),
    /// The written form, from TDK or a spelling rule.
    Spelling { fix: String, why: &'static str },
    /// Both are TDK words; the meaning decides.
    Pair { other: String },
    /// Capitalised and not in TDK: taken as a name.
    Name,
    /// Neither the word nor a stem of it is a headword.
    Unknown,
}

#[derive(Clone, Debug)]
pub struct Token {
    /// Byte range in the text.
    pub start: usize,
    pub end: usize,
    pub word: String,
    pub kind: Kind,
}

/// Matches the case of `like` on `w`: all capitals, or a capital first letter.
fn cased(w: &str, like: &str) -> String {
    if crate::turkish::is_all_caps(like) {
        crate::turkish::upper(w)
    } else if is_capitalized(like) {
        capitalize(w)
    } else {
        w.to_string()
    }
}

fn pick_variant<'a>(vs: &[&'a str], typed_has_space: bool) -> Option<&'a str> {
    vs.iter()
        .find(|v| v.contains(' ') == typed_has_space)
        .or_else(|| vs.first())
        .copied()
}

/// What one word is.
pub fn classify(ix: &Index, word: &str, ignore: &[String]) -> Kind {
    let l = lower(word);
    if ignore.iter().any(|i| lower(i) == l) {
        return Kind::Name;
    }
    // The question particle and its persons (mı, misin, muyuz, müydü…) is written apart and is
    // not a headword.
    if is_question_particle(&l) {
        return Kind::Ok(None);
    }
    for (bad, good) in JOINED {
        if let Some(rest) = l.strip_prefix(bad) {
            // değil-miş is the evidential, not a joined question particle.
            if *bad == "değilmi" && rest.starts_with('ş') {
                continue;
            }
            return Kind::Spelling {
                fix: cased(&format!("{good}{rest}"), word),
                why: "written apart",
            };
        }
    }
    if ix.contains(&l) {
        if MEANING_PAIRS.contains(&l.as_str())
            && let Some(o) = ix.variants(&l).first()
        {
            return Kind::Pair {
                other: cased(o, word),
            };
        }
        // Joined and apart both exist (yeraltı / yer altı).
        if let Some(o) = ix.variants(&l).into_iter().find(|v| v.contains(' ')) {
            return Kind::Pair {
                other: cased(o, word),
            };
        }
        return Kind::Ok(None);
    }
    let vs = ix.variants(&l);
    if let Some(v) = pick_variant(&vs, false) {
        return Kind::Spelling {
            fix: cased(v, word),
            why: "TDK spelling",
        };
    }
    // A bare imperative is valid, but must not hide an exact headword's pair or spelling fix.
    if ix.is_stem(&l) {
        return Kind::Ok(None);
    }
    // A capitalised "Orda" is more often the name (Altın Orda) than a sentence starting "orada".
    let name_like =
        is_capitalized(word) && !crate::turkish::is_all_caps(word) && l.starts_with("orda");
    if let Some(fix) = colloquial(ix, &l).filter(|_| !name_like) {
        return Kind::Spelling {
            fix: cased(&fix, word),
            why: "colloquial",
        };
    }
    // The longest stem that is a headword, a verb stem, or a misspelt headword.
    let chars: Vec<(usize, char)> = l.char_indices().collect();
    for n in (2..chars.len()).rev() {
        let cut = chars[n].0;
        let (stem, rest) = l.split_at(cut);
        if !suffix_like(rest) || !stem.chars().any(is_vowel) {
            continue;
        }
        // Consonant softening before a vowel: kâğıd-ı is kâğıt, kitab-ı is kitap.
        let hard = rest.starts_with(is_vowel).then(|| unsoften(stem)).flatten();
        let stems = || std::iter::once(stem).chain(hard.as_deref());
        let found = stems().find(|s| ix.contains(s) || ix.is_stem(s));
        if let Some(found) = found {
            if MEANING_PAIRS.contains(&found)
                && let Some(o) = ix.variants(found).first()
            {
                return Kind::Pair {
                    other: cased(&format!("{}{}", soften_like(o, stem, found), rest), word),
                };
            }
            if let Some(o) = ix.variants(found).into_iter().find(|v| v.contains(' ')) {
                return Kind::Pair {
                    other: cased(&format!("{}{}", soften_like(o, stem, found), rest), word),
                };
            }
            return Kind::Ok(Some(found.to_string()));
        }
        if n >= 4 {
            // Try both spellings at this length before a shorter, accidental stem can win.
            for base in stems() {
                let vs = ix.variants(base);
                if let Some(v) = pick_variant(&vs, false).filter(|v| !v.contains(' ')) {
                    return Kind::Spelling {
                        fix: cased(&format!("{}{}", soften_like(v, stem, base), rest), word),
                        why: "TDK spelling of the stem",
                    };
                }
            }
        }
    }
    if is_capitalized(word) {
        Kind::Name
    } else {
        Kind::Unknown
    }
}

fn colloquial(ix: &Index, word: &str) -> Option<String> {
    // These are whole forms or known continuations, not arbitrary prefix replacements.
    const TAILS: &[&str] = &[
        "",
        "n",
        "ki",
        "kiler",
        "kinin",
        "kini",
        "kine",
        "kinde",
        "kinden",
        "kilerin",
        "kileri",
        "kilere",
        "kilerde",
        "kilerden",
        "yım",
        "sın",
        "yız",
        "sınız",
        "lar",
        "ydı",
        "ydım",
        "ydın",
        "ydık",
        "ydınız",
        "ydılar",
        "ymış",
        "ymışım",
        "ymışsın",
        "ymışız",
        "ymışsınız",
        "ymışlar",
        "ysa",
        "ysam",
        "ysan",
        "ysak",
        "ysanız",
        "ysalar",
        "dır",
        "yken",
    ];
    for (bad, good) in COLLOQUIAL_LOCATIVES {
        if let Some(tail) = word.strip_prefix(bad)
            && TAILS.contains(&tail)
        {
            return Some(format!("{good}{tail}"));
        }
    }
    if let Some(tail) = word.strip_prefix("napıyo") {
        // This contraction also drops "ne " and, in "napıyon", shortens the 2nd person.
        if let Some(person @ ("" | "um" | "sun" | "uz" | "sunuz" | "lar")) = tail.strip_prefix('r')
        {
            return Some(format!("ne yapıyor{person}"));
        }
        if tail == "n" {
            return Some("ne yapıyorsun".into());
        }
        if let Some(person) = progressive_person(tail) {
            return Some(format!("ne yapıyor{person}"));
        }
    }
    colloquial_progressive(ix, word).or_else(|| colloquial_future(ix, word))
}

fn progressive_person(tail: &str) -> Option<&'static str> {
    Some(match tail {
        "" => "",
        "m" => "um",
        "n" => "sun",
        "sun" => "sun",
        "z" => "uz",
        "sunuz" => "sunuz",
        "lar" => "lar",
        "du" => "du",
        "dum" => "dum",
        "dun" => "dun",
        "duk" => "duk",
        "dunuz" => "dunuz",
        "dular" => "dular",
        "muş" => "muş",
        "sa" => "sa",
        "ken" => "ken",
        _ => return None,
    })
}

fn is_vowel(c: char) -> bool {
    "aeıioöuüâîû".contains(c)
}

fn last_vowel(stem: &str) -> Option<char> {
    stem.chars().rev().find(|&c| is_vowel(c))
}

fn high_vowel(vowel: char) -> char {
    match vowel {
        'e' | 'i' | 'î' => 'i',
        'o' | 'u' | 'û' => 'u',
        'ö' | 'ü' => 'ü',
        _ => 'ı',
    }
}

fn colloquial_progressive(ix: &Index, word: &str) -> Option<String> {
    let (base, tail) = word.rsplit_once("yo")?;
    let person = progressive_person(tail)?;
    let vowel = base.chars().last().filter(|c| "ıiuü".contains(*c))?;
    let root = base.strip_suffix(vowel)?;
    let regular = last_vowel(root).is_some_and(|v| high_vowel(v) == vowel)
        && !root.ends_with(is_vowel)
        && (ix.is_stem(root)
            // A final a/e narrows: başla → başlıyor, bekle → bekliyor, oyna → oynuyor.
            || ix.is_stem(&format!("{root}a"))
            || ix.is_stem(&format!("{root}e")));
    let irregular = match root {
        "d" => ix.is_stem("de"),
        "y" => ix.is_stem("ye"),
        "gid" => ix.is_stem("git"),
        "ed" => ix.is_stem("et"),
        _ => false,
    } && vowel == 'i';
    (regular || irregular || ix.is_stem(base)).then(|| format!("{base}yor{person}"))
}

fn colloquial_future(ix: &Index, word: &str) -> Option<String> {
    let (base, tail) = word.rsplit_once('c')?;
    let vowel = base.chars().last().filter(|c| "ıiuü".contains(*c))?;
    let typed_root = base.strip_suffix(vowel)?;
    // gid-ecek and ed-ecek are written with the softened stem of git and et.
    let (root, stem_ok) = match typed_root {
        "gid" => ("gid", ix.is_stem("git")),
        "ed" => ("ed", ix.is_stem("et")),
        r => (r, ix.is_stem(r)),
    };
    let last = last_vowel(root)?;
    // When the base with its vowel is a verb too (taşı/taş, eri/er, kazı/kaz), the typed word
    // does not say which verb is meant.
    if vowel != high_vowel(last) || root.ends_with(is_vowel) || !stem_ok || ix.is_stem(base) {
        return None;
    }
    // A colloquial high vowel before -cak/-cek is written with a/e. First person takes ğ.
    let (low, high) = if "eiîöü".contains(last) {
        ('e', 'i')
    } else {
        ('a', 'ı')
    };
    let tail = tail.strip_prefix(low)?;
    let person = match (tail, low) {
        ("m", _) => format!("ğ{high}m"),
        ("z", _) => format!("ğ{high}z"),
        ("ğım", 'a') | ("ğim", 'e') => format!("ğ{high}m"),
        ("ğız", 'a') | ("ğiz", 'e') => format!("ğ{high}z"),
        (p @ ("k" | "ksın" | "ksınız" | "klar"), 'a')
        | (p @ ("k" | "ksin" | "ksiniz" | "kler"), 'e') => p.to_string(),
        _ => return None,
    };
    Some(format!("{root}{low}c{low}{person}"))
}

fn is_question_particle(l: &str) -> bool {
    let mut cs = l.chars();
    if cs.next() != Some('m') {
        return false;
    }
    let Some(v) = cs.next() else { return false };
    if !"ıiuü".contains(v) {
        return false;
    }
    let rest: String = cs.collect();
    const ENDS: &[&str] = &[
        "", "yım", "yim", "yum", "yüm", "sın", "sin", "sun", "sün", "yız", "yiz", "yuz", "yüz",
        "sınız", "siniz", "sunuz", "sünüz", "ydı", "ydi", "ydu", "ydü", "ymış", "ymiş", "ymuş",
        "ymüş", "dır", "dir", "dur", "dür", "ydım", "ydim", "ydum", "ydüm", "ydın", "ydin", "ydun",
        "ydün", "ydık", "ydik", "yduk", "ydük", "ydınız", "ydiniz", "ydunuz", "ydünüz", "ydılar",
        "ydiler", "ydular", "ydüler",
    ];
    ENDS.contains(&rest.as_str())
}

/// Whether `rest` can be Turkish suffixes: no suffix starts with two consonants.
fn suffix_like(rest: &str) -> bool {
    let mut cs = rest.chars();
    match (cs.next(), cs.next()) {
        // n and y are buffer consonants: yeraltı-nda, yeraltı-yla.
        (Some(a), Some(b)) => {
            is_vowel(a)
                || is_vowel(b)
                || (a == 'n' && matches!(b, 'd' | 'c'))
                || (a == 'y' && b == 'l')
        }
        _ => true,
    }
}

/// The stem with its last consonant hardened (d → t, b → p, c → ç, ğ → k), if it ends so.
fn unsoften(stem: &str) -> Option<String> {
    let last = stem.chars().last()?;
    let hard = match last {
        'd' => 't',
        'b' => 'p',
        'c' => 'ç',
        'ğ' => 'k',
        _ => return None,
    };
    Some(format!("{}{}", &stem[..stem.len() - last.len_utf8()], hard))
}

/// `other` with the same softening the typed stem had (if `stem` is the softened `found`).
fn soften_like(other: &str, stem: &str, found: &str) -> String {
    if stem == found {
        return other.to_string();
    }
    let (Some(soft), Some(hard)) = (stem.chars().last(), found.chars().last()) else {
        return other.to_string();
    };
    match other.strip_suffix(hard) {
        Some(head) => format!("{head}{soft}"),
        None => other.to_string(),
    }
}

/// Every word of `text`. A suffix after an apostrophe (Kaan'ın) is not looked up.
pub fn check(ix: &Index, text: &str, ignore: &[String]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if !is_word_char(c) {
            continue;
        }
        let mut end = i + c.len_utf8();
        while let Some(&(j, d)) = it.peek() {
            if is_word_char(d) {
                end = j + d.len_utf8();
                it.next();
            } else {
                break;
            }
        }
        let word = &text[i..end];
        let kind = classify(ix, word, ignore);
        out.push(Token {
            start: i,
            end,
            word: word.to_string(),
            kind,
        });
        // Skip a suffix after an apostrophe.
        if let Some(&(_, '\'' | '’')) = it.peek() {
            it.next();
            while let Some(&(_, d)) = it.peek() {
                if is_word_char(d) {
                    it.next();
                } else {
                    break;
                }
            }
        }
    }
    out
}

/// The text with every spelling fix applied (pairs are left for a person).
pub fn fixed(text: &str, tokens: &[Token]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut at = 0;
    for t in tokens {
        if let Kind::Spelling { fix, .. } = &t.kind {
            out.push_str(&text[at..t.start]);
            out.push_str(fix);
            at = t.end;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// Replaces one token with `with` (a pair decided by the user).
pub fn replace(text: &str, t: &Token, with: &str) -> String {
    format!("{}{}{}", &text[..t.start], with, &text[t.end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(String, Kind)> {
        let ix = Index::load();
        check(&ix, text, &[])
            .into_iter()
            .map(|t| (t.word, t.kind))
            .collect()
    }

    #[test]
    fn degilmis_is_not_degil_mi() {
        for w in ["değilmiş", "değilmişim", "Değilmiş", "değilmişsin"] {
            let k = kinds(w);
            assert!(matches!(k[0].1, Kind::Ok(_)), "{w}: {:?}", k[0].1);
        }
        for w in ["değilmi", "değilmiydi"] {
            assert!(matches!(kinds(w)[0].1, Kind::Spelling { .. }), "{w}");
        }
    }

    #[test]
    fn spelling_and_pairs() {
        let ix = Index::load();
        let text = "Herşey kağıt üzerinde rengarenk görünüyordu, ama Brennan hala yeraltında. Bekarlar mı?";
        let toks = check(&ix, text, &[]);
        let k = |w: &str| toks.iter().find(|t| t.word == w).unwrap().kind.clone();
        assert_eq!(
            k("Herşey"),
            Kind::Spelling {
                fix: "Her şey".into(),
                why: "written apart"
            }
        );
        assert_eq!(
            k("kağıt"),
            Kind::Spelling {
                fix: "kâğıt".into(),
                why: "TDK spelling"
            }
        );
        assert_eq!(
            k("rengarenk"),
            Kind::Spelling {
                fix: "rengârenk".into(),
                why: "TDK spelling"
            }
        );
        assert!(matches!(k("görünüyordu"), Kind::Ok(Some(_))));
        assert_eq!(k("ama"), Kind::Ok(None));
        assert_eq!(k("Brennan"), Kind::Name);
        assert_eq!(k("mı"), Kind::Ok(None));
        assert_eq!(classify(&ix, "misiniz", &[]), Kind::Ok(None));
        assert_eq!(
            k("hala"),
            Kind::Pair {
                other: "hâlâ".into()
            }
        );
        assert_eq!(
            k("yeraltında"),
            Kind::Pair {
                other: "yer altında".into()
            }
        );
        assert_eq!(
            k("Bekarlar"),
            Kind::Pair {
                other: "Bekârlar".into()
            }
        );
        assert_eq!(
            fixed(text, &toks),
            "Her şey kâğıt üzerinde rengârenk görünüyordu, ama Brennan hala yeraltında. Bekarlar mı?"
        );
    }

    #[test]
    fn a_word_in_capitals_is_fixed_in_capitals() {
        let ix = Index::load();
        let text = "HERŞEY KAĞIT ÜZERİNDE, Herşey kağıt";
        let toks = check(&ix, text, &[]);
        assert_eq!(fixed(text, &toks), "HER ŞEY KÂĞIT ÜZERİNDE, Her şey kâğıt");
        // A pair offers the other word in the case it was typed in.
        for (typed, other) in [("hala", "hâlâ"), ("Hala", "Hâlâ"), ("HALA", "HÂLÂ")] {
            assert_eq!(
                classify(&ix, typed, &[]),
                Kind::Pair {
                    other: other.into()
                },
                "{typed}"
            );
        }
    }

    #[test]
    fn apostrophe_suffix_skipped() {
        let ks = kinds("Kaan'ın kâğıdı");
        assert_eq!(ks.len(), 2);
        assert_eq!(ks[0].1, Kind::Name);
        assert_eq!(ks[1].1, Kind::Ok(Some("kâğıt".into())));
    }

    fn assert_spelling(ix: &Index, typed: &str, expected: &str, why: &'static str) {
        assert_eq!(
            classify(ix, typed, &[]),
            Kind::Spelling {
                fix: expected.into(),
                why
            },
            "{typed}"
        );
    }

    #[test]
    fn spelling_of_softened_stem_beats_shorter_match() {
        let ix = Index::load();
        // "kağ" can be hardened to the (unrelated) stem of "kakmak".
        assert!(ix.is_stem("kak"));
        for (typed, expected) in [
            ("kağıdı", "kâğıdı"),
            ("kağıdın", "kâğıdın"),
            ("kağıda", "kâğıda"),
            ("KAĞIDI", "KÂĞIDI"),
            ("kağıtlar", "kâğıtlar"),
        ] {
            assert_spelling(&ix, typed, expected, "TDK spelling of the stem");
        }
        assert_spelling(&ix, "kağıt", "kâğıt", "TDK spelling");
        for (typed, stem) in [
            ("kâğıdı", "kâğıt"),
            ("kâğıda", "kâğıt"),
            ("kitabı", "kitap"),
        ] {
            assert_eq!(
                classify(&ix, typed, &[]),
                Kind::Ok(Some(stem.into())),
                "{typed}"
            );
        }
    }

    #[test]
    fn colloquial_locatives_and_ne_yapiyorsun() {
        let ix = Index::load();
        for (typed, expected) in [
            ("burda", "burada"),
            ("şurda", "şurada"),
            ("orda", "orada"),
            ("burdaki", "buradaki"),
            ("ordan", "oradan"),
            ("burdan", "buradan"),
            ("Şurdaydı", "Şuradaydı"),
            ("napıyorsun", "ne yapıyorsun"),
            ("napıyosun", "ne yapıyorsun"),
            ("napıyon", "ne yapıyorsun"),
            ("Napıyorum", "Ne yapıyorum"),
            ("napıyosunuz", "ne yapıyorsunuz"),
        ] {
            assert_spelling(&ix, typed, expected, "colloquial");
        }
        for word in ["burdaz", "ordakiş", "napıyonca"] {
            assert_eq!(colloquial(&ix, word), None, "{word}");
        }
        let text = "hala burda mısın";
        let tokens = check(&ix, text, &[]);
        assert_eq!(
            tokens[0].kind,
            Kind::Pair {
                other: "hâlâ".into()
            }
        );
        assert_eq!(tokens[2].kind, Kind::Ok(None));
        assert_eq!(fixed(text, &tokens), "hala burada mısın");
    }

    #[test]
    fn colloquial_progressive_keeps_the_verb_and_person() {
        let ix = Index::load();
        for (typed, expected) in [
            ("yapıyosun", "yapıyorsun"),
            ("geliyosun", "geliyorsun"),
            ("biliyosunuz", "biliyorsunuz"),
            ("gidiyom", "gidiyorum"),
            ("yapıyo", "yapıyor"),
            ("koşuyoz", "koşuyoruz"),
            ("gülüyolar", "gülüyorlar"),
            ("başlıyo", "başlıyor"),
            ("bekliyo", "bekliyor"),
            ("oynuyo", "oynuyor"),
            ("özlüyo", "özlüyor"),
            ("okuyo", "okuyor"),
            ("diyo", "diyor"),
            ("yiyo", "yiyor"),
        ] {
            assert_spelling(&ix, typed, expected, "colloquial");
        }
        let text = "Neler yapıyosun bakalım";
        assert_eq!(
            fixed(text, &check(&ix, text, &[])),
            "Neler yapıyorsun bakalım"
        );
    }

    #[test]
    fn colloquial_future_restores_harmony_and_person() {
        let ix = Index::load();
        for (typed, expected) in [
            ("yapıcaksın", "yapacaksın"),
            ("gelicem", "geleceğim"),
            ("yapıcam", "yapacağım"),
            ("gelicez", "geleceğiz"),
            ("koşucam", "koşacağım"),
            ("gülüceksiniz", "güleceksiniz"),
            ("gidicem", "gideceğim"),
            ("edicez", "edeceğiz"),
            ("yapıcağım", "yapacağım"),
            ("geliceğim", "geleceğim"),
        ] {
            assert_spelling(&ix, typed, expected, "colloquial");
        }
        // Two verbs that differ only by the vowel: taşımak / taşmak, erimek / ermek.
        for word in ["taşıcam", "ericek", "kazıcam"] {
            assert_eq!(colloquial(&ix, word), None, "{word}");
        }
    }

    #[test]
    fn more_colloquial_endings_and_the_name_orda() {
        let ix = Index::load();
        for (typed, expected) in [
            ("yapıyodum", "yapıyordum"),
            ("geliyodu", "geliyordu"),
            ("yapıyomuş", "yapıyormuş"),
            ("geliyosa", "geliyorsa"),
            ("yapıyoken", "yapıyorken"),
            ("yapıyon", "yapıyorsun"),
            ("burdayken", "buradayken"),
            ("Burda", "Burada"),
            ("ORDA", "ORADA"),
        ] {
            assert_spelling(&ix, typed, expected, "colloquial");
        }
        assert_eq!(classify(&ix, "Orda", &[]), Kind::Name);
        let text = "Altın Orda'ya";
        assert_eq!(fixed(text, &check(&ix, text, &[])), text);
        for word in ["televizyon", "kamyon", "misyon", "aksiyon"] {
            assert_eq!(colloquial(&ix, word), None, "{word}");
        }
    }

    #[test]
    fn written_forms_and_nonverbs_are_not_colloquial() {
        let ix = Index::load();
        for word in [
            "radyo",
            "stüdyo",
            "radyocu",
            "stüdyoya",
            "buradaki",
            "oradan",
            "boya",
            "yapım",
            "yapıyorsun",
            "biliyorsunuz",
            "başlıyor",
            "gideceğim",
            "yapacaksın",
            "geleceğiz",
        ] {
            assert_eq!(colloquial(&ix, word), None, "{word}");
            assert!(matches!(classify(&ix, word, &[]), Kind::Ok(_)), "{word}");
        }
        // Known suffix shape is insufficient when the base is not a verb or fails harmony.
        for word in [
            "radyosun",
            "stüdyom",
            "kitapıyo",
            "kitapıcam",
            "gelıyo",
            "gelıcam",
            "geliyoş",
            "yapıcan", // Could be yapacaksın or yapacağın.
        ] {
            assert_eq!(colloquial(&ix, word), None, "{word}");
        }
    }

    #[test]
    fn bare_verbs_are_valid_imperatives() {
        let ix = Index::load();
        assert!(ix.is_stem("sök") && !ix.contains("sök"));
        let tokens = check(&ix, "Şunu sök.", &[]);
        assert_eq!(tokens.len(), 2);
        assert!(matches!(tokens[0].kind, Kind::Ok(_)));
        assert_eq!(tokens[1].kind, Kind::Ok(None));
        for word in ["sök", "Sök", "SÖK", "yürü", "git", "gel"] {
            assert_eq!(classify(&ix, word, &[]), Kind::Ok(None), "{word}");
        }
        assert!(ix.is_stem("kar")); // Also the imperative of karmak.
        assert_eq!(
            classify(&ix, "kar", &[]),
            Kind::Pair {
                other: "kâr".into()
            }
        );
    }

    #[test]
    fn edited_and_deleted_names_get_checked_again() {
        use crate::prefs::Prefs;

        let ix = Index::load();
        let mut prefs = Prefs::default();
        let name = "Zorblin";
        assert_eq!(classify(&ix, "zorblin", &prefs.ignore), Kind::Unknown);
        assert_eq!(prefs.set_ignored_name(None, name), Ok(true));
        assert_eq!(classify(&ix, "zorblin", &prefs.ignore), Kind::Name);
        assert_eq!(prefs.set_ignored_name(Some(name), "Kağıt"), Ok(true));
        assert_eq!(classify(&ix, "zorblin", &prefs.ignore), Kind::Unknown);
        assert_eq!(classify(&ix, "KAĞIT", &prefs.ignore), Kind::Name);
        assert!(prefs.remove_ignored_name("kağıt"));
        assert_spelling(&ix, "KAĞIT", "KÂĞIT", "TDK spelling");
    }
}
