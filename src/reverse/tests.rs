use super::*;
use std::io::Write;
use std::path::PathBuf;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sozluk-reverse-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn zlib(s: &str) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(s.as_bytes()).unwrap();
    e.finish().unwrap()
}

/// An entry in `/gts-yeni`'s shape: (meaning, example, word type).
fn entry(word: &str, proper: bool, meanings: &[(&str, &str, &str)]) -> String {
    let ms: Vec<serde_json::Value> = meanings
        .iter()
        .map(|(text, example, kind)| {
            serde_json::json!({
                "anlam": text,
                "orneklerListe": if example.is_empty() { serde_json::json!([]) }
                    else { serde_json::json!([{"ornek": example, "yazar": []}]) },
                "ozelliklerListe": [{"tam_adi": kind}],
                "sozcukTuru": kind,
                "anlamEsAnlam": [], "anlamKarsitAnlam": [], "anlamReferans": []
            })
        })
        .collect();
    serde_json::json!([{"madde": word, "ozelMi": proper, "anlamlarListe": ms}]).to_string()
}

/// A small `gtsy.sqlite`: real fixtures and a few words written for the test.
fn sample_gtsy(dir: &Path) -> PathBuf {
    let path = dir.join("gtsy.sqlite");
    let c = Connection::open(&path).unwrap();
    c.execute_batch(
        "CREATE TABLE gtsy(word TEXT PRIMARY KEY, status TEXT, data BLOB, fetched TEXT)",
    )
    .unwrap();
    let fixture = |n: &str| {
        std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(n),
        )
        .unwrap()
    };
    let rows = [
        ("iyi", fixture("gts-yeni-iyi.json")),
        ("güzel", fixture("gts-yeni-guzel.json")),
        (
            "agorafobi",
            entry(
                "agorafobi",
                false,
                &[(
                    "Açık ve kalabalık yerlerde bulunmaktan duyulan aşırı korku.",
                    "",
                    "isim",
                )],
            ),
        ),
        (
            "klostrofobi",
            entry(
                "klostrofobi",
                false,
                &[(
                    "Kapalı yerlerde kalma korkusu.",
                    "Asansöre binemez, klostrofobisi var.",
                    "isim",
                )],
            ),
        ),
        (
            "ilik",
            entry(
                "ilik",
                false,
                &[
                    ("Kemiklerin içini dolduran yumuşak doku.", "", "isim"),
                    ("Ilık, ne sıcak ne soğuk.", "", "sıfat"),
                ],
            ),
        ),
        (
            "Ankara",
            entry(
                "Ankara",
                true,
                &[("Türkiye'nin başkenti olan şehir.", "", "isim")],
            ),
        ),
    ];
    for (w, json) in rows {
        c.execute(
            "INSERT INTO gtsy VALUES (?1, 'ok', ?2, '2026-12-20')",
            params![w, zlib(&json)],
        )
        .unwrap();
    }
    c.execute(
        "INSERT INTO gtsy VALUES ('yok', 'notfound', NULL, '2026-12-20')",
        [],
    )
    .unwrap();
    path
}

fn built(name: &str) -> (PathBuf, Engine) {
    let dir = temp(name);
    let gtsy = sample_gtsy(&dir);
    let out = dir.join(FILE);
    let n = build(&gtsy, &out).unwrap();
    assert!(n >= 8, "{n} meanings");
    let e = Engine::open(&out).unwrap();
    assert_eq!(e.meanings, n);
    assert_eq!(Some(e.source.clone()), source_key(&gtsy));
    (dir, e)
}

fn words_of(fs: &[Found]) -> Vec<&str> {
    fs.iter().map(|f| f.word.as_str()).collect()
}

#[test]
fn words_are_turkish_lower_case_without_stopwords_and_stems_are_five_folded_letters() {
    assert_eq!(
        words("İçinde KORKU ve 12 kemiklerin, bir yer"),
        ["içinde", "korku", "kemiklerin", "yer"]
    );
    assert_eq!(stem("kemiklerin"), "kemik");
    assert_eq!(stem("Köpeğin"), "kopeg");
    assert_eq!(stem("göz"), "goz");
    // `şu` says nothing; `su` is water.
    assert_eq!(words("şu su"), ["su"]);
}

