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
             CREATE TABLE ozel_seed(dictionary, headword, search_text, data, fetched);",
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
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn published_positive_and_negative_then_seed_then_live_and_expiry() {
    let f = Fixture::new("order");
    let a = Dict::Ads;
    let st = Store::open(&f.0);
    let get = |word, d| st.lookup(word, d).unwrap().unwrap();
    let live = json!([{"sozum":"kalem tutmak","anlami":"live"}]);
    assert!(st.lookup("kalem", a).unwrap().is_none());
    st.remember("KALEM", a, live.as_array().unwrap());
    assert_eq!(get("kalem", a).records[0]["anlami"], "live");
    f.seed(
        a,
        "eli kalem tutmak",
        None,
        json!([{"sozum":"eli kalem tutmak","anlami":"seed"}]),
    );
    f.seed(
        a,
        "bukalemun gibi",
        Some("bukalemun gibi olmak"),
        json!([{"sozum":"bukalemun gibi olmak"}]),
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
    assert_eq!(published.records.len(), 1);
    assert_eq!(published.records[0]["anlami"], "published");

    f.seed(Dict::Kisi, "Âlim", Some("kâğıt"), json!([{"ad":"Âlim"}]));
    assert_eq!(get("kağıt", Dict::Kisi).records[0]["ad"], "Âlim");
    f.seed(Dict::Ds, "kalem", Some("kalem"), json!([{"madde":"kalem"}]));
    assert!(
        st.lookup("kalem", Dict::Ds).unwrap().is_none(),
        "no seed for DS"
    );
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
    assert!(st.lookup("kalem", Dict::Ds).unwrap().is_none());
    assert!(st.cached("kalem", a).is_some(), "positive is not expired");
}

#[test]
fn whole_words_use_turkish_case_and_circumflexes_without_losing_boundaries() {
    let has = |text, word| contains_key(text, &match_key(word));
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
    ] {
        assert!(has(text, word), "{text}: {word}");
    }
    for (text, word) in [
        ("ipek", "Ipek"),
        ("IŞIL", "işil"),
        ("bukalemun", "kalem"),
        ("kalemler", "kalem"),
        ("kalem2", "kalem"),
        ("kalem_çiz", "kalem"),
        ("u\u{308}", "u"),
        ("kağıt", ""),
    ] {
        assert!(!has(text, word), "{text}: {word}");
    }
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
    let ix = Index::load(&f.0.join("ozel.sqlite")).unwrap();
    let mask = Dict::DEFAULT;
    let collect = |scope| {
        ix.search("KALEM", scope, mask)
            .map(|(w, _)| w)
            .collect::<Vec<_>>()
    };
    assert_eq!(collect(Scope::All), ["kalem", "kaleme almak"]);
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
        &["a", "örnek", "yer", "k"],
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
        &["a", "b", "x\ny\nz"],
    );
    let table = test(
        Dict::Lehceler,
        json!({"asil":"ev","turkce":"<b>konut</b>","azerice1":"ev","azerice3":"<b>əv</b>","kazakca1":null,"tatarca4":"йорт"}),
        "ev",
        Group::Other,
        &["konut"],
    );
    assert_eq!(
        table
            .iter()
            .map(|l| (l.label.as_str(), l.text.as_str()))
            .collect::<Vec<_>>(),
        [("Azerbaycanca", "ev, əv"), ("Tatarca", "йорт")]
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
        json!({"kelime":"ev","koken":"<i>Eski Türkçe</i>","seskod":14}),
        "ev",
        Group::Other,
        &["Eski Türkçe"],
    );
    test(
        Dict::Osmanlica,
        json!({"madde":"قلم","turkce":"kalem","aciklama":"yazı &#x131;"}),
        "قلم",
        Group::Other,
        &["yazı ı", "kalem"],
    );
    assert_eq!(render(Dict::Koken, &json!({"seskod":14})).audio, "14");
}
