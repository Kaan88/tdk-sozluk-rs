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
    /// The source dictionary of an entry from a dictionary that gathers several (Lehçe
    /// Sözlükleri, Tarihî Sözlükler), shown above the headword.
    pub source: String,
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
        Dict::Ds => &["madde_ekli", "madde"],
        Dict::Etms => &["maddeGoster", "madde"],
        Dict::Yeni => &["madde_basi"],
        Dict::Ts => &["kelime"],
        Dict::Lehceler => &["asil"],
        Dict::Kisi => &["ad"],
        Dict::Koken => &["word"],
        Dict::Osmanlica => &["transkripsiyon", "madde"],
        Dict::Bati => &["sozcuk"],
        Dict::Ls | Dict::Hts => &["madde", "kelime", "sozcuk"],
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
                    ("eskterim", tl("Eski terim", "Former term")),
                    ("diger", tl("Diğer", "Other")),
                    ("bkz", tl("Bakınız", "See also")),
                    ("yaytar", tl("Yayın yılı", "Publication year")),
                ],
            );
        }
        Dict::Ds => {
            e.fields(v, &[("anlam", "")]);
            e.line(tl("Yer", "Place"), places(text_raw(v, "sehir")));
            e.line(tl("Kaynak", "Source"), derleme_source(v));
        }
        Dict::Yeni => {
            e.fields(v, &[("anlam", "")]);
            let example = text(v, "ornek");
            if !example.is_empty() {
                e.quote(format!("“{example}”"));
            }
            e.fields(
                v,
                &[
                    ("derleme_yeri", tl("Derleme yeri", "Collection place")),
                    ("kaynak", tl("Kaynak", "Source")),
                ],
            );
        }
        Dict::Ts => {
            for citation in list(v, "tarama") {
                let word = text(citation, "kelime");
                e.line(
                    if word != e.head { &word } else { "" },
                    name_senses(&text(citation, "anlam")),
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
            let meanings: Vec<_> = (1..=8)
                .map(|n| text(v, &format!("anlam{n}")))
                .filter(|m| !m.is_empty())
                .collect();
            for (i, m) in meanings.iter().enumerate() {
                e.line(
                    "",
                    if meanings.len() > 1 {
                        format!("{}. {m}", i + 1)
                    } else {
                        m.clone()
                    },
                );
            }
            e.fields(v, &[("tur", tl("Kullanım", "Usage"))]);
            e.line("", plain(&space_before_italic(text_raw(v, "aciklama"))));
            e.fields(v, &[("kaynak", tl("Kaynak", "Source"))]);
            let see: Vec<_> = (1..=4)
                .map(|n| text(v, &format!("bk{n}")))
                .filter(|b| !b.is_empty())
                .collect();
            e.line(tl("Bakınız", "See also"), see.join(", "));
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
        Dict::Koken => {
            e.line("", name_senses(&text(v, "meaning")));
            e.fields(v, &[("structure", tl("Yapı", "Structure"))]);
            for p in paragraphs(text_raw(v, "etimology")) {
                let body = plain(p);
                if starts_italic(p) && [")", ").", ")…"].iter().any(|t| body.ends_with(t)) {
                    e.quote(body);
                } else {
                    e.line("", body);
                }
            }
            e.fields(v, &[("referances", tl("Kaynaklar", "Sources"))]);
        }
        Dict::Osmanlica => osmanlica(&mut e, v),
        Dict::Bati => {
            e.fields(v, &[("anlam", "")]);
            e.line(
                tl("Köken", "Origin"),
                joined(&[text(v, "kistdil"), text(v, "dilacik")], " "),
            );
        }
        Dict::Ls | Dict::Hts => gathered(&mut e, v),
    }
    e
}

/// Lehçe Sözlükleri and Tarihî Sözlükler answer with one record per source dictionary
/// (`sozluk_ad`, by `writer`, `year`); `column_order` names its fields beyond the meaning.
fn gathered(e: &mut Entry, v: &Value) {
    let by = joined(&[text(v, "writer"), text(v, "year")], ", ");
    e.source = match (text(v, "sozluk_ad"), by.is_empty()) {
        (name, true) => name,
        (name, false) if name.is_empty() => by,
        (name, false) => format!("{name} ({by})"),
    };
    e.fields(v, &[("anlam", "")]);
    let shown = ["madde", "anlam", "sozluk_id", "sozluk_ad", "writer", "year"];
    let order = column_order(v);
    for (i, key) in order.iter().enumerate() {
        // A name listed twice is shown once, and a headword key used for the headword not again.
        let head = ["kelime", "sozcuk"].contains(&key.as_str()) && text(v, key) == e.head;
        let repeated = order[..i].contains(key) || head;
        if !shown.contains(&key.as_str()) && !repeated {
            e.line(field_label(key), text(v, key));
        }
    }
}

/// The field names in `column_order`: a list, or a list written as text, or names separated
/// by commas.
fn column_order(v: &Value) -> Vec<String> {
    let names = |list: &[Value]| -> Vec<String> {
        list.iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string)
            .collect()
    };
    match v.get("column_order") {
        Some(Value::Array(list)) => names(list),
        Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Array(list)) => names(&list),
            _ => s
                .split(',')
                .map(|k| k.trim().trim_matches(['"', '\'', '[', ']']).trim())
                .filter(|k| !k.is_empty())
                .map(str::to_string)
                .collect(),
        },
        _ => Vec::new(),
    }
}