#[test]
fn a_description_finds_the_word_whose_meaning_shares_its_words() {
    let (_dir, e) = built("words");
    // Endings differ from the meaning's ("yerler", "korku").
    let got = e.search_words("kalabalık yerlerden korkmak", None, 5);
    assert_eq!(got[0].word, "agorafobi");
    assert!(got[0].text.contains("kalabalık"));
    // An example counts too, less than a meaning.
    assert_eq!(
        words_of(&e.search_words("asansör", None, 5)),
        ["klostrofobi"]
    );
    // Folded letters: typed without Turkish letters.
    assert_eq!(e.search_words("kemik doku", None, 5)[0].word, "ilik");
    assert_eq!(e.search_words("kemik doku", None, 5)[0].kind, "isim");
    // A word is listed once, with its best meaning.
    let korku = e.search_words("korku", None, 10);
    assert_eq!(
        korku.iter().filter(|f| f.word == "klostrofobi").count(),
        1,
        "{korku:?}"
    );
    // Nothing to look for.
    assert!(e.search_words("ve bir", None, 5).is_empty());
    // Quotes and operators typed in the description are words, not FTS5 syntax.
    assert_eq!(
        e.search_words("\"kemik\" AND * (doku", None, 5)[0].word,
        "ilik"
    );
    assert!(e.search_words("zzzzqq", None, 5).is_empty());
}

#[test]
fn a_search_can_keep_one_word_type() {
    let (_dir, e) = built("kinds");
    assert_eq!(
        words_of(&e.search_words("ne sıcak ne soğuk", Some("sıfat"), 5)),
        ["ilik"]
    );
    assert!(e.search_words("kemik doku", Some("sıfat"), 5).is_empty());
    assert_eq!(
        words_of(&e.search_words("başkent şehir", Some("özel isim"), 5)),
        ["Ankara"]
    );
}

#[test]
fn an_index_of_another_version_or_none_does_not_open_and_a_build_replaces_the_file() {
    let (dir, e) = built("versions");
    drop(e);
    let path = dir.join(FILE);
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE meta SET value = '0' WHERE key = 'version'", [])
        .unwrap();
    assert!(Engine::open(&path).is_none());
    assert!(Engine::open(&dir.join("none.sqlite")).is_none());
    build(&dir.join("gtsy.sqlite"), &path).unwrap();
    assert!(Engine::open(&path).is_some());
    assert!(build(&dir.join("missing.sqlite"), &dir.join("x.sqlite")).is_err());
}

#[test]
fn rankings_merge_by_reciprocal_rank() {
    let f = |w: &str| Found {
        word: w.into(),
        kind: String::new(),
        text: String::new(),
    };
    let a = vec![f("a"), f("b"), f("c")];
    let b = vec![f("c"), f("d"), f("b")];
    // b and c are in both; c is first in one, b second and third.
    assert_eq!(
        words_of(&merge(&[a.clone(), b.clone()], 10)),
        ["c", "b", "a", "d"]
    );
    assert_eq!(words_of(&merge(&[a, b], 2)), ["c", "b"]);
    assert!(merge(&[], 5).is_empty());
}

/// A vectors file of these words.
fn vectors_file(dim: usize, rows: &[(&str, Vec<f32>)]) -> Vec<u8> {
    let mut b = MAGIC.to_vec();
    b.extend((dim as u32).to_le_bytes());
    b.extend((rows.len() as u32).to_le_bytes());
    for (name, _) in rows {
        b.extend((name.len() as u16).to_le_bytes());
        b.extend(name.as_bytes());
    }
    let mut scales = Vec::new();
    for (_, v) in rows {
        let m = v.iter().fold(0.0_f32, |m, x| m.max(x.abs())).max(1e-9);
        scales.push(m / 127.0);
        b.extend(v.iter().map(|x| (x / m * 127.0).round() as i8 as u8));
    }
    for s in scales {
        b.extend(s.to_le_bytes());
    }
    b
}

#[test]
fn vectors_read_and_a_text_is_the_mean_of_its_words() {
    let file = vectors_file(
        3,
        &[
            ("korku", vec![1.0, 0.0, 0.0]),
            ("~kalab", vec![0.0, 1.0, 0.0]),
            ("yer", vec![0.0, 0.0, 2.0]),
        ],
    );
    let v = Vectors::parse(&file).unwrap();
    assert_eq!(v.dim, 3);
    // `kalabalık` by its stem; `yer` scaled; unknown words left out.
    let e = v.embed("korku kalabalık yer bilinmeyen").unwrap();
    let r = 1.0 / 6.0_f32.sqrt();
    for (a, b) in e.iter().zip([r, r, 2.0 * r]) {
        assert!((a - b).abs() < 0.01, "{e:?}");
    }
    assert!(v.embed("bilinmeyen").is_none());
    // Broken files.
    assert!(Vectors::parse(b"nothing").is_err());
    assert!(Vectors::parse(&file[..file.len() - 1]).is_err());
    let mut longer = file.clone();
    longer.push(0);
    assert!(Vectors::parse(&longer).is_err());
}

