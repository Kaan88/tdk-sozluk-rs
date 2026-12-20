use super::*;
use flate2::{Compression, write::ZlibEncoder};
use serde_json::json;
use std::io::Write;
use std::path::PathBuf;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sozluk-ozel-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let c = Connection::open(path.join("ozel.sqlite")).unwrap();
        c.execute_batch(
            "CREATE TABLE ozel(word TEXT, dictionary TEXT, status TEXT, data BLOB, fetched TEXT, PRIMARY KEY(word,dictionary));
             CREATE TABLE ozel_seed(dictionary TEXT, headword TEXT, search_text TEXT, data TEXT, fetched TEXT);
             CREATE TABLE ozel_words(word TEXT PRIMARY KEY);",
        ).unwrap();
        Self(path)
    }

    fn snapshot(&self, word: &str, d: Dict, v: Value, fetched: &str) {
        let c = Connection::open(self.0.join("ozel.sqlite")).unwrap();
        let status = if v.as_array().is_some_and(|a| a.is_empty()) {
            "notfound"
        } else {
            "ok"
        };
        let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
        z.write_all(v.to_string().as_bytes()).unwrap();
        c.execute(
            "INSERT OR REPLACE INTO ozel VALUES (?1,?2,?3,?4,?5)",
            params![word, d.id(), status, z.finish().unwrap(), fetched],
        )
        .unwrap();
    }

    fn seed(&self, d: Dict, word: &str, search_text: Option<&str>, v: Value) {
        let c = Connection::open(self.0.join("ozel.sqlite")).unwrap();
        c.execute(
            "INSERT INTO ozel_seed VALUES (?1,?2,?3,?4,'seed 2017-01-01')",
            params![d.id(), word, search_text, v.to_string()],
        )
        .unwrap();
    }

    fn words(&self, words: &[&str]) {
        let c = Connection::open(self.0.join("ozel.sqlite")).unwrap();
        for word in words {
            c.execute("INSERT INTO ozel_words VALUES (?1)", [word])
                .unwrap();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn seed_counts_are_grouped_by_dictionary_in_catalogue_order() {
    let f = Fixture::new("seed-counts");
    let path = f.0.join("ozel.sqlite");
    assert!(seed_counts(&path).is_empty());
    f.seed(Dict::Kisi, "Ada", Some("ada"), json!([]));
    f.seed(Dict::Ads, "a", Some("a"), json!([]));
    f.seed(Dict::Ads, "b", Some("b"), json!([]));
    f.snapshot("kara", Dict::Ds, json!([{"x": 1}]), "2024-01-01");
    assert_eq!(seed_counts(&path), vec![(Dict::Ads, 2), (Dict::Kisi, 1)]);
    assert!(seed_counts(&f.0.join("missing.sqlite")).is_empty());
}

#[test]
fn published_positive_and_negative_then_seed_then_live_and_expiry() {
    let f = Fixture::new("order");
    let a = Dict::Ads;
    let st = Store::open(&f.0);
    let get = |word, d| st.lookup(word, d).unwrap();
    let live = json!([
        {"sozum":"kalem tutmak","anlami":"live"},
        {"sozum":"bukalemun gibi olmak","anlami":"also live"},
    ]);
    assert!(st.lookup("kalem", a).is_none());
    st.remember("kalem", a, live.as_array().unwrap());
    assert_eq!(&get("kalem", a).records, live.as_array().unwrap());
    f.seed(
        a,
        "eli kalem tutmak",
        Some("eli kalem tutmak"),
        json!([{"sozum":"eli kalem tutmak","anlami":"seed"}]),
    );
    f.seed(
        a,
        "bukalemun gibi",
        Some("bukalemun gibi olmak"),
        json!([{"sozum":"bukalemun gibi olmak","anlami":"kalem"}]),
    );
    let seeded = get("kalem", a);
    assert!(seeded.historical);
    assert_eq!(seeded.records.len(), 1);
    assert_eq!(seeded.records[0]["anlami"], "seed");

    f.snapshot("kalem", a, json!([]), "2026-11-30 11:12:13");
    assert!(
        get("kalem", a).records.is_empty(),
        "a published negative is definitive"
    );
    f.snapshot(
        "kalem",
        a,
        json!([
            {"sozum":"bukalemun gibi", "anlami":"substring"},
            {"sozum":"başka bir söz", "anahtar":"kalem","anlami":"published"},
        ]),
        "seed 2026-11-30",
    );
    let published = get("kalem", a);
    assert!(published.historical);
    assert_eq!(published.records.len(), 2);
    assert_eq!(published.records[0]["anlami"], "substring");
    assert_eq!(published.records[1]["anlami"], "published");

    f.seed(Dict::Kisi, "Âlim", Some("kağıt"), json!([{"ad":"Âlim"}]));
    assert_eq!(get("kağıt", Dict::Kisi).records[0]["ad"], "Âlim");
    f.seed(Dict::Ds, "kalem", Some("kalem"), json!([{"madde":"kalem"}]));
    assert!(st.lookup("kalem", Dict::Ds).is_none(), "no seed for DS");
    st.remember("kalem", Dict::Ds, &[]);
    assert!(get("kalem", Dict::Ds).records.is_empty());
    st.cache
        .as_ref()
        .unwrap()
        .execute(
            "UPDATE ozel_live SET fetched = datetime('now', '-25 hours')",
            [],
        )
        .unwrap();
    assert!(st.lookup("kalem", Dict::Ds).is_none());
    assert!(st.cached("kalem", a).is_some(), "positive is not expired");
}

#[test]
fn seed_requires_search_text_and_does_not_expand_unrelated_records() {
    let f = Fixture::new("seed-search-text");
    let d = Dict::Ads;
    for (head, search) in [("kalem", None), ("bir kalem", Some("bukalemun"))] {
        f.seed(d, head, search, json!([{"sozum":head, "anlami":"kalem"}]));
    }
    let store = Store::open(&f.0);
    assert!(store.lookup("kalem", d).is_none());
    f.seed(
        d,
        "Örnekler",
        Some("kağıt kalem bukalemun"),
        json!([
            {"sozum":"KÂĞIT—KALEM"},
            {"sozum":"bukalemun","anlami":"kâğıt kalem"},
        ]),
    );
    let answer = store.lookup("kâğıt/kalem", d).unwrap();
    assert!(answer.historical);
    assert_eq!(answer.records, [json!({"sozum":"KÂĞIT—KALEM"})]);
}

#[test]
fn display_keys_are_exact_in_snapshot_cache_and_previews() {
    let f = Fixture::new("display-key");
    let d = Dict::Ds;
    f.snapshot("deniz", d, json!([]), "2026-11-30");
    let st = Store::open(&f.0);
    assert!(st.lookup("Deniz", d).is_none());
    assert!(st.lookup("deniz", d).unwrap().records.is_empty());
    st.remember("Deniz", d, &[json!({"madde":"Deniz","anlam":"name"})]);
    assert!(st.cached("deniz", d).is_none());
    assert_eq!(st.lookup("Deniz", d).unwrap().records[0]["anlam"], "name");
    f.snapshot(
        "Deniz",
        d,
        json!([{"madde":"Deniz", "anlam":"snapshot"}]),
        "2026-11-30",
    );
    assert_eq!(st.preview("Deniz", d).as_deref(), Some("snapshot"));
    assert!(st.preview("DENİZ", d).is_none());
}

#[test]
fn whole_words_use_turkish_case_and_circumflexes_without_losing_boundaries() {
    let has = |text, word| contains_tokens(&seed_key(text), &seed_key(word));
    for (text, word) in [
        ("İPEK, IŞIL!", "ipek"),
        ("İPEK, IŞIL!", "ışıl"),
        ("(KÂĞIT)", "kağıt"),
        ("KA\u{302}ĞIT", "kâğıt"),
        ("I\u{307}PEK", "ipek"),
        ("I\u{302}MÂ", "îmâ"),
        ("eli kalem tutmak", "kalem tutmak"),
        ("kalem-kâğıt", "kalem"),
        ("kalem'in", "kalem"),
        ("kalem2", "kalem"),
        ("kalem_çiz", "kalem çiz"),
        ("ÔLÇÜ, no. 2—şûra", "olçü no şura"),
    ] {
        assert!(has(text, word), "{text}: {word}");
    }
    for (text, word) in [
        ("ipek", "Ipek"),
        ("IŞIL", "işil"),
        ("bukalemun", "kalem"),
        ("kalemler", "kalem"),
        ("kağıt", "kagit"),
        ("kağıt", ""),
    ] {
        assert!(!has(text, word), "{text}: {word}");
    }
    assert_eq!(
        seed_key("  12 kâğıt — İPEK IŞIL # şûrâ; ÔLÇÜ  "),
        "kağıt ipek ışıl şura olçü"
    );
}

#[test]
fn scope_controls_eligibility_suggestions_and_recent_identity() {
    let f = Fixture::new("scope");
    for d in [Dict::Ads, Dict::Ds, Dict::Osmanlica] {
        f.snapshot("kalem", d, json!([{"madde":"kalem"}]), "2026-11-30");
    }
    f.seed(
        Dict::Ads,
        "kaleme almak",
        Some("kalem"),
        json!([{"sozum":"kaleme almak","anlami":"yazmak"}]),
    );
    f.snapshot(
        "kalemtıraş",
        Dict::Osmanlica,
        json!([{"madde":"kalemtıraş"}]),
        "2026-11-30",
    );
    f.snapshot("kalemsiz", Dict::Ds, json!([]), "2026-11-30");
    f.words(&["kalem", "kalem balığı", "Deniz", "قلم", "aḳṣā اَقْصٰى"]);
    let ix = Index::load(&f.0.join("ozel.sqlite")).unwrap();
    let mask = Dict::DEFAULT;
    let collect = |scope| {
        ix.search("KALEM", scope, mask)
            .map(|(w, _)| w)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        collect(Scope::All),
        ["kalem", "kalem balığı", "kaleme almak"]
    );
    assert_eq!(collect(Scope::Other), collect(Scope::All));
    assert_eq!(collect(Scope::One(Dict::Ds)), ["kalem"]);
    assert_eq!(collect(Scope::One(Dict::Ads)), ["kalem", "kaleme almak"]);
    assert!(collect(Scope::One(Dict::Osmanlica)).is_empty());
    assert_eq!(
        ix.search(
            "kalem",
            Scope::One(Dict::Osmanlica),
            mask | Dict::Osmanlica.bit()
        )
        .count(),
        2
    );
    assert!(collect(Scope::Gts).is_empty());
    assert!(Scope::All.gts() && Scope::Gts.gts());
    assert!(!Scope::Other.gts() && !Scope::One(Dict::Ads).gts());
    assert_eq!(
        ix.search("kalem bal", Scope::Other, mask).next(),
        Some(("kalem balığı", None))
    );
    assert!(
        ix.search("قلم", Scope::Other, mask | Dict::Osmanlica.bit())
            .next()
            .is_none()
    );
    assert!(ix.search("aḳṣā", Scope::All, mask).next().is_none());
    assert_eq!(
        ix.canonical("deniz", Scope::One(Dict::Kisi), mask),
        Some("Deniz")
    );
    assert_eq!(
        Scope::One(Dict::Osmanlica).effective(true, mask),
        Scope::All
    );
    assert_eq!(Scope::Other.effective(false, mask), Scope::All);
    for scope in [Scope::All, Scope::Gts, Scope::Other, Scope::One(Dict::Ads)] {
        assert_eq!(recent(&recent_key("kalem", scope)), ("kalem", scope));
    }
    assert_eq!(
        Store::open(&f.0)
            .preview("kaleme almak", Dict::Ads)
            .as_deref(),
        Some("yazmak")
    );
}

#[test]
fn requests_and_responses_are_testable_without_a_server() {
    let url = live_url(" IŞIL & İpek ", Dict::Kisi);
    assert_eq!(
        url,
        "https://api.sozluk.gov.tr/kisi-ad?ara=%C4%B1%C5%9F%C4%B1l%20%26%20ipek&searchType=web"
    );
    let req = request(&url);
    assert_eq!(req.method(), "GET");
    assert_eq!(req.header("Origin"), Some("https://ozel.sozluk.gov.tr"));
    assert_eq!(req.header("Referer"), Some("https://ozel.sozluk.gov.tr/"));
    assert_eq!(req.header("Sec-Fetch-Site"), Some("same-site"));
    assert_eq!(req.header("Sec-Fetch-Mode"), Some("cors"));
    assert_eq!(req.header("Sec-Fetch-Dest"), Some("empty"));
    assert_eq!(
        req.header("Accept"),
        Some("application/json, text/plain, */*")
    );
    assert!(req.header("User-Agent").unwrap().contains("Chrome/"));
    assert_eq!(site_url("a/b"), "https://ozel.sozluk.gov.tr/kelime/a%2Fb");
    assert_eq!(
        audio_url("124-a").unwrap(),
        "https://api.sozluk.gov.tr/ses/124-a.wav"
    );
    assert!(audio_url("../x").is_none());
    assert!(parse(br#" [] "#).unwrap().is_empty());
    assert_eq!(
        parse(br#"[{"ad":"Ipek"}]"#).unwrap(),
        vec![json!({"ad":"Ipek"})]
    );
    for invalid in [b"null".as_slice(), b"[null]", b"{}", b"<html>"] {
        assert!(parse(invalid).is_err());
    }
}

#[test]
fn all_endpoint_shapes_render_text_html_and_optional_fields() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let test = |d, v: Value, head, group, expected: &[&str]| {
        let e = render(d, &v);
        assert_eq!(e.head, head, "{d:?}");
        assert_eq!(e.group, group, "{d:?}");
        let lines: Vec<_> = e.lines.into_iter().map(|l| l.text).collect();
        assert_eq!(lines, expected, "{d:?}");
        let empty = render(
            d,
            &json!({"madde":null,"anlam":null,"tarama":null,"anlamlar":null,"seskod":null}),
        );
        assert!(
            empty.head.is_empty()
                && empty.lines.is_empty()
                && empty.table.is_empty()
                && empty.audio.is_empty(),
            "{d:?}"
        );
        e.table
    };
    test(
        Dict::Ads,
        json!({"sozum":"<b>âlim</b>","anlami":"söz&nbsp;&amp; yazı","turu2":"Atasözü","anahtar":"âlim"}),
        "âlim",
        Group::Proverb,
        &["söz & yazı"],
    );
    test(
        Dict::Bilim,
        json!({"sozcuk":"terim","anlam":"<b>a</b>","sozluk_ad":"D","kist":"t.","fransiz":"f","alman":"a","ingiliz":"e","latin":"l","bkz":null}),
        "terim",
        Group::Other,
        &["a", "D", "t.", "f", "a", "e", "l"],
    );
    test(
        Dict::Ds,
        json!({"madde":"kalem","anlam":"<b>araç</b>","sehir":"<b>Konya</b>","eser_ad":"DS"}),
        "kalem",
        Group::Other,
        &["araç", "Konya", "DS"],
    );
    test(
        Dict::Yeni,
        json!({"madde_basi":"ev","anlam":"a","ornek":"<em>örnek</em>","derleme_yeri":"yer","kaynak":"k"}),
        "ev",
        Group::Other,
        &["a", "“örnek”", "yer", "k"],
    );
    test(
        Dict::Ts,
        json!({"kelime":"ev","tarama":[{"kelime":"ev","anlam":"<b>a</b>","cilt":2,"resim":"142.png"},null,{"anlam":null}]}),
        "ev",
        Group::Other,
        &["a", "2", "142.png"],
    );
    test(
        Dict::Etms,
        json!({"madde":"ev","anlam1":"a","anlam2":"","anlam4":null,"anlam8":"b","aciklama":"<p>x</p><p>y<br>z<script>hidden</script></p>"}),
        "ev",
        Group::Other,
        &["1. a", "2. b", "x\ny\nz"],
    );
    let table = test(
        Dict::Lehceler,
        json!({"asil":"ev","turkce":"<b>konut</b>","azerice1":"ev","azerice3":"<b>əv</b>","kazakca1":null,"tatarca4":"йорт"}),
        "ev",
        Group::Other,
        &[],
    );
    assert_eq!(
        table
            .iter()
            .map(|l| (l.label.as_str(), l.text.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Türkçe", "konut"),
            ("Azerbaycanca", "ev, əv"),
            ("Tatarca", "йорт")
        ]
    );
    test(
        Dict::Kisi,
        json!({"ad":"Ekin","cins":"3","soyleyis":null,"anlamlar":[{"koken":"Türkçe","anlam":"<b>ürün</b>","cins":1},{"koken":null,"anlam":null}]}),
        "Ekin",
        Group::Both,
        &["ürün"],
    );
    test(
        Dict::Koken,
        json!({"word":"abajur","structure":"","meaning":"lamba siperi","etimology":"<p>Fr. <em>abat-jour</em></p>","previewjson":"{}","seskod":14}),
        "abajur",
        Group::Other,
        &["lamba siperi", "Fr. abat-jour"],
    );
    test(
        Dict::Osmanlica,
        json!({"madde":"قلم","transkripsiyon":"kalem","esYazimNo":null,"sozcukTuruGrubu":[{"sozcukTuru":"isim","anlamlar":[{"text":"yazı aracı","tur":null}]}]}),
        "kalem",
        Group::Other,
        &["yazı aracı", "قلم"],
    );
    assert_eq!(render(Dict::Koken, &json!({"seskod":14})).audio, "14");
}

#[test]
fn real_payloads_keep_dictionary_specific_fields_and_layout_content() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let v: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/ozel-sample.json")).unwrap();
    let f = Fixture::new("real-payloads");
    for row in v["answers"].as_array().unwrap() {
        f.snapshot(
            row["word"].as_str().unwrap(),
            Dict::from_id(row["dictionary"].as_str().unwrap()).unwrap(),
            row["data"].clone(),
            row["fetched"].as_str().unwrap(),
        );
    }
    for row in v["seeds"].as_array().unwrap() {
        let w = row["headword"].as_str().unwrap();
        let folded = row["search_text"].as_str().unwrap();
        assert_eq!(seed_key(w), folded, "{w}");
        f.seed(
            Dict::from_id(row["dictionary"].as_str().unwrap()).unwrap(),
            w,
            Some(folded),
            row["data"].clone(),
        );
    }
    let words: Vec<_> = v["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap())
        .collect();
    f.words(&words);
    let store = Store::open(&f.0);
    let rendered = |word, d| {
        let answer = store.lookup(word, d).unwrap();
        answer
            .records
            .iter()
            .map(|r| render(d, r))
            .collect::<Vec<_>>()
    };
    let ads = rendered("kalem", Dict::Ads);
    assert_eq!(ads.len(), 17);
    assert_eq!(ads[0].group, Group::Proverb);
    assert_eq!(ads[1].group, Group::Idiom);
    assert!(ads.iter().any(|r| r.head.starts_with("bukalemun")));
    assert!(ads.iter().any(|r| r.head == "kâğıt kaleme sarılmak"));
    assert!(ads[1].lines[1].quote && ads[1].lines[1].text.ends_with("— H. Taner."));
    let plays = ads.iter().find(|e| e.head == "kalem oynatmak").unwrap();
    assert!(plays.lines[1].quote && plays.lines[1].text.ends_with("— N. Cumalı."));
    assert!(plays.lines[2].text.starts_with("2) bir yazıyı"));
    let law = ads.iter().find(|e| e.head == "kalem kırmak").unwrap();
    assert_eq!(law.lines[0].label, "hukuk");
    let historical = rendered("KALEM OYNATMAK", Dict::Ads);
    assert!(historical[0].lines[1].quote && historical[0].lines[1].text.ends_with("— N. Cumalı."));
    assert!(historical[0].lines[2].text.starts_with("2) bir yazıyı"));
    let multiple = rendered("parmak / basmak", Dict::Ads);
    assert_eq!(multiple[0].lines.iter().filter(|l| l.quote).count(), 2);
    assert!(multiple[0].lines[3].text.ends_with("— B. Felek."));

    let science = rendered("kalem", Dict::Bilim);
    assert_eq!(science.len(), 2);
    assert!(science[0].lines[0].text.contains("\n2.galem (II)"));
    assert!(
        science[0]
            .lines
            .iter()
            .any(|l| l.label == "Bakınız" && l.text == "galem")
    );
    assert!(
        science[0]
            .lines
            .iter()
            .any(|l| l.label == "Yayın yılı" && l.text == "1976")
    );
    let dialect = rendered("kalem", Dict::Ds);
    assert_eq!(dialect.len(), 3);
    assert_eq!(dialect[0].lines[1].text, "Malatya");
    assert_eq!(dialect[2].lines[1].text, "Artvin Yusufeli Uşhum köyü");
    let new_dialect = rendered("kalem", Dict::Yeni);
    assert_eq!(new_dialect.len(), 2);
    assert_eq!(new_dialect[0].head, "ḳalem");
    assert!(
        new_dialect[0].lines[1]
            .text
            .starts_with("“ince ağaç getiriller")
    );
    assert!(new_dialect[1].lines[3].text.ends_with("s. 573"));
    let forms = rendered("kalem", Dict::Lehceler);
    assert_eq!(forms[0].table.len(), 10);
    assert_eq!(forms[0].table[0].label, "Türkçe");
    assert!(
        forms[0]
            .table
            .iter()
            .any(|l| l.label == "Rusça" && l.text == "ruçka, karandaş")
    );
    assert!(!forms[0].table.iter().any(|l| l.text.contains("null")));

    let name = rendered("Deniz", Dict::Kisi);
    assert_eq!(name.len(), 1);
    assert_eq!(name[0].head, "Deniz");
    assert_eq!(name[0].group, Group::Both);
    assert_eq!(
        name[0]
            .lines
            .iter()
            .map(|l| l.label.as_str())
            .collect::<Vec<_>>(),
        ["Türkçe · Erkek", "Türkçe · Kız"]
    );
    assert!(
        name[0]
            .lines
            .iter()
            .all(|l| l.text.ends_with("\n2. Çok, bol.") || l.text.ends_with("\n2. Çok bol."))
    );
    assert!(store.lookup("deniz", Dict::Kisi).unwrap().historical);
    let etymology = rendered("elma", Dict::Etms);
    assert_eq!(etymology[0].head, "elma");
    assert!(
        etymology[0].lines[2]
            .text
            .starts_with("Yerel ağızlarda alma olarak kullanılır.")
    );
    assert!(
        etymology[0].lines[2]
            .text
            .contains("\nÇağdaş diyalektlerde")
    );
    assert!(etymology[0].lines[3].text.starts_with("Egorov:"));
    assert!(rendered("kalem", Dict::Etms).is_empty());
    let citation = rendered("aba", Dict::Ts);
    assert_eq!(citation[0].head, "aba");
    assert_eq!(
        citation[0].lines[0].text,
        "1. Ana.
2. Nine, anneanne."
    );
    assert_eq!(citation[0].lines[2].label, "Görsel no");
    assert_eq!(citation[0].lines[2].text, "1_1");

    let index = Index::load(&f.0.join("ozel.sqlite")).unwrap();
    assert_eq!(
        index
            .search("kalem bal", Scope::Other, Dict::DEFAULT)
            .next(),
        Some(("kalem balığı", None))
    );
    assert_eq!(
        index
            .search("aba", Scope::One(Dict::Ts), Dict::DEFAULT)
            .next(),
        Some(("aba", Some(Dict::Ts)))
    );
    assert!(
        index
            .search("ق", Scope::All, Dict::DEFAULT)
            .next()
            .is_none()
    );
}

fn lines(e: &Entry) -> Vec<(&str, &str, bool)> {
    e.lines
        .iter()
        .map(|l| (l.label.as_str(), l.text.as_str(), l.quote))
        .collect()
}

#[test]
fn koken_shows_meaning_structure_etymology_and_sources_but_never_the_raw_record() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let v = json!({
        "word": "abajur",
        "structure": "basit ad",
        "meaning": "1. Lamba siperi. 2. Masa lambası.",
        "etimology": "<p class=\"ql-align-justify\">Fr. <em>abat-jour </em>“ışık siperi” &lt; Fr. <em>abat</em><strong> </strong>+&nbsp;Fr. <em>jour</em>.</p><p class=\"ql-align-justify\"><br></p><p><em>Bir ifade</em> sonra düz yazı.</p><p><br></p><p><em>Cuma gicesi </em><strong><em>abajur</em></strong><em>&nbsp;kanatleri çekilmiş</em>… (Vartan Paşa, Akabi Hikyayesi, 1851=TETTL).</p><p><strong><em>Bedia</em></strong><em> salonda</em> (Sâmi Paşazâde Sezâi, Bedia Hanım, 1897)</p>",
        "referances": "<p>CNRLT; LOsm.; TDES; TETTL</p>",
        "previewjson": "{\"etimology\":\"\\u003cp\\u003e\"}",
    });
    let e = render(Dict::Koken, &v);
    assert_eq!(e.head, "abajur");
    assert_eq!(
        lines(&e),
        [
            ("", "1. Lamba siperi.\n2. Masa lambası.", false),
            ("Yapı", "basit ad", false),
            (
                "",
                "Fr. abat-jour “ışık siperi” < Fr. abat + Fr. jour.",
                false
            ),
            // Italic first, but it does not end like a dated citation: prose.
            ("", "Bir ifade sonra düz yazı.", false),
            (
                "",
                "Cuma gicesi abajur kanatleri çekilmiş… (Vartan Paşa, Akabi Hikyayesi, 1851=TETTL).",
                true
            ),
            (
                "",
                "Bedia salonda (Sâmi Paşazâde Sezâi, Bedia Hanım, 1897)",
                true
            ),
            ("Kaynaklar", "CNRLT; LOsm.; TDES; TETTL", false),
        ]
    );
    assert!(e.lines.iter().all(|l| !l.text.contains("previewjson")
        && !l.text.contains('{')
        && !l.text.contains('\u{a0}')));
}

#[test]
fn osmanlica_shows_meanings_first_with_labels_numbering_and_sub_entries() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let abajur = render(
        Dict::Osmanlica,
        &json!({"madde":"آباژور","esYazimNo":null,"transkripsiyon":"abajur","kaynakDil":"Fr.","analiz":"abat-jour","dilBilgisi":null,"bakiniz":[],"sozcukTuruGrubu":[{"sozcukTuru":"isim","anlamlar":[{"text":"lamba siperi","tur":null},{"text":"pencere kafesi","tur":null}]}],"altMaddeGrubu":null}),
    );
    assert_eq!(abajur.head, "abajur");
    assert_eq!(
        lines(&abajur),
        [
            ("isim", "1. lamba siperi\n2. pencere kafesi", false),
            ("Osmanlıca", "آباژور", false),
            ("Köken", "Fr. abat-jour", false),
        ]
    );
    assert!(abajur.table.is_empty());

    let abanoz = render(
        Dict::Osmanlica,
        &json!({"madde":"آبانوز","esYazimNo":"II","transkripsiyon":"abanoz","kaynakDil":"Far.","analiz":"< âbnûs ‘آبنوس’","dilBilgisi":"ö.","bakiniz":[{"deger":"ابلق","transkripsiyon":"ablak"},{"deger":"آچ","transkripsiyon":null}],"sozcukTuruGrubu":[
            {"sozcukTuru":"sıfat","anlamlar":[{"text":"sert bir ağaç","tur":null},{"text":"sert","tur":"mec."}]},
            {"sozcukTuru":"isim","anlamlar":[{"text":"siyah","tur":null}]}],
          "altMaddeGrubu":{"baslik":"Çok Sözcüklü Birimler","maddeler":[
            {"madde":"آبانوز كسلمك","transkripsiyon":"abanoz kesilmek","analiz":null,"anlamlar":[{"text":"sertleşmek","tur":null}],"bakiniz":[]},
            {"madde":"x","transkripsiyon":"abanoz gibi","analiz":"gibi","anlamlar":[{"text":"çok sert","tur":null},{"text":"çok siyah","tur":"mec."}],"bakiniz":[{"deger":"y","transkripsiyon":"abanoz"}]}]}}),
    );
    assert_eq!(abanoz.head, "abanoz (II)");
    assert_eq!(
        lines(&abanoz),
        [
            ("sıfat", "1. sert bir ağaç\n2. mec. sert", false),
            ("isim", "3. siyah", false),
            ("Osmanlıca", "آبانوز", false),
            ("Köken", "Far. < âbnûs ‘آبنوس’", false),
            ("Dil bilgisi", "ö.", false),
            ("Bakınız", "ablak, آچ", false),
            ("", "Çok Sözcüklü Birimler", false),
        ]
    );
    let table: Vec<_> = abanoz.table.iter().map(|l| (&*l.label, &*l.text)).collect();
    assert_eq!(
        table,
        [
            ("abanoz kesilmek", "sertleşmek"),
            (
                "abanoz gibi",
                "1. çok sert\n2. mec. çok siyah · gibi · bk. abanoz"
            ),
        ]
    );
    // A cross-reference with no meanings of its own still renders.
    let only_see = render(
        Dict::Osmanlica,
        &json!({"madde":"آبلاق","transkripsiyon":"ablak","bakiniz":[{"deger":"ابلق","transkripsiyon":"ablak"}],"sozcukTuruGrubu":[],"altMaddeGrubu":null}),
    );
    assert_eq!(lines(&only_see)[1], ("Bakınız", "ablak", false));
}

#[test]
fn etymology_numbers_meanings_adds_usage_after_them_and_spaces_abbreviations() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let e = render(
        Dict::Etms,
        &json!({"madde":"abajur","maddeGoster":"abajur ","anlam1":"‘lamba siperi’","anlam2":"","anlam3":"‘panjur’","tur":"argo",
            "aciklama":"< Fr<i>abat-jour</i> ‘ışık kesen’ < <i>abat</i> + <i>jour</i>. ~\u{202f}Ar<i>kitab</i>, &lt; Alm<i>x</i>, <b>Fr</b><i>keep</i>, abFr<i>y</i>.",
            "kaynak":"Tietze","bk1":"panjur","bk2":"","bk3":"abajur","bk4":""}),
    );
    assert_eq!(e.head, "abajur");
    assert_eq!(
        lines(&e),
        [
            ("", "1. ‘lamba siperi’", false),
            ("", "2. ‘panjur’", false),
            ("Kullanım", "argo", false),
            (
                "",
                "< Fr abat-jour ‘ışık kesen’ < abat + jour. ~ Ar kitab, < Alm x, Frkeep, abFry.",
                false
            ),
            ("Kaynak", "Tietze", false),
            ("Bakınız", "panjur, abajur", false),
        ]
    );
    let single = render(Dict::Etms, &json!({"madde":"a","anlam1":"b","aciklama":""}));
    assert_eq!(lines(&single), [("", "b", false)]);
}

#[test]
fn derleme_shows_headword_marks_places_and_one_source_line() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let v = json!({"madde":"aba","madde_ekli":"aba (I)","asilk":"aba (I) 1","asilkelim":"","bakin":"","anlam":"1. Abla.","sehir":"*Sivaslı ve köyleri, *Eşme köyleri -<b>Uşak</b><br>-<b>Urfa</b>","kisaltma":"DER_01","eser_ad":"Türkiye'de Halk Ağzından Derleme Sözlüğü","yazar_ad":"","yayinlayan":"Türk Dil Kurumu","yayin_yeri":"Ankara","yayin_tarihi":"1963","fiziksel":"cilt: 1 <br>A ( a - az zu )"});
    let e = render(Dict::Ds, &v);
    assert_eq!(e.head, "aba (I)");
    assert_eq!(
        lines(&e),
        [
            ("", "1. Abla.", false),
            (
                "Yer",
                "Uşak — Sivaslı ve köyleri, Eşme köyleri\nUrfa",
                false
            ),
            (
                "Kaynak",
                "Türkiye'de Halk Ağzından Derleme Sözlüğü, cilt 1 (Türk Dil Kurumu, Ankara 1963)",
                false
            ),
        ]
    );
    let thesis = render(
        Dict::Ds,
        &json!({"madde":"a","anlam":"x","sehir":"<b>Diyarbakır</b>","eser_ad":"Diyarbakır Ağzı","yazar_ad":"Münir Erten","yayinlayan":"Türk Dil Kurumu","yayin_yeri":"Ankara","yayin_tarihi":"1994","fiziksel":"24+175 s."}),
    );
    assert_eq!(thesis.head, "a");
    assert_eq!(
        thesis.lines[2].text,
        "Münir Erten, Diyarbakır Ağzı (Türk Dil Kurumu, Ankara 1994)"
    );
    let bare = render(
        Dict::Ds,
        &json!({"madde":"a","anlam":"x","eser_ad":"E","yayin_tarihi":"1990"}),
    );
    assert_eq!(bare.lines[1].text, "E (1990)");
}

#[test]
fn yeni_derleme_quotes_the_example_and_bilim_shows_former_terms() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let e = render(
        Dict::Yeni,
        &json!({"madde_basi":"a","iceren_ifadeler":"a; bė","anlam":" Duygu bildiren söz:\u{a0}","ornek":"gız atdan enseŋ ya.","derleme_yeri":"Zonguldak/Çaycuma/Kızılbel","kaynak":"Kalyoncu, s. 130.","fisleyen":"X"}),
    );
    assert_eq!(
        lines(&e),
        [
            ("", "Duygu bildiren söz:", false),
            ("", "“gız atdan enseŋ ya.”", true),
            ("Derleme yeri", "Zonguldak/Çaycuma/Kızılbel", false),
            ("Kaynak", "Kalyoncu, s. 130.", false),
        ]
    );
    let b = render(
        Dict::Bilim,
        &json!({"sozcuk":"a","anlam":"x","eskterim":"eski","diger":"başka","dilkarma":"gizli","yaz":"x"}),
    );
    assert_eq!(
        lines(&b),
        [
            ("", "x", false),
            ("Eski terim", "eski", false),
            ("Diğer", "başka", false)
        ]
    );
}