/// A field's label: the language names TDK's keys spell without Turkish letters, else the key.
fn field_label(key: &str) -> &str {
    match key {
        "osmanlica" => tl("Osmanlıca", "Ottoman"),
        "turkce" => tl("Türkçe", "Turkish"),
        "azerice" => tl("Azerbaycanca", "Azerbaijani"),
        "baskurtca" => tl("Başkurtça", "Bashkir"),
        "kazakca" => tl("Kazakça", "Kazakh"),
        "kirgizca" => tl("Kırgızca", "Kyrgyz"),
        "ozbekce" => tl("Özbekçe", "Uzbek"),
        "tatarca" => tl("Tatarca", "Tatar"),
        "turkmence" => tl("Türkmence", "Turkmen"),
        "uygurca" => tl("Uygurca", "Uyghur"),
        "rusca" => tl("Rusça", "Russian"),
        "ornek" => tl("Örnek", "Example"),
        "kaynak" => tl("Kaynak", "Source"),
        "aciklama" => tl("Açıklama", "Note"),
        other => other,
    }
}

/// The raw string of a field, for the few that are split on their HTML before reading as text.
fn text_raw<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// Köken Bilgisi writes each paragraph of its etymology as a `<p>`; empty ones are spacers.
fn paragraphs(html: &str) -> impl Iterator<Item = &str> {
    html.split("</p>").filter_map(|chunk| {
        let chunk = chunk.trim();
        let chunk = match chunk.strip_prefix("<p") {
            Some(rest) if rest.starts_with(['>', ' ']) => rest.split_once('>')?.1,
            _ => chunk,
        };
        (!plain(chunk).is_empty()).then_some(chunk)
    })
}

/// Whether a paragraph's first content is italic (possibly inside bold or a span).
fn starts_italic(mut html: &str) -> bool {
    loop {
        html = html.trim_start().trim_start_matches("&nbsp;");
        if html.starts_with("<em>") || html.starts_with("<i>") {
            return true;
        }
        match html.split_once('>') {
            Some((tag, tail))
                if ["<strong", "<b", "<span"]
                    .iter()
                    .any(|t| tag.starts_with(t)) =>
            {
                if tag.starts_with("<br") {
                    return false;
                }
                html = tail
            }
            _ => return false,
        }
    }
}

/// Etimolojik Sözlük omits the space between a language abbreviation and the italic word after
/// it ("< Fr<i>abat-jour</i>").
fn space_before_italic(html: &str) -> String {
    let mut out = String::new();
    let mut from = 0;
    for (i, _) in html.match_indices("<i>") {
        let before = &html[from..i];
        out.push_str(before);
        let rest = before.trim_end_matches(char::is_alphabetic);
        let abbr = &before[rest.len()..];
        let mut chars = abbr.chars();
        let shape = chars.next().is_some_and(char::is_uppercase)
            && abbr.chars().count() <= 5
            && chars.all(char::is_lowercase);
        let lead = html[..from + rest.len()].trim_end();
        if shape
            && ["<", "&lt;", "&gt;", ">", "~"]
                .iter()
                .any(|d| lead.ends_with(d))
        {
            out.push(' ');
        }
        from = i;
    }
    out.push_str(&html[from..]);
    out
}

