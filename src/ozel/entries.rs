//! Converts the endpoint shapes to text, metadata and table rows without executing HTML.

use std::collections::BTreeMap;

use serde_json::Value;

use super::Dict;
use crate::lang::tl;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    Proverb,
    Idiom,
    Male,
    Female,
    Both,
    #[default]
    Other,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Self::Proverb => tl("Atasözü", "Proverb"),
            Self::Idiom => tl("Deyim", "Idiom"),
            Self::Male => tl("Erkek", "Male"),
            Self::Female => tl("Kız", "Female"),
            Self::Both => tl("Erkek ve kız", "Male and female"),
            Self::Other => "",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    pub label: String,
    pub text: String,
    pub quote: bool,
}

#[derive(Debug, Default)]
pub struct Entry {
    pub head: String,
    pub group: Group,
    pub lines: Vec<Line>,
    pub table: Vec<Line>,
    pub audio: String,
}

impl Entry {
    fn line(&mut self, label: &str, text: String) {
        if !text.is_empty() {
            self.lines.push(Line {
                label: label.into(),
                text,
                quote: false,
            });
        }
    }

    fn quote(&mut self, text: String) {
        if !text.is_empty() {
            self.lines.push(Line {
                label: String::new(),
                text,
                quote: true,
            });
        }
    }

    fn fields(&mut self, v: &Value, fields: &[(&str, &str)]) {
        for (key, label) in fields {
            self.line(label, text(v, key));
        }
    }
}

fn gender(v: &Value) -> Group {
    match v
        .get("cins")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
    {
        Some(1) => Group::Male,
        Some(2) => Group::Female,
        Some(3) => Group::Both,
        _ => Group::Other,
    }
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|k| text(v, k))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

pub fn render(d: Dict, v: &Value) -> Entry {
    let head_keys: &[&str] = match d {
        Dict::Ads => &["sozum"],
        Dict::Bilim => &["sozcuk"],
        Dict::Ds => &["madde"],
        Dict::Etms => &["maddeGoster", "madde"],
        Dict::Yeni => &["madde_basi"],
        Dict::Ts => &["kelime"],
        Dict::Lehceler => &["asil"],
        Dict::Kisi => &["ad"],
        Dict::Koken | Dict::Osmanlica => &[
            "madde",
            "madde_basi",
            "kelime",
            "sozcuk",
            "baslik",
            "osmanlica",
            "ad",
        ],
    };
    let mut e = Entry {
        head: first(v, head_keys),
        audio: text(v, "seskod"),
        ..Entry::default()
    };
    match d {
        Dict::Ads => {
            e.group = match crate::turkish::lower(&text(v, "turu2")).as_str() {
                "atasözü" => Group::Proverb,
                "deyim" => Group::Idiom,
                _ => Group::Other,
            };
            sayings(
                &mut e,
                v.get("anlami").and_then(Value::as_str).unwrap_or_default(),
            );
        }
        Dict::Bilim => {
            if let Some(meaning) = v.get("anlam").and_then(Value::as_str) {
                // The source aligns numbered sub-senses with runs of spaces.
                e.line("", plain(&meaning.replace("    ", "\n")));
            }
            e.fields(
                v,
                &[
                    ("sozluk_ad", tl("Sözlük", "Dictionary")),
                    ("kist", tl("Kısaltma", "Abbreviation")),
                    ("fransiz", tl("Fransızca", "French")),
                    ("alman", tl("Almanca", "German")),
                    ("ingiliz", tl("İngilizce", "English")),
                    ("latin", tl("Latince", "Latin")),
                    ("bkz", tl("Bakınız", "See also")),
                    ("yaytar", tl("Yayın yılı", "Publication year")),
                ],
            );
        }
        Dict::Ds => {
            e.fields(v, &[("anlam", "")]);
            let place = text(v, "sehir");
            e.line(
                tl("Yer", "Place"),
                place.trim_start_matches('-').trim_start().into(),
            );
            e.fields(
                v,
                &[
                    ("eser_ad", tl("Eser", "Work")),
                    ("yazar_ad", tl("Yazar", "Author")),
                    ("yayin_tarihi", tl("Yayın yılı", "Publication year")),
                ],
            );
        }
        Dict::Yeni => e.fields(
            v,
            &[
                ("anlam", ""),
                ("ornek", tl("Örnek", "Example")),
                ("derleme_yeri", tl("Derleme yeri", "Collection place")),
                ("kaynak", tl("Kaynak", "Source")),
            ],
        ),
        Dict::Ts => {
            for citation in list(v, "tarama") {
                let word = text(citation, "kelime");
                e.line(
                    if word != e.head { &word } else { "" },
                    text(citation, "anlam"),
                );
                e.fields(
                    citation,
                    &[
                        ("cilt", tl("Cilt", "Volume")),
                        ("resim", tl("Görsel no", "Image reference")),
                    ],
                );
            }
        }
        Dict::Etms => {
            for n in 1..=8 {
                e.line("", text(v, &format!("anlam{n}")));
            }
            e.fields(v, &[("aciklama", ""), ("kaynak", tl("Kaynak", "Source"))]);
        }
        Dict::Lehceler => {
            e.table = forms(v);
            let turkce = text(v, "turkce");
            if !turkce.is_empty() {
                e.table.insert(
                    0,
                    Line {
                        label: tl("Türkçe", "Turkish").into(),
                        text: turkce,
                        quote: false,
                    },
                );
            }
        }
        Dict::Kisi => {
            e.group = gender(v);
            e.fields(v, &[("soyleyis", tl("Söyleyiş", "Pronunciation"))]);
            for meaning in list(v, "anlamlar") {
                let mut origin = text(meaning, "koken");
                if origin == "T." {
                    origin = tl("Türkçe", "Turkish").into();
                }
                let mut bits = [origin, gender(meaning).name().into()];
                if gender(meaning) == e.group {
                    bits[1].clear();
                }
                e.line(
                    bits.join(" · ").trim_matches([' ', '·']),
                    name_senses(&text(meaning, "anlam")),
                );
            }
        }
        Dict::Koken | Dict::Osmanlica => {
            e.fields(
                v,
                &[
                    ("anlam", ""),
                    ("anlami", ""),
                    ("tanim", ""),
                    ("aciklama", ""),
                    ("metin", ""),
                    ("turkce", tl("Türkçe", "Turkish")),
                    ("koken", tl("Köken", "Origin")),
                    ("lisan", tl("Dil", "Language")),
                    ("okunus", tl("Okunuş", "Reading")),
                    ("telaffuz", tl("Söyleyiş", "Pronunciation")),
                    ("ornek", tl("Örnek", "Example")),
                    ("kaynak", tl("Kaynak", "Source")),
                ],
            );
            // Unknown trial fields: only show textual values, not IDs or arbitrary nested JSON.
            if e.lines.is_empty()
                && let Some(fields) = v.as_object()
            {
                for (key, val) in fields {
                    if let Some(s) = val.as_str()
                        && !matches!(key.as_str(), "id" | "seskod")
                        && !head_keys.contains(&key.as_str())
                    {
                        e.line("", plain(s));
                    }
                }
            }
        }
    }
    e
}

