"""Make a small, offline Öbür sözlükler demo profile. No network or user settings."""

import argparse
import hashlib
import json
import re
import shutil
import sqlite3
import zlib
from pathlib import Path


DICT = [
    "ads", "koken-bilgisi", "etms", "ds", "yeni-derleme", "ts",
    "osmanlica", "lehceler", "bilim-sanat", "kisi-ad", "bati", "ls", "hts",
]
DATE = "2026-11-30 09:00:00"


def raw(rows):
    return json.dumps(rows, ensure_ascii=False)


def packed(rows):
    return zlib.compress(raw(rows).encode())


def sha(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def coverage(dir_, written=None):
    path = dir_ / "ozel.sqlite"
    with sqlite3.connect(path.resolve().as_uri() + "?mode=ro&immutable=1", uri=True) as db:
        note = {
            "sha256": sha(path),
            "entries": db.execute("SELECT count(*) FROM ozel WHERE status='ok'").fetchone()[0],
            "words_cached": db.execute("SELECT count(DISTINCT word) FROM ozel").fetchone()[0],
            "words_total": db.execute("SELECT count(*) FROM ozel_words").fetchone()[0],
            "seed": dict(db.execute("SELECT dictionary, count(*) FROM ozel_seed GROUP BY dictionary")),
            "written": written or db.execute("SELECT max(fetched) FROM ozel").fetchone()[0] or "",
        }
    (dir_ / "ozel-snapshot.json").write_text(raw(note), encoding="utf-8")


def build(profile, sample=None):
    dest = profile / "sozluk"
    dest.mkdir(parents=True, exist_ok=False)
    words = ["kalem", "ḳalemtıraş", "akım", "havaalanı", "hala", "kâğıt"]
    meanings = [
        ("Yazma, çizme vb. işlerde kullanılan çeşitli biçimlerde araç", "Kâğıt, kalem, mürekkep, hepsi masanın üstündedir."),
        ("Resmî kuruluşlarda yazı işlerinin görüldüğü yer", "Kalemindeki odacıya aylığını kırdırırmış."),
        ("Yontma işlerinde kullanılan ucu sivri veya keskin araç", "Taşçı kalemi."),
        ("Bir listede, bir hesapta sıra ile yazılmış maddelerden her biri", "Beş kalem ilaç."),
    ]
    # The dictionary as the app reads it (`gtsy.sqlite`); the answers are in the old `/gts` shape,
    # which the app's parser reads too.
    gts = sqlite3.connect(dest / "gtsy.sqlite")
    with gts:
        gts.execute("CREATE TABLE gtsy(word TEXT PRIMARY KEY, status TEXT, data BLOB, fetched TEXT)")
        gts.execute("INSERT INTO gtsy VALUES (?,?,?,?)", (
            "kalem", "ok", packed([{
                "madde": "kalem", "lisan": "Arapça ḳalem", "telaffuz": "Arapça ḳalem",
                "anlamlarListe": [{"anlam": a, "orneklerListe": [{"ornek": example}],
                                  **({"ozelliklerListe": [{"tam_adi": "isim"}]} if i == 0 else {})}
                                 for i, (a, example) in enumerate(meanings)],
                "birlesikler": "kalem açacağı, kalem aşısı, kalem efendisi, kalem işi, kalem kutusu, kalem pil",
            }]), DATE,
        ))
        for word in words[1:]:
            answer = [] if word == "ḳalemtıraş" else [{"madde": word, "anlamlarListe": [
                {"anlam": {"akım": "Akma işi.", "havaalanı": "Uçakların kalkıp indiği yer.",
                           "hala": "Babanın kız kardeşi.", "kâğıt": "Yazı yazmaya yarayan yaprak."}[word]},
            ]}]
            gts.execute("INSERT INTO gtsy VALUES (?,?,?,?)",
                        (word, "ok" if answer else "notfound", packed(answer), DATE))
        gts.execute("INSERT INTO gtsy VALUES (?,?,?,?)", ("defter", "ok", packed([{
            "madde": "defter", "anlamlarListe": [{"anlam": "Yazı yazmak için bir araya getirilmiş kâğıt yaprakları."}],
        }]), DATE))
        gts.execute("INSERT INTO gtsy VALUES (?,?,?,?)", ("cetvel", "ok", packed([{
            "madde": "cetvel", "anlamlarListe": [{"anlam": "Düz çizgi çizmeye yarayan araç."}],
        }]), DATE))
        gts.execute("INSERT INTO gtsy VALUES (?,?,?,?)", ("Işıl", "notfound", packed([]), DATE))
    gts.close()
    (dest / "gtsy-snapshot.json").write_text(raw({
        "sha256": sha(dest / "gtsy.sqlite"),
        "newest_fetch": DATE,
        "complete": True,
    }), encoding="utf-8")

    if sample is not None:
        # The sample has no status.json. For the demo only, derive matching metadata from
        # the copied database. Never open the original with write access.
        shutil.copyfile(sample, dest / "ozel.sqlite")
        coverage(dest)
        return

    db = sqlite3.connect(dest / "ozel.sqlite")
    with db:
        db.executescript("""
            CREATE TABLE ozel(word TEXT, dictionary TEXT, status TEXT, data BLOB, fetched TEXT,
                              PRIMARY KEY(word,dictionary));
            CREATE TABLE ozel_seed(dictionary TEXT, headword TEXT, search_text TEXT, data TEXT, fetched TEXT);
            CREATE TABLE ozel_words(word TEXT PRIMARY KEY);
        """)
        sayings = [
            ("âlim unutmuş, kalem unutmamış", "İnsan ne kadar bilgili olursa olsun her şeyi aklında tutamayacağı için unutulmaması istenilen şey mutlaka yazılmalıdır."),
            ("eli kalem tutmak", "1) yazı yazmayı bilmek; 2) düşündüğünü güzel bir anlatımla yazmak"),
            ("kaleme almak", "bir konuyu yazı durumuna getirmek, yazıyla anlatmak."),
            ("kaleminden kan damlamak", "1) yazıları acı ve dokunaklı olmak; 2) etkili yazmak"),
            ("kalemiyle yaşamak (geçinmek)", "geçimini yazılarıyla sağlamak."),
            ("bir kalem geçmek", "boş vermek, bir an için göz ardı etmek"),
            ("(herhangi bir nitelikte) kalemi olmak", "herhangi bir nitelikte yazı yazabilmek"),
            ("kâğıt kaleme sarılmak", "hemen yazmaya başlamak"),
            ("kalem açmak", "kalemin ucunu yontup kullanılabilecek bir duruma getirmek."),
            ("kalem kırmak", "hâkimin kalemini kırması."),
            ("(üstüne) kalem çekmek", "gereksiz olduğunu belirtmek için üstünü çizmek."),
            ("kaleme gelmek", "yazılabilmek veya anlatılabilmek"),
            ("kaleme (kaleme kâğıda) sarılmak", "hemen yazmaya başlamak"),
            ("kaleminden çıkmak", "herhangi biri tarafından yazılmak"),
            ("kalem oynatmak", "yazı yazmak (örnek kayıt)."),
            ("kalem tutmak", "yazı yazmak (örnek kayıt)."),
        ]
        ads = [{"sozum": saying, "anlami": meaning, "turu2": "Deyim" if i else "Atasözü", "anahtar": "kalem"}
               for i, (saying, meaning) in enumerate(sayings)]
        rows = {
            ("kalem", "ads"): ads + [{"sozum": "bukalemun gibi renkten renge girmek"}],
            ("kalem", "koken-bilgisi"): [{"madde": "kalem", "koken": "Arapça ḳalem", "anlam": "<b>Yazı aracı.</b>"}],
            ("kalem", "etms"): [{"madde": "kalem", "anlam1": "Yazı yazmaya yarayan araç.", "aciklama": "<p>Örnek açıklama.</p><p>Arapça ḳalem.</p>"}],
            ("kalem", "osmanlica"): [{"madde": "قلم", "turkce": "kalem", "anlam": "Yazı aracı."}],
            ("kalem", "ds"): [{"madde": "kalem", "anlam": a, "sehir": f"<b>{place}</b>", "eser_ad": "Derleme Sözlüğü"}
                              for a, place in [("Aşı sürgünü.", "Konya"), ("İnce dal.", "Bolu"), ("Sap.", "Bursa")]],
            ("ḳalemtıraş", "koken-bilgisi"): [{"madde": "ḳalemtıraş", "anlam": "Kalem açmaya yarayan alet."}],
            ("ḳalemtıraş", "etms"): [{"madde": "ḳalemtıraş", "anlam1": "Kalem yontmaya yarayan araç."}],
            ("ḳalemtıraş", "osmanlica"): [{"madde": "قلمتراش", "turkce": "ḳalemtıraş", "anlam": "Kalem yontan bıçak."}],
            ("ḳalemtıraş", "ds"): [{"madde": "ḳalemtıraş", "anlam": "Kalem açacağı."}],
            ("akım", "bilim-sanat"): [{"sozcuk": "akım", "anlam": "Yüklerin devinimi.", "sozluk_ad": "Fizik", "ingiliz": "current"}],
            ("havaalanı", "lehceler"): [{"asil": "havaalanı", "turkce": "havaalanı", "azerice1": "hava limanı", "tatarca1": "һава аланы"}],
            ("hala", "yeni-derleme"): [{"madde_basi": "hala", "anlam": "Babanın kız kardeşi.", "derleme_yeri": "Örnek yer"}],
            ("kâğıt", "ts"): [{"kelime": "kâğıt", "tarama": [{"kelime": "kâğıt", "anlam": "Yazılı yaprak.", "cilt": 4, "resim": None}]}],
            ("akım", "bati"): [{"kelime_id": 1, "sozcuk": "akım", "kistdil": "Fr.", "dilacik": "courant", "anlam": "<i>Örnek kayıt.</i>"}],
            ("kalem", "ls"): [{"sozluk_id": "tatarca", "sozluk_ad": "Türkçe-Tatarca Sözlük", "writer": "", "year": None,
                               "column_order": [], "madde": "kalem", "anlam": "каләм"}],
            ("kalem", "hts"): [{"sozluk_id": "lugati-naci", "sozluk_ad": "Lügat-i Naci", "writer": "Muallim Naci", "year": 1891,
                                "column_order": ["osmanlica"], "madde": "kalem", "anlam": "Yazı aracı (örnek kayıt).",
                                "osmanlica": "قلم"}],
        }
        for word in words:
            for dictionary in DICT:
                entries = rows.get((word, dictionary), [])
                db.execute("INSERT INTO ozel VALUES (?,?,?,?,?)", (
                    word, dictionary, "ok" if entries else "notfound", packed(entries), DATE,
                ))
        for entry in ads:
            folded = entry["sozum"].translate(str.maketrans("Iİ", "ıi")).lower().translate(str.maketrans("âîûô", "aiuo"))
            folded = re.sub(r"[^a-zçğıöşü]+", " ", folded).strip()
            db.execute("INSERT INTO ozel_seed VALUES (?,?,?,?,'seed 2017-01-01')",
                       ("ads", entry["sozum"], folded, raw([entry])))
        db.execute("INSERT INTO ozel_seed VALUES (?,?,?,?,'seed 2017-01-01')", (
            "kisi-ad", "Işıl", "ışıl", raw([{"ad": "Işıl", "cins": 2, "soyleyis": None,
                                             "anlamlar": [{"koken": "Türkçe", "anlam": "Parıltı", "cins": 2}]}]),
        ))
        db.executemany("INSERT INTO ozel_words VALUES (?)", [(w,) for w in sorted(set(
            words + ["Işıl", "kalem balığı", "قلم"] + [e["sozum"] for e in ads]
        ))])
    db.close()
    coverage(dest, DATE)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", type=Path, help="temporary LOCALAPPDATA root; its sozluk directory must not exist")
    parser.add_argument("--sample", type=Path, help="copy this real ozel.sqlite into the temporary profile")
    args = parser.parse_args()
    build(args.profile, args.sample)