/// Derleme lists places as `Village *District -<b>Province</b>` items separated by `<br>`; the
/// stars and dashes are the print layout. One line per province: "Province — Village (District)".
fn places(html: &str) -> String {
    html.split("<br>")
        .filter_map(|item| {
            let (before, province) = match item.split_once("<b>") {
                Some((before, bold)) => (plain(before), plain(bold)),
                None => (String::new(), plain(item).replace('*', "")),
            };
            let places: Vec<_> = before
                .trim_end_matches([' ', '-', ','])
                .split(',')
                .map(|p| match p.trim().split_once('*') {
                    Some((village, district)) if !village.trim().is_empty() => {
                        format!("{} ({})", village.trim(), district.trim())
                    }
                    Some((_, district)) => district.trim().into(),
                    None => p.trim().into(),
                })
                .filter(|p| !p.is_empty())
                .collect();
            let line = if places.is_empty() {
                province
            } else {
                format!("{province} — {}", places.join(", "))
            };
            (!line.is_empty()).then_some(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn joined(parts: &[String], sep: &str) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(sep)
}

/// "Author, Work, cilt N (Publisher, Place Year)" with the absent parts left out.
fn derleme_source(v: &Value) -> String {
    let volume = text(v, "fiziksel")
        .strip_prefix("cilt:")
        .and_then(|n| n.lines().next().map(|n| format!("cilt {}", n.trim())))
        .unwrap_or_default();
    let head = joined(&[text(v, "yazar_ad"), text(v, "eser_ad"), volume], ", ");
    let place = format!("{} {}", text(v, "yayin_yeri"), text(v, "yayin_tarihi"));
    let print = joined(&[text(v, "yayinlayan"), place.trim().into()], ", ");
    match (head.is_empty(), print.is_empty()) {
        (_, true) => head,
        (true, false) => print,
        (false, false) => format!("{head} ({print})"),
    }
}

/// Meanings of several groups, a usage label in front of the ones that have it, numbered
/// continuously across the groups when there are two or more in all.
fn osmanlica_senses(groups: &[&Value]) -> Vec<String> {
    let total: usize = groups.iter().map(|g| list(g, "anlamlar").count()).sum();
    let mut n = 0;
    groups
        .iter()
        .map(|g| {
            let meanings: Vec<_> = list(g, "anlamlar")
                .map(|m| joined(&[text(m, "tur"), text(m, "text")], " "))
                .filter(|m| !m.is_empty())
                .map(|m| {
                    n += 1;
                    if total > 1 { format!("{n}. {m}") } else { m }
                })
                .collect();
            meanings.join("\n")
        })
        .collect()
}

fn see_also(v: &Value) -> String {
    let words: Vec<_> = list(v, "bakiniz")
        .map(|b| first(b, &["transkripsiyon", "deger"]))
        .collect();
    joined(&words, ", ")
}

fn osmanlica(e: &mut Entry, v: &Value) {
    let suffix = text(v, "esYazimNo");
    if !suffix.is_empty() && !e.head.is_empty() {
        e.head = format!("{} ({suffix})", e.head);
    }
    let groups: Vec<_> = list(v, "sozcukTuruGrubu").collect();
    for (group, meanings) in groups.iter().zip(osmanlica_senses(&groups)) {
        e.line(&text(group, "sozcukTuru"), meanings);
    }
    e.fields(v, &[("madde", tl("Osmanlıca", "Ottoman"))]);
    e.line(
        tl("Köken", "Origin"),
        joined(&[text(v, "kaynakDil"), text(v, "analiz")], " "),
    );
    e.fields(v, &[("dilBilgisi", tl("Dil bilgisi", "Grammar"))]);
    e.line(tl("Bakınız", "See also"), see_also(v));
    if let Some(sub) = v.get("altMaddeGrubu").filter(|s| s.is_object()) {
        e.line("", text(sub, "baslik"));
        for item in list(sub, "maddeler") {
            let see = see_also(item);
            let see = if see.is_empty() {
                see
            } else {
                format!("{} {see}", tl("bk.", "see"))
            };
            let meanings = osmanlica_senses(&[item]).concat();
            let body = joined(&[meanings, text(item, "analiz"), see], " · ");
            if !body.is_empty() {
                e.table.push(Line {
                    label: first(item, &["transkripsiyon", "madde"]),
                    text: body,
                    quote: false,
                });
            }
        }
    }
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
        .map(|(lang, values)| Line {
            label: field_label(lang).into(),
            quote: false,
            text: values
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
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
        // A whole number sent as a float (a year as 1891.0) reads as the whole number.
        Some(Value::Number(n)) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => (f as i64).to_string(),
            _ => n.to_string(),
        },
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

/// The HTML elements TDK's entries use, and a few more of the same kind. Anything else after a
/// "<" is text ("a<b ise c>d").
const TAGS: &[&str] = &[
    "a",
    "abbr",
    "article",
    "b",
    "bdi",
    "bdo",
    "big",
    "blockquote",
    "br",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "dfn",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "label",
    "li",
    "main",
    "mark",
    "nav",
    "ol",
    "p",
    "pre",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "script",
    "section",
    "small",
    "span",
    "strike",
    "strong",
    "style",
    "sub",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "tt",
    "u",
    "ul",
    "var",
    "wbr",
];

/// The tag at the start of `after` (the text after a "<"): its name, lowercased with a "/"
/// before it for an end tag, and the text after its ">". `None` unless it is a known element
/// whose attributes are all `name=value` (quoted or not). Reading stops at the next "<", so a
/// text of many "<" is read once, not once per "<".
fn tag(after: &str) -> Option<(String, &str)> {
    let b = after.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'/'));
    let start = i;
    while i < b.len() && b[i].is_ascii_alphanumeric() {
        i += 1;
    }
    let name = after[start..i].to_ascii_lowercase();
    if !TAGS.contains(&name.as_str()) {
        return None;
    }
    let name = if start == 1 { format!("/{name}") } else { name };
    loop {
        let spaced = b.get(i).is_some_and(u8::is_ascii_whitespace);
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        match b.get(i)? {
            b'>' => return Some((name, &after[i + 1..])),
            b'/' if b.get(i + 1) == Some(&b'>') => return Some((name, &after[i + 2..])),
            c if spaced && (c.is_ascii_alphabetic() || *c == b'_' || *c == b':') => {}
            _ => return None,
        }
        while b
            .get(i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b':' | b'.'))
        {
            i += 1;
        }
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if b.get(i) != Some(&b'=') {
            return None;
        }
        i += 1;
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        match b.get(i)? {
            q @ (b'"' | b'\'') => {
                let q = *q;
                i += 1;
                while *b.get(i)? != q {
                    if b[i] == b'<' {
                        return None;
                    }
                    i += 1;
                }
                i += 1;
            }
            _ => {
                let from = i;
                while b
                    .get(i)
                    .is_some_and(|c| !c.is_ascii_whitespace() && !b"\"'<>=`".contains(c))
                {
                    i += 1;
                }
                if i == from {
                    return None;
                }
            }
        }
    }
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
            if let Some((tag, tail)) = tag(after) {
                match tag.as_str() {
                    "script" => skip = Some("script"),
                    "style" => skip = Some("style"),
                    "/script" if skip == Some("script") => skip = None,
                    "/style" if skip == Some("style") => skip = None,
                    "br" | "p" | "/p" | "/div" | "li" | "/li" | "/tr" | "/h1" | "/h2" | "/h3"
                    | "/h4" | "/h5" | "/h6"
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
    use super::{places, plain};

    #[test]
    fn only_real_tags_are_dropped_and_a_bare_less_than_is_text() {
        assert_eq!(plain("a<b ise c>d olur"), "a<b ise c>d olur");
        assert_eq!(plain("x < y ve y > z"), "x < y ve y > z");
        assert_eq!(plain("3<5 ama 7>6"), "3<5 ama 7>6");
        assert_eq!(
            plain("<b>kalem</b> <i class=\"x\">tutmak</i>"),
            "kalem tutmak"
        );
        assert_eq!(
            plain("bir<br/>iki<BR >üç<p style='a:b'>dört"),
            "bir\niki\nüç\ndört"
        );
        assert_eq!(plain("<a href=x.html>bağ</a>"), "bağ");
        assert_eq!(plain("a<script>var x = 1 < 2;</script>b"), "ab");
        assert_eq!(plain("<style>p{}</style>metin"), "metin");
        assert_eq!(plain("<unknown>a"), "<unknown>a");
    }

    #[test]
    fn many_unclosed_less_thans_are_read_in_linear_time() {
        // 0.92 s at 400 KB before: each "<" looked for a ">" to the end of the text.
        let text = "<b x".repeat(100_000) + ">";
        let start = std::time::Instant::now();
        let out = plain(&text);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(200),
            "{:?}",
            start.elapsed()
        );
        assert!(out.starts_with("<b x<b x"));
        let text = "a<b ".repeat(100_000) + ">";
        let start = std::time::Instant::now();
        plain(&text);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(200),
            "{:?}",
            start.elapsed()
        );
    }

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

    #[test]
    fn derleme_places_become_one_line_per_province() {
        assert_eq!(
            places(
                "*Dinar köyleri, Atlıhisar *Şuhut, İshaklı, *Bolvadin, -<b>Afyon Karahisar</b><br>Yusufça *Gölhisar <b>Burdur</b><br>*Elbistan-<b>Maraş</b><br>-<b>Diyarbakır</b><br><b>Kütahya</b> ve yöresi<br>Doğu Trakya<br>Kırşehir<br>Kıbrıs</b><br>*Kandıra -<b>Kocaeli</b><br>Sağrak *Sütçüler,*Yalvaç -<b>Isparta</b>"
            ),
            "Afyon Karahisar — Dinar köyleri, Atlıhisar (Şuhut), İshaklı, Bolvadin\n\
             Burdur — Yusufça (Gölhisar)\n\
             Maraş — Elbistan\n\
             Diyarbakır\n\
             Kütahya ve yöresi\n\
             Doğu Trakya\n\
             Kırşehir\n\
             Kıbrıs\n\
             Kocaeli — Kandıra\n\
             Isparta — Sağrak (Sütçüler), Yalvaç"
        );
        assert_eq!(places(""), "");
    }
}