fn forms(v: &Value) -> Vec<Line> {
    let mut langs = BTreeMap::<&str, [String; 4]>::new();
    for k in v.as_object().into_iter().flat_map(|o| o.keys()) {
        if let Some((lang, n)) = k.split_at_checked(k.len().saturating_sub(1))
            && let Ok(n @ 1..=4) = n.parse::<usize>()
            && !lang.is_empty()
        {
            let form = text(v, k);
            if !form.is_empty() {
                langs.entry(lang).or_default()[n - 1] = form;
            }
        }
    }
    langs
        .into_iter()
        .map(|(lang, values)| {
            let label = match lang {
                "azerice" => tl("Azerbaycanca", "Azerbaijani"),
                "baskurtca" => tl("Başkurtça", "Bashkir"),
                "kazakca" => tl("Kazakça", "Kazakh"),
                "kirgizca" => tl("Kırgızca", "Kyrgyz"),
                "ozbekce" => tl("Özbekçe", "Uzbek"),
                "tatarca" => tl("Tatarca", "Tatar"),
                "turkmence" => tl("Türkmence", "Turkmen"),
                "uygurca" => tl("Uygurca", "Uyghur"),
                "rusca" => tl("Rusça", "Russian"),
                other => other,
            };
            Line {
                label: label.into(),
                quote: false,
                text: values
                    .into_iter()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(", "),
            }
        })
        .collect()
}

/// ADS uses italic HTML both for short usage labels and for quotations after a colon.
fn sayings(e: &mut Entry, mut html: &str) {
    let mut label = "";
    if let Some(rest) = html.trim_start().strip_prefix("<i>")
        && let Some((tag, tail)) = rest.split_once("</i>")
        && tag.trim() == "huk."
    {
        label = tl("hukuk", "law");
        html = tail;
    }
    while let Some((definition, rest)) = html.split_once(":<i>") {
        let Some((example, after)) = rest.split_once("</i>") else {
            break;
        };
        e.line(label, plain(definition));
        label = "";
        let example = plain(example);
        let mut author = String::new();
        html = after;
        let quote = if let Some(quote) = example.strip_suffix('-') {
            (author, html) = ads_author(after);
            quote
        } else {
            &example
        };
        ads_quote(e, quote, &author);
    }
    // Historical ADS records also encode attributed examples as plain single-quoted text.
    while let Some((definition, rest)) = html.split_once(": '") {
        let Some((example, after)) = rest.split_once("' -") else {
            break;
        };
        e.line(label, plain(definition));
        label = "";
        let (author, tail) = ads_author(after);
        ads_quote(e, &plain(example), &author);
        html = tail;
    }
    e.line(label, plain(html));
}