#[test]
fn tarama_splits_numbered_senses_onto_lines() {
    let e = render(
        Dict::Ts,
        &json!({"kelime":"aba","tarama":[{"kelime":"aba","anlam":"1. Ana. 2. Nine, anneanne."}]}),
    );
    assert_eq!(e.lines[0].text, "1. Ana.\n2. Nine, anneanne.");
}

#[test]
fn an_unreadable_snapshot_row_falls_back_instead_of_failing() {
    let f = Fixture::new("bad-row");
    let d = Dict::Ds;
    let c = Connection::open(f.0.join("ozel.sqlite")).unwrap();
    c.execute(
        "INSERT INTO ozel VALUES ('kalem', 'ds', 'ok', x'00ff00ff', 'x')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO ozel VALUES ('defter', 'ds', 'weird', NULL, 'x')",
        [],
    )
    .unwrap();
    drop(c);
    let st = Store::open(&f.0);
    // No answer, so the window asks TDK (the row is logged), not "TDK cannot be reached".
    assert!(st.lookup("kalem", d).is_none());
    assert!(st.lookup("defter", d).is_none());
    // The live cache still answers under it.
    st.remember("kalem", d, &[json!({"madde":"kalem"})]);
    assert_eq!(st.lookup("kalem", d).unwrap().records.len(), 1);
}