#[test]
fn meaning_vectors_find_a_word_by_other_words_and_merge_with_the_index() {
    let (_dir, e) = built("semantic");
    // "dehşet" never occurs in a meaning; its vector is korku's.
    let fear = vec![1.0, 0.0, 0.0, 0.0];
    let place = vec![0.0, 1.0, 0.0, 0.0];
    let closed = vec![0.0, 0.0, 1.0, 0.0];
    let file = vectors_file(
        4,
        &[
            ("dehşet", fear.clone()),
            ("~korku", fear.clone()),
            ("~yerle", place.clone()),
            ("~acik", vec![0.0, 0.5, 0.0, 0.0]),
            ("~kalab", vec![0.0, 0.7, 0.0, 0.0]),
            ("~kapal", closed.clone()),
            ("kapalı", closed),
            ("~kemik", vec![0.0, 0.0, 0.0, 1.0]),
        ],
    );
    let sem = Semantic::new(&e, Vectors::parse(&file).unwrap());
    assert!(sem.size() > 0);
    // Words alone find nothing for "dehşet"; the vectors find both fears.
    assert!(e.search_words("dehşet", None, 5).is_empty());
    let got = sem.search("dehşet kalabalık açık", None, 5);
    assert_eq!(got[0].word, "agorafobi", "{got:?}");
    assert!(words_of(&got).contains(&"klostrofobi"));
    // Kept to a word type.
    assert!(sem.search("dehşet", Some("sıfat"), 5).is_empty());
    // Merged: the index's and the vectors' agree on klostrofobi for "kapalı dehşet".
    let both = search(&e, Some(&sem), "kapalı dehşet", None, 5);
    assert_eq!(both[0].word, "klostrofobi", "{both:?}");
    // Without vectors, the index alone.
    assert_eq!(
        words_of(&search(&e, None, "kapalı yer", None, 1)),
        ["klostrofobi"]
    );
}

/// Timings on a full dictionary: `SOZLUK_BENCH_GTSY` (a `gtsy.sqlite`) and, optionally,
/// `SOZLUK_BENCH_VECTORS` (a vectors file). `cargo test --release bench_reverse -- --ignored
/// --nocapture`.
#[test]
#[ignore]
fn bench_reverse() {
    use std::time::Instant;
    let Ok(gtsy) = std::env::var("SOZLUK_BENCH_GTSY") else {
        return;
    };
    let dir = temp("bench");
    let out = dir.join(FILE);
    let t = Instant::now();
    let n = build(Path::new(&gtsy), &out).unwrap();
    let size = std::fs::metadata(&out).unwrap().len();
    println!(
        "build: {n} meanings in {:?}, {} MB",
        t.elapsed(),
        size >> 20
    );
    let e = Engine::open(&out).unwrap();
    let show = |got: &[Found]| {
        let first: Vec<&str> = got.iter().take(10).map(|f| f.word.as_str()).collect();
        println!("      {}", first.join(" | "));
    };
    // Descriptions in words of their own, not the dictionary's.
    let queries = [
        "açık yerde duyulan korku",
        "kemik içindeki yumuşak doku",
        "su",
        "denizde yaşayan büyük memeli hayvan",
        "kitap okumayı çok seven kişi",
        "yağmurdan sonra gökyüzünde çıkan renkli kuşak",
        "başkasının acısına üzülmek",
        "uyuyamama hastalığı",
        "parasını harcamayı sevmeyen kimse",
        "yıldızları inceleyen bilim insanı",
        "eşi ölmüş kadın",
        "aynı anlama gelen sözcük",
        "gece uyurken gezen",
        "bir işi sürekli ertelemek",
        "kendini beğenmiş",
        "iki ülke arasındaki çizgi",
    ];
    for q in queries {
        let t = Instant::now();
        let got = e.search_words(q, None, 30);
        println!("words {q:?}: {} in {:?}", got.len(), t.elapsed());
        show(&got);
    }
    if let Ok(v) = std::env::var("SOZLUK_BENCH_VECTORS") {
        let t = Instant::now();
        let vectors = Vectors::read(Path::new(&v)).unwrap();
        println!("vectors read in {:?}", t.elapsed());
        let t = Instant::now();
        let sem = Semantic::new(&e, vectors);
        println!(
            "meaning vectors in {:?}, {} MB held",
            t.elapsed(),
            sem.size() >> 20
        );
        for q in queries {
            let t = Instant::now();
            let got = search(&e, Some(&sem), q, None, 30);
            println!("both {q:?}: {} in {:?}", got.len(), t.elapsed());
            show(&got);
        }
    }
}