fn ads_author(after: &str) -> (String, &str) {
    let end = after
        .char_indices()
        .find_map(|(i, c)| {
            (c.is_ascii_digit()
                && (i == 0 || after[..i].ends_with(char::is_whitespace))
                && after[i..]
                    .trim_start_matches(|c: char| c.is_ascii_digit())
                    .starts_with(") "))
            .then_some(i)
        })
        .unwrap_or(after.len());
    (plain(&after[..end]), &after[end..])
}

fn ads_quote(e: &mut Entry, quote: &str, author: &str) {
    let quote = quote.trim().trim_matches('\'');
    if !quote.is_empty() {
        e.quote(if author.is_empty() {
            format!("“{quote}”")
        } else {
            format!("“{quote}” — {author}")
        });
    }
}

fn name_senses(text: &str) -> String {
    let mut out = text.to_string();
    if !out.starts_with("1. ") && !out.starts_with("#1. ") {
        return out;
    }
    if out.starts_with('#') {
        out.remove(0);
    }
    for n in 2..=9 {
        let numbered = format!("{n}. ");
        let plain = format!(" {numbered}");
        let seed = format!(" #{numbered}");
        let Some((start, len)) = out
            .find(&seed)
            .map(|i| (i, 2))
            .or_else(|| out.find(&plain).map(|i| (i, 1)))
        else {
            break;
        };
        out.replace_range(start..start + len, "\n");
    }
    out
}

pub(super) fn text(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => plain(s),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn entity(s: &str) -> Option<char> {
    let number = |n, radix| char::from_u32(u32::from_str_radix(n, radix).ok()?);
    Some(match s {
        "nbsp" => ' ',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "rsquo" => '’',
        "lsquo" => '‘',
        "rdquo" => '”',
        "ldquo" => '“',
        _ => {
            let n = s.strip_prefix('#')?;
            return if let Some(h) = n.strip_prefix(['x', 'X']) {
                number(h, 16)
            } else {
                number(n, 10)
            };
        }
    })
}

/// Drop tags, retain paragraph breaks, decode common and numeric entities. Text never becomes
/// markup again; script/style blocks are discarded along with their contents.
fn plain(mut s: &str) -> String {
    let mut out = String::new();
    let mut skip = None;
    while !s.is_empty() {
        if let Some(after) = s.strip_prefix('<') {
            if let Some(comment) = after.strip_prefix("!--") {
                s = comment.split_once("-->").map_or("", |(_, tail)| tail);
                continue;
            }
            if after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
                && let Some((tag, tail)) = after.split_once('>')
            {
                let tag = tag
                    .split(|c: char| c.is_ascii_whitespace())
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('/')
                    .to_ascii_lowercase();
                match tag.as_str() {
                    "script" => skip = Some("script"),
                    "style" => skip = Some("style"),
                    "/script" if skip == Some("script") => skip = None,
                    "/style" if skip == Some("style") => skip = None,
                    "br" | "p" | "/p" | "/div" | "/li" | "/tr"
                        if skip.is_none() && !out.ends_with('\n') =>
                    {
                        out.push('\n')
                    }
                    _ => {}
                }
                s = tail;
                continue;
            }
        }
        if let Some(after) = s.strip_prefix('&')
            && let Some(end) = after.as_bytes().iter().take(16).position(|&b| b == b';')
            && let Some(c) = entity(&after[..end])
        {
            if skip.is_none() {
                out.push(c);
            }
            s = &after[end + 1..];
            continue;
        }
        let c = s.chars().next().unwrap();
        if skip.is_none() && (!c.is_control() || matches!(c, '\n' | '\t')) {
            out.push(c);
        }
        s = &s[c.len_utf8()..];
    }
    out.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn entities_do_not_truncate_the_rest_of_the_text() {
        let tail = "b and the rest of the sentence, including Türkçe.";
        for (entity, decoded) in [
            ("&amp;", "&"),
            ("&nbsp;", " "),
            ("&#231;", "ç"),
            ("&#x15F;", "ş"),
        ] {
            assert_eq!(
                plain(&format!("a{entity}{tail}")),
                format!("a{decoded}{tail}")
            );
        }
        assert_eq!(plain("a&amp;b123456789ş son"), "a&b123456789ş son");
        assert_eq!(plain("a&unknown; and the rest"), "a&unknown; and the rest");
    }
}
