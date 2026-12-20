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
                    ("Düğmenin geçtiği delik.", "", "Belirtilmemiş"),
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
    // TDK gives no word type: none is shown.
    assert_eq!(e.search_words("düğme delik", None, 5)[0].kind, "");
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
fn a_word_that_only_points_to_another_is_shown_beside_it() {
    let dir = temp("names");
    let gtsy = sample_gtsy(&dir);
    let points: serde_json::Value = serde_json::json!([{"madde": "kuyruk acısı korkusu", "ozelMi": false,
        "anlamlarListe": [{"anlam": "", "orneklerListe": [], "ozelliklerListe": [],
            "sozcukTuru": "isim", "anlamEsAnlam": [], "anlamKarsitAnlam": [],
            "anlamReferans": [{"hedef_madde": "klostrofobi"}]}]}]);
    let es = parse(&points.to_string()).unwrap();
    assert_eq!(es[0].meanings[0].targets, ["klostrofobi"]);
    Connection::open(&gtsy)
        .unwrap()
        .execute(
            "INSERT INTO gtsy VALUES ('kuyruk acısı korkusu', 'ok', ?1, '2026-12-20')",
            params![zlib(&points.to_string())],
        )
        .unwrap();
    let out = dir.join(FILE);
    build(&gtsy, &out).unwrap();
    let e = Engine::open(&out).unwrap();
    let got = e.search_words("kapalı yer", None, 1);
    assert_eq!(got[0].word, "klostrofobi");
    assert_eq!(got[0].names, "kuyruk acısı korkusu");
    assert_eq!(e.search_words("kemik doku", None, 1)[0].names, "");
}

#[test]
fn the_models_answer_is_read_back_in_its_order() {
    let (_dir, e) = built("found");
    let docs = e.docs().unwrap();
    assert_eq!(docs.len(), e.meanings);
    let id = |w: &str| docs.iter().find(|d| d.word == w).unwrap().id;
    let got = e.found(&[id("klostrofobi"), id("Ankara"), -1, id("agorafobi")]);
    assert_eq!(words_of(&got), ["klostrofobi", "Ankara", "agorafobi"]);
    assert_eq!(got[1].kind, "özel isim");
}

/// The search on a full dictionary and a real model, its time and what it finds: `SOZLUK_BENCH_GTSY`
/// (a `gtsy.sqlite`) and `SOZLUK_BENCH_MODEL` (data folders a model was downloaded to, as in `PATH`).
/// `cargo test --release bench_reverse -- --ignored --nocapture`.
#[test]
#[ignore = "needs the dictionary and a downloaded model"]
fn bench_reverse() {
    use std::time::Instant;
    let gtsy = std::env::var("SOZLUK_BENCH_GTSY").expect("SOZLUK_BENCH_GTSY");
    let models = std::env::var_os("SOZLUK_BENCH_MODEL").expect("SOZLUK_BENCH_MODEL");
    let dir = temp("bench");
    let out = dir.join(FILE);
    let t = Instant::now();
    let n = build(Path::new(&gtsy), &out).unwrap();
    let size = std::fs::metadata(&out).unwrap().len() >> 20;
    println!("build: {n} meanings in {:?}, {size} MB", t.elapsed());
    for model in std::env::split_paths(&models) {
        let with = files::installed(&model).expect("a whole model");
        println!("{}", model.display());
        bench_model(&out, with);
    }
}

/// What a person's copy does, from nothing: the dictionary and then each model are downloaded by the
/// app's own code, and the model searched with; the second model takes the first one's place. Uses
/// the network (the `anlamdan` job of `ci.yml`, run by hand). With `SOZLUK_TEST_DATA` it works in that
/// folder and leaves the dictionary, the index and the second model there, for the app to be tried.
#[test]
#[ignore = "downloads the dictionary and both models"]
fn the_published_models_download_and_search() {
    use std::sync::atomic::AtomicBool;
    let keep = std::env::var_os("SOZLUK_TEST_DATA").map(PathBuf::from);
    let data = keep.clone().unwrap_or_else(|| temp("published"));
    std::fs::create_dir_all(&data).unwrap();
    let said = std::cell::RefCell::new(None);
    crate::download::run(&data, &|e| {
        *said.borrow_mut() = Some(e);
        true
    })
    .unwrap();
    println!("dictionary: {:?}", said.borrow());
    crate::download::install_extra_pending(&data, &crate::download::GTSY);
    let out = data.join(FILE);
    let n = build(&data.join("gtsy.sqlite"), &out).unwrap();
    println!("{n} meanings");
    for (size, s) in files::SIZES.iter().enumerate() {
        let last = std::cell::RefCell::new(None);
        let t = std::time::Instant::now();
        files::run(&data, size, &AtomicBool::new(true), &|e| {
            *last.borrow_mut() = Some(e);
            true
        });
        assert_eq!(*last.borrow(), Some(files::Event::Done), "{}", s.key);
        println!("{} downloaded in {:?}", s.key, t.elapsed());
        files::clean(&data);
        let with = files::installed(&data).expect("the model just downloaded");
        assert_eq!(with.size, size);
        bench_model(&out, with);
        let kept = std::fs::read_dir(files::dir(&data)).unwrap().count();
        assert!((4..=5).contains(&kept), "{kept} files");
    }
    if keep.is_some() {
        return;
    }
    files::remove(&data).unwrap();
    assert!(files::installed(&data).is_none());
    let _ = std::fs::remove_dir_all(&data);
}

fn bench_model(index: &Path, with: files::Installed) {
    use std::time::{Duration, Instant};
    let e = Engine::open(index).unwrap();
    let t = Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    let brain = worker::Brain::start(index.to_path_buf(), with, move |s| {
        let _ = tx.send(s);
    });
    let wait = Duration::from_secs(300);
    match rx.recv_timeout(wait) {
        Ok(worker::Said::Ready) => {}
        other => panic!("the model did not start: {other:?}"),
    }
    println!("model ready in {:?}", t.elapsed());
    // Descriptions in words of their own, not the dictionary's, and the words that fit.
    let queries: Vec<(&str, Vec<&str>)> = include_str!("../../tests/fixtures/anlamdan.tsv")
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(q, a)| (q, a.split('|').collect()))
        .collect();
    let mut hits = 0;
    for (id, (q, want)) in (1..).zip(&queries) {
        let t = Instant::now();
        assert!(brain.ask(id, q, None, 30));
        let (got, ids) = loop {
            match rx.recv_timeout(wait) {
                Ok(worker::Said::Found(got, ids)) => break (got, ids),
                // Meanings newer than the pack have their vectors now.
                Ok(worker::Said::Ready) => {}
                other => panic!("no answer to {q:?}: {other:?}"),
            }
        };
        let took = t.elapsed();
        assert_eq!(got, id);
        let found = e.found(&ids);
        let first = words_of(&found[..found.len().min(10)]);
        hits += usize::from(first.iter().any(|w| want.contains(w)));
        println!("{q}\t{}\t{took:?}", first.join(" | "));
    }
    println!("{hits} of {} in the first ten", queries.len());
    // 32 (small) and 36 (medium) when the files were made.
    assert!(hits >= 30, "{hits}");
}