#[test]
fn live_answers_are_sorted_into_found_not_found_blocked_unreachable_and_errors() {
    assert_eq!(
        reply_records(br#"[{"madde":"kalem"}]"#),
        Ok(vec![json!({"madde":"kalem"})])
    );
    assert_eq!(reply_records(b"[]"), Ok(vec![]));
    // The old endpoints' not-found shape: not in this dictionary.
    assert_eq!(
        reply_records(r#"{"error":"Sonuç bulunamadı"}"#.as_bytes()),
        Ok(vec![])
    );
    for bad in [&b"<html>502 Bad Gateway</html>"[..], b"{}", b"[1]", b"null"] {
        assert!(matches!(reply_records(bad), Err(LiveError::Answer(_))));
    }
    let transport = ureq::get("http://127.0.0.1:9/").call();
    assert!(matches!(
        classify(transport),
        Err(LiveError::Unreachable(_))
    ));
    let status = |code: u16, body: &str| {
        let r = ureq::Response::new(code, "x", body).unwrap();
        ureq::Error::Status(code, r)
    };
    assert_eq!(classify(Err(status(429, ""))), Err(LiveError::Blocked));
    assert_eq!(classify(Err(status(404, r#"{"error":"yok"}"#))), Ok(vec![]));
    assert_eq!(
        classify(Err(status(404, "<html>Not Found</html>"))),
        Err(LiveError::Answer("HTTP 404".into()))
    );
    assert_eq!(
        classify(Err(status(500, r#"{"error":"x"}"#))),
        Err(LiveError::Answer("HTTP 500".into()))
    );
    let ok = ureq::Response::new(200, "OK", r#"{"error":"Sonuç bulunamadı"}"#).unwrap();
    assert_eq!(classify(Ok(ok)), Ok(vec![]));
    let html = ureq::Response::new(200, "OK", "<html></html>").unwrap();
    assert!(matches!(classify(Ok(html)), Err(LiveError::Answer(_))));
    assert_eq!(LiveError::Blocked.to_string(), "HTTP 429");
}

#[test]
fn the_seed_token_table_finds_what_the_scan_finds() {
    let f = Fixture::new("seed-tokens");
    let d = Dict::Ads;
    for (head, search) in [
        ("eli kalem tutmak", "eli kalem tutmak"),
        ("bukalemun gibi", "bukalemun gibi olmak"),
        ("kâğıt kalem", "kağıt kalem"),
        ("kalemi kırmak", "kalemi kırmak"),
    ] {
        f.seed(d, head, Some(search), json!([{"sozum": head}]));
    }
    f.seed(Dict::Kisi, "Kalem", Some("kalem"), json!([{"ad": "Kalem"}]));
    let scan = Store::open(&f.0);
    let mut indexed = Store::open(&f.0);
    let mut index = Index::load(&f.0.join("ozel.sqlite")).unwrap();
    indexed.set_tokens(index.take_tokens().unwrap());
    assert!(index.take_tokens().is_none());
    for (word, d) in [
        ("kalem", d),
        ("Kalem", d),
        ("kalem tutmak", d),
        ("kâğıt kalem", d),
        ("bukalemun", d),
        ("kalemi", d),
        ("kale", d),
        ("yok", d),
        ("kalem", Dict::Kisi),
    ] {
        let records = |st: &Store| st.lookup(word, d).map(|a| a.records);
        assert_eq!(records(&scan), records(&indexed), "{word}");
    }
    assert_eq!(indexed.lookup("kalem", d).unwrap().records.len(), 2);
    assert!(indexed.lookup("kale", d).is_none());
}

#[test]
fn the_live_cache_drops_expired_negatives_and_keeps_the_newest_rows() {
    let f = Fixture::new("prune");
    // Not through `Store::open`, whose own pruning worker could run in the middle of this.
    let c = Connection::open(f.0.join("live-cache.sqlite")).unwrap();
    c.execute_batch(&format!(
        "CREATE TABLE ozel_live(word TEXT, dictionary TEXT, status TEXT, json TEXT,
           fetched TEXT, PRIMARY KEY(word, dictionary));
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {})
         INSERT INTO ozel_live SELECT 'w' || i, 'ds', 'ok', '[]',
           datetime('now', '-' || i || ' minutes') FROM n;
         INSERT INTO ozel_live VALUES ('eski', 'ads', 'notfound', '[]', datetime('now', '-2 days'));
         INSERT INTO ozel_live VALUES ('yeni', 'ads', 'notfound', '[]', datetime('now'));",
        CACHE_ROWS + 10
    ))
    .unwrap();
    let path = f.0.join("live-cache.sqlite");
    assert_eq!(prune_cache(&path).unwrap(), 1 + 11);
    let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM ozel_live"), CACHE_ROWS);
    assert_eq!(
        count("SELECT COUNT(*) FROM ozel_live WHERE word = 'eski'"),
        0
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM ozel_live WHERE word = 'yeni'"),
        1
    );
    assert_eq!(count("SELECT COUNT(*) FROM ozel_live WHERE word = 'w1'"), 1);
    assert_eq!(
        count(&format!(
            "SELECT COUNT(*) FROM ozel_live WHERE word = 'w{}'",
            CACHE_ROWS + 10
        )),
        0
    );
    assert_eq!(prune_cache(&path).unwrap(), 0);
}

#[test]
fn a_stored_answer_unpacks_only_up_to_the_cap() {
    let pack = |len: usize| {
        let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
        z.write_all(&vec![b' '; len]).unwrap();
        z.finish().unwrap()
    };
    assert_eq!(crate::dict::inflate(&pack(1000)).unwrap().len(), 1000);
    assert!(crate::dict::inflate(&pack((MAX_REPLY + 1) as usize)).is_none());
    assert!(crate::dict::inflate(b"not zlib").is_none());
}

#[test]
fn the_three_new_dictionaries_have_ids_bits_and_live_urls() {
    for (d, id) in [(Dict::Bati, "bati"), (Dict::Ls, "ls"), (Dict::Hts, "hts")] {
        assert_eq!(d.id(), id);
        assert_eq!(Dict::from_id(id), Some(d));
        assert_ne!(Dict::DEFAULT & d.bit(), 0, "{d:?} is shown by default");
        assert_eq!(
            recent(&recent_key("kitap", Scope::One(d))),
            ("kitap", Scope::One(d))
        );
    }
    assert_eq!(
        live_url("Pastör", Dict::Bati),
        "https://api.sozluk.gov.tr/bati?ara=past%C3%B6r&searchType=web"
    );
    assert_eq!(
        live_url("kitap", Dict::Hts),
        "https://api.sozluk.gov.tr/hts?ara=kitap&searchType=web"
    );
    // Every dictionary has its own bit, and the ten older ones kept theirs.
    let all = Dict::ALL.iter().fold(0u16, |m, d| {
        assert_eq!(m & d.bit(), 0, "{d:?}");
        m | d.bit()
    });
    assert_eq!(all, (1 << 13) - 1);
    assert_eq!(Dict::Kisi.bit(), 1 << 9);
    assert_eq!(Dict::DEFAULT, 8191 & !Dict::Osmanlica.bit());
    assert_eq!(dictionaries(Scope::Other, Dict::DEFAULT).count(), 12);
}

#[test]
fn a_mask_from_ten_dictionaries_gets_the_new_ones_only_if_all_ten_were_on() {
    let new = Dict::Bati.bit() | Dict::Ls.bit() | Dict::Hts.bit();
    assert_eq!(Dict::upgrade(1023, 10), 8191, "all ten on: all thirteen on");
    assert_eq!(
        Dict::upgrade(959, 10),
        959,
        "the old default keeps them off"
    );
    let chosen = 1023 & !Dict::Kisi.bit();
    assert_eq!(Dict::upgrade(chosen, 10), chosen, "a choice is kept");
    assert_eq!(Dict::upgrade(0, 10), 0);
    for mask in [0, chosen, 8191, Dict::DEFAULT & !new] {
        assert_eq!(Dict::upgrade(mask, 13), mask, "a 13-bit mask is as saved");
    }
}

#[test]
fn offline_rows_of_the_new_dictionaries_are_read_and_suggested() {
    let f = Fixture::new("new-dicts");
    let hts = json!([{"sozluk_id":"lugati-naci","sozluk_ad":"Lügat-i Naci","madde":"kitap",
                      "anlam":"Yazılı yaprak","column_order":["osmanlica"],"osmanlica":"كتاب"}]);
    f.snapshot("kitap", Dict::Hts, hts.clone(), "2026-12-14 10:00:00");
    f.snapshot("kitap", Dict::Ls, json!([]), "2026-12-14 10:00:00");
    let st = Store::open(&f.0);
    assert_eq!(
        st.lookup("kitap", Dict::Hts).unwrap().records,
        hts.as_array().unwrap().clone()
    );
    assert!(st.lookup("kitap", Dict::Ls).unwrap().records.is_empty());
    assert!(st.lookup("kitap", Dict::Bati).is_none(), "asks TDK");
    assert_eq!(
        st.preview("kitap", Dict::Hts).as_deref(),
        Some("Yazılı yaprak")
    );
    let ix = Index::load(&f.0.join("ozel.sqlite")).unwrap();
    let found: Vec<_> = ix
        .search("kit", Scope::One(Dict::Hts), Dict::DEFAULT)
        .collect();
    assert_eq!(found, vec![("kitap", Some(Dict::Hts))]);
}

#[test]
fn bati_shows_the_meaning_and_its_source_language() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let e = render(
        Dict::Bati,
        &json!({"kelime_id":1,"sozcuk":"pastör","kistdil":"Fr.","dilacik":"pasteor",
                "anlam":"<p>Süt vb.ni <i>pastörize</i> etmek için kullanılan araç.</p>"}),
    );
    assert_eq!(e.head, "pastör");
    assert!(e.source.is_empty());
    assert_eq!(
        lines(&e),
        [
            ("", "Süt vb.ni pastörize etmek için kullanılan araç.", false),
            ("Köken", "Fr. pasteor", false),
        ]
    );
    let bare = render(
        Dict::Bati,
        &json!({"sozcuk":"x","kistdil":null,"dilacik":""}),
    );
    assert!(bare.lines.is_empty());
}

#[test]
fn lehce_and_tarihi_entries_name_their_source_dictionary() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let ls = render(
        Dict::Ls,
        &json!({"sozluk_id":"tatarca","sozluk_ad":"Türkçe-Tatarca Sözlük","writer":"",
                "year":null,"column_order":[],"madde":"kitap","anlam":"китап"}),
    );
    assert_eq!(ls.head, "kitap");
    assert_eq!(ls.source, "Türkçe-Tatarca Sözlük");
    assert_eq!(lines(&ls), [("", "китап", false)]);

    let hts = render(
        Dict::Hts,
        &json!({"sozluk_id":"lugati-naci","sozluk_ad":"Lügat-i Naci","writer":"Muallim Naci",
                "year":1891,"column_order":["osmanlica","madde","anlam"],"madde":"kitap",
                "anlam":"Yazılmış <b>şey</b>","osmanlica":"كتاب"}),
    );
    assert_eq!(hts.source, "Lügat-i Naci (Muallim Naci, 1891)");
    assert_eq!(
        lines(&hts),
        [("", "Yazılmış şey", false), ("Osmanlıca", "كتاب", false)]
    );
    // The field list may come as text; an unknown field keeps its own name.
    for order in [json!("[\"osmanlica\",\"not\"]"), json!("osmanlica, not")] {
        let e = render(
            Dict::Hts,
            &json!({"sozluk_ad":"S","madde":"m","column_order":order,"osmanlica":"o","not":"n"}),
        );
        assert_eq!(lines(&e), [("Osmanlıca", "o", false), ("not", "n", false)]);
    }
    let empty = render(
        Dict::Ls,
        &json!({"madde":null,"anlam":null,"column_order":null}),
    );
    assert!(empty.head.is_empty() && empty.source.is_empty() && empty.lines.is_empty());
}

#[test]
fn lehce_and_tarihi_entries_read_other_headword_keys_float_years_and_repeated_fields() {
    let _lang = crate::lang::hold(crate::lang::Lang::Tr);
    let e = render(
        Dict::Hts,
        &json!({"sozluk_ad":"Lügat-i Naci","writer":"Muallim Naci","year":1891.0,
                "column_order":["osmanlica","osmanlica","kelime"],"kelime":"kitap",
                "anlam":"Yazılmış şey","osmanlica":"كتاب"}),
    );
    assert_eq!(e.head, "kitap");
    assert_eq!(e.source, "Lügat-i Naci (Muallim Naci, 1891)");
    assert_eq!(
        lines(&e),
        [("", "Yazılmış şey", false), ("Osmanlıca", "كتاب", false)]
    );
    // A Lehçe field that happens to match the headword is still shown.
    let ls = render(
        Dict::Ls,
        &json!({"sozluk_ad":"S","madde":"kitap","column_order":["turkce"],"turkce":"kitap"}),
    );
    assert_eq!(lines(&ls), [("Türkçe", "kitap", false)]);
    let year = render(Dict::Ls, &json!({"sozluk_ad":"S","year":"1999"}));
    assert_eq!(year.source, "S (1999)");
    let odd = render(Dict::Ls, &json!({"sozluk_ad":"S","year":1999.5}));
    assert_eq!(odd.source, "S (1999.5)");
}
