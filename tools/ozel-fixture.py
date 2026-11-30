"""Make a small, offline Öbür sözlükler demo profile. No network or user settings."""

import argparse
import hashlib
import json
import sqlite3
import zlib
from pathlib import Path


DICT = [
    "ads", "koken-bilgisi", "etms", "ds", "yeni-derleme", "ts",
    "osmanlica", "lehceler", "bilim-sanat", "kisi-ad",
]
DATE = "2026-11-30 09:00:00"


def raw(rows):
    return json.dumps(rows, ensure_ascii=False)


def packed(rows):
    return zlib.compress(raw(rows).encode())


def build(profile):
    dest = profile / "sozluk"
    dest.mkdir(parents=True, exist_ok=False)
    words = ["kalem", "ḳalemtıraş", "akım", "havaalanı", "hala", "kâğıt"]
    meanings = [
        ("Yazma, çizme vb. işlerde kullanılan çeşitli biçimlerde araç", "Kâğıt, kalem, mürekkep, hepsi masanın üstündedir."),
        ("Resmî kuruluşlarda yazı işlerinin görüldüğü yer", "Kalemindeki odacıya aylığını kırdırırmış."),
        ("Yontma işlerinde kullanılan ucu sivri veya keskin araç", "Taşçı kalemi."),
        ("Bir listede, bir hesapta sıra ile yazılmış maddelerden her biri", "Beş kalem ilaç."),
    ]
    gts = sqlite3.connect(dest / "gts.sqlite")
    with gts:
        gts.execute("CREATE TABLE gts(word TEXT PRIMARY KEY, status TEXT, data BLOB, fetched TEXT)")
        gts.execute("INSERT INTO gts VALUES (?,?,?,?)", (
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
            gts.execute("INSERT INTO gts VALUES (?,?,?,?)",
                        (word, "ok" if answer else "notfound", packed(answer), DATE))
        gts.execute("INSERT INTO gts VALUES (?,?,?,?)", ("defter", "ok", packed([{
            "madde": "defter", "anlamlarListe": [{"anlam": "Yazı yazmak için bir araya getirilmiş kâğıt yaprakları."}],
        }]), DATE))
    gts.close()
    (dest / "gts-snapshot.json").write_text(raw({
        "sha256": hashlib.sha256((dest / "gts.sqlite").read_bytes()).hexdigest(),
        "written": DATE,
    }), encoding="utf-8")

    db = sqlite3.connect(dest / "ozel.sqlite")
    with db:
        db.executescript("""
            CREATE TABLE ozel(word TEXT, dictionary TEXT, status TEXT, data BLOB, fetched TEXT,
                              PRIMARY KEY(word,dictionary));
            CREATE TABLE ozel_seed(dictionary, headword, search_text, data, fetched);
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
        }
        for word in words:
            for dictionary in DICT:
                entries = rows.get((word, dictionary), [])
                db.execute("INSERT INTO ozel VALUES (?,?,?,?,?)", (
                    word, dictionary, "ok" if entries else "notfound", packed(entries), DATE,
                ))
        for entry in ads:
            db.execute("INSERT INTO ozel_seed VALUES (?,?,?,?,'seed 2017-01-01')",
                       ("ads", entry["sozum"], entry["anahtar"], raw([entry])))
        db.execute("INSERT INTO ozel_seed VALUES (?,?,?,?,'seed 2017-01-01')", (
            "kisi-ad", "Işıl", "Işıl", raw([{"ad": "Işıl", "cins": 2, "soyleyis": None,
                                            "anlamlar": [{"koken": "Türkçe", "anlam": "Parıltı", "cins": 2}]}]),
        ))
    db.close()
    (dest / "ozel-snapshot.json").write_text(raw({
        "sha256": hashlib.sha256((dest / "ozel.sqlite").read_bytes()).hexdigest(),
        "entries": sum(map(len, rows.values())) + len(ads) + 1,
        "written": DATE,
    }), encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", type=Path, help="temporary LOCALAPPDATA root; its sozluk directory must not exist")
    build(parser.parse_args().profile)
