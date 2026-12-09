"""Extract the round-two sample's small, verbatim JSON test fixture. No network."""

import argparse
import json
import sqlite3
import zlib
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("sample", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()
source = args.sample.resolve()
if args.output.resolve() == source:
    parser.error("the sample must never be overwritten")

with sqlite3.connect(source.as_uri() + "?mode=ro&immutable=1", uri=True) as db:
    answers = [
        {"word": word, "dictionary": d, "status": status, "fetched": date,
         "data": json.loads(zlib.decompress(data))}
        for word, d, status, data, date in db.execute(
            "SELECT word,dictionary,status,data,fetched FROM ozel ORDER BY word,dictionary")
    ]
    seeds = [
        {"dictionary": d, "headword": w, "search_text": s, "data": json.loads(data)}
        for d, w, s, data in db.execute("""
            SELECT dictionary,headword,search_text,data FROM ozel_seed
            WHERE headword IN ('âlim unutmuş, kalem unutmamış', 'kâğıt kaleme sarılmak',
                               'bukalemun gibi renkten renge girmek', 'kalem oynatmak',
                               '(bir yere) parmak basmak', 'Işıl', 'İpek', 'Deniz')
            ORDER BY dictionary,headword,rowid""")
    ]
    words = [word for (word,) in db.execute("""
        SELECT word FROM ozel_words WHERE word IN ('Deniz', 'kalem', 'kalem balığı', 'elma',
                                                  'قلم', 'aḳṣā اَقْصٰى')
        ORDER BY word""")]

fixture = {"answers": answers, "seeds": seeds, "words": words}
args.output.write_text(json.dumps(fixture, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
