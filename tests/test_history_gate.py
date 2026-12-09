"""The audit must reject a changed note, not just a changed note count."""

import importlib.util
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import sys
import tempfile
import unittest
import zlib

TOOLS = Path(__file__).resolve().parents[1] / 'tools'
sys.path.insert(0, str(TOOLS))
SPEC = importlib.util.spec_from_file_location('history_gate', TOOLS / 'history-gate.py')
G = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(G)
legacy = G.legacy
sys.path.pop(0)


class HistoryGate(unittest.TestCase):
    def compare(self, **changes):
        note = {'kind': 'reworded', 'lo': '2007', 'hi': '2019-06-06', 'label': None,
                'senses': [{'entry': 1, 'number': 3, 'old': ['2007', 'Omurları birbirine birleştiren ana madde']}]}
        row = {'word': 'disk', 'entries': [], 'fetched': '2026-11-29', 'notes': [note], 'visible': [note]}
        revised = row | {'notes': [note | changes], 'visible': [note | changes]}
        with tempfile.TemporaryDirectory() as tmp:
            before, after = (Path(tmp) / n for n in ('before.jsonl', 'after.jsonl'))
            for path, r in ((before, row), (after, revised)):
                path.write_text(json.dumps(r) + '\n', encoding='utf-8')
            return G.evidence_diff(before, after)

    def test_containment_is_how_a_split_is_recognised(self):
        old = ['Hain olma durumu veya haince davranış']
        self.assertTrue(G.contained('Haince davranış', old, 'hainlik'))
        # The headword's own stem alone is no containment (öğretmenlik).
        self.assertFalse(G.contained('Öğretmen olma durumu', ['Öğretmenin görevi'], 'öğretmenlik'))
        self.assertFalse(G.contained('Çok farklı bir şey anlatır', old, 'hainlik'))

    def test_a_leading_marker_is_not_a_shared_word(self):
        self.assertTrue(G.contained('Soba geç ısıtmak', ['(tencere, soba vb. için) Güç ısınarak geç pişirmek'], 'sağırlaşmak')
                        is False)
        self.assertEqual(G.core("(ya'lnız) Sadece"), 'Sadece')

    def test_added_and_undecided_samples_need_more_than_one_sense(self):
        one, two = ('w', {}, [('w', ['a'])]), ('v', {}, [('v', ['a', 'b'])])
        pops = {'added': [one, two], 'undecided': [one], 'reworded': [one], 'removed': [one]}
        self.assertEqual(G.sample_pool(pops, 'added'), [two])
        self.assertEqual(G.sample_pool(pops, 'undecided'), [])
        self.assertEqual(G.sample_pool(pops, 'reworded'), [])
        self.assertEqual(G.sample_pool(pops, 'removed'), pops.get('removed'))

    def test_only_inward_dates_are_accepted(self):
        self.assertEqual(self.compare(lo='2013-01-01', hi='2016-01-01'), {
            ('notes', 'reworded'): 1, ('visible', 'reworded'): 1})
        for dates in ({'lo': '2006'}, {'hi': '2020'}, {'hi': ''}, {'lo': '2018', 'hi': '2017'}):
            with self.subTest(dates=dates), self.assertRaises(ValueError):
                self.compare(**dates)

    def test_same_count_does_not_hide_payload_change(self):
        for edit in ({'kind': 'added'}, {'label': 'disk 1'}, {'senses': [{'entry': 1, 'number': 2, 'old': None}]}):
            with self.subTest(edit=edit), self.assertRaises(ValueError):
                self.compare(**edit)

    def test_check_1_fails_when_the_dump_reads_another_file_or_skips_words(self):
        with tempfile.TemporaryDirectory() as tmp:
            gtsy, gts = Path(tmp) / 'gtsy.sqlite', Path(tmp) / 'gts.sqlite'
            answer = zlib.compress(json.dumps([{'madde': 'x'}]).encode())
            for path, table, rows in ((gtsy, 'gtsy', [('al', 'ok', answer, '2026-12-01'),
                                                      ('el', 'notfound', None, '2026-12-01')]),
                                      (gts, 'gts', [('al', 'ok', answer, '2026-11-01'),
                                                    ('el', 'ok', answer, '2026-11-02'),
                                                    ('ol', 'ok', zlib.compress(b'[]'), '2026-11-03')])):
                with closing(sqlite3.connect(path)) as c:
                    c.execute(f'CREATE TABLE {table}(word TEXT PRIMARY KEY, status TEXT, data BLOB, fetched TEXT)')
                    c.executemany(f'INSERT INTO {table} VALUES (?,?,?,?)', rows)
                    c.commit()
            expected = G.answers(gtsy, gts)
            self.assertEqual(expected, {'al': ('gtsy', '2026-12-01'), 'el': ('gts', '2026-11-02')})
            self.assertEqual(G.coverage(expected, dict(expected)), (set(), set(), set()))
            # The old table read where the app reads the new one; a word left out.
            self.assertEqual(G.coverage(expected, {'al': ('gts', '2026-11-01')}), ({'el'}, set(), {'al'}))
            # Without gts.sqlite (a client deletes it once gtsy is complete), el has no answer.
            self.assertEqual(G.answers(gtsy, None), {'al': ('gtsy', '2026-12-01')})

    def test_check_4_finds_a_copy_reading_no_reviewed_class_explains(self):
        def form(word, sources, texts, first='2007', last='2007'):
            return legacy.Form(word, first, last, sources, json.dumps(texts))
        old = [form('w', 'copy 2007', ['Bir <i>şey</i>', 'Öteki'])]
        self.assertEqual(G.reading_change(old, [form('w', 'copy 2007', ['Bir şey', 'Öteki'])]), 'cleaning')
        self.assertEqual(G.reading_change(old, [form('w', 'copy 2007', ['Öteki', 'Bir şey'])]),
                         'edition ordering')
        self.assertEqual(G.reading_change(old, [form('w', 'copy 2007', ['Bambaşka', 'Öteki'])]), 'UNEXPLAINED')
        self.assertEqual(G.reading_change(old, [form('w', 'copy 2019', ['Bir <i>şey</i>', 'Öteki'])]),
                         'UNEXPLAINED')
        two = [form('w', 'copy 2007,copy 2019', ['A'], last='2019-06-06')]
        split = [form('w', 'copy 2007', ['A']), form('w', 'copy 2019', ['A'], '2019-06-06', '2019-06-06')]
        self.assertEqual(G.reading_change(two, split), 'grouping')
        ali = 'Kişi adı olarak aşağıdaki deyimlerde geçer'
        self.assertEqual(G.reading_change([form('Ali', 'copy 2007', [ali])],
                                          [form('Ali', 'copy 2007', ['Kişi adı olarak şu deyimlerde geçer: x ("y")'])]),
                         'Ali repair')

    def test_check_8_finds_the_form_before_under_an_old_spelling(self):
        with closing(sqlite3.connect(':memory:')) as c:
            c.executescript('CREATE TABLE versions(word, first, last, sources, meanings);'
                            'CREATE TABLE spellings(old, new, last_old, first_new);')
            c.executemany('INSERT INTO versions VALUES (?,?,?,?,?)', [
                ('yeşilbiber', '2007', '2007', 'copy 2007', json.dumps(['Biberin yeşil olanı, dolmalık'])),
                ('yeşil biber', '2019-06-06', '2024-03-29', 'copy 2019,copy 2024',
                 json.dumps(['Biberin yeşil olanı', 'Dolmalık biber'])),
            ])
            c.execute("INSERT INTO spellings VALUES ('yeşilbiber', 'yeşil biber', '2007', '2019-06-06')")
            archive = legacy.Archive(c)
        before = G.form_before(archive, 'yeşil biber', set(), '2007')
        self.assertEqual(before.word, 'yeşilbiber')
        self.assertTrue(G.contained('Biberin yeşil olanı', before.texts, 'yeşil biber'))
        self.assertIsNone(G.form_before(archive, 'yeşil biber', set(), '2006'))


if __name__ == '__main__':
    unittest.main()
