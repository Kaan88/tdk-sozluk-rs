"""Offline builder regressions. Run: python -X utf8 -m unittest discover -s tests."""

import importlib.util
from contextlib import closing
import io
import json
from pathlib import Path
import sqlite3
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location('build_history', ROOT / 'tools/build-history.py')
B = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(B)


def page(word, *glosses):
    return B.parse_page((f'<table id="hor-minimalist-a"><thead><b>{word}</b></thead>'
                         + ''.join(f'<tr><td>{i}. <i>isim</i>{x}</td></tr>'
                                   for i, x in enumerate(glosses, 1)) + '</table>').encode())


class HistoryBuilder(unittest.TestCase):
    def test_homographs_and_senses_are_sorted(self):
        def e(id_, kac, *ms):
            return dict(madde='al', madde_id=str(id_), kac=str(kac),
                        anlamlarListe=[dict(anlam=t, anlam_sira=str(i)) for i, t in ms])

        raw = json.dumps([e(21, 2, (1, 'Aldatma, düzen, tuzak, hile')),
                          e(57, 1, (2, 'Yüze sürülen pembe düzgün, allık'),
                            (1, 'Kanın rengi, kızıl, kırmızı'))]).encode()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'copy.tar.gz'
            with tarfile.open(path, 'w:gz') as tar:
                member = tarfile.TarInfo('gts.json')
                member.size = len(raw)
                tar.addfile(member, io.BytesIO(raw))
            self.assertEqual(B.read_gts(path)['al'], [
                'Kanın rengi, kızıl, kırmızı', 'Yüze sürülen pembe düzgün, allık', 'Aldatma, düzen, tuzak, hile'])

    def test_cleaning_preserves_letters_and_correct_radical(self):
        self.assertEqual(B.clean_gloss('  <i>tkz.</i>  Flört etmeye hazır olan,\x05  kolayca flört edebilen'),
                         'tkz. Flört etmeye hazır olan, kolayca flört edebilen')
        self.assertEqual(B.clean_gloss('343   `sahiplik`'), '► “sahiplik”')
        self.assertNotEqual(B.plain('şura'), B.plain('sura'))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / '2007.sqlite'
            with closing(sqlite3.connect(path)) as db:
                with db:
                    db.executescript('CREATE TABLE WORDMULT(WORD_ID, MULT_NO, HEAD_MULT);'
                                     'CREATE TABLE SENSES(WORD_ID, MULT_NO, SENSE_NO, MEANING);')
                    db.execute("INSERT INTO WORDMULT VALUES ('5','0','kök işareti')")
                    db.execute("INSERT INTO SENSES VALUES ('5','0','1',?)", [B.ROOT_2007])
            result = B.clean_gloss(B.read_2007(path)['kök işareti'][0])
        self.assertNotIn('\x8d', result)
        for text in ('⁴√81', '²√a', '³√a'):
            self.assertIn(text, result)

    def test_2007_idiom_of_another_word_is_not_a_headwords_own_gloss(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / '2007.sqlite'
            with closing(sqlite3.connect(path)) as db:
                with db:
                    db.executescript('CREATE TABLE WORDMULT(WORD_ID, MULT_NO, HEAD_MULT);'
                                     'CREATE TABLE SENSES(WORD_ID, MULT_NO, SENSE_NO, MEANING);')
                    rows = [('43534', '12', 'sağlı sollu', 'her iki yandan'),
                            ('43625', '0', 'sağlı sollu', 'Sağda ve solda olan'),
                            ('57800', '9', 'yüz kere', 'pek çok kez, tekar tekrar, defalarca'),
                            ('75840', '0', 'yüz kere', 'Pek çok, tekrar tekrar, çok kez, defalarca'),
                            ('99', '3', 'yalnız deyim', 'yalnızca bir deyim')]
                    for n, (wid, mult, w, meaning) in enumerate(rows):
                        db.execute('INSERT INTO WORDMULT VALUES (?,?,?)', (wid, mult, w))
                        db.execute('INSERT INTO SENSES VALUES (?,?,?,?)', (wid, mult, '1', meaning))
            read = B.read_2007(path)
        self.assertEqual(read['sağlı sollu'], ['Sağda ve solda olan'])
        self.assertEqual(read['yüz kere'], ['Pek çok, tekrar tekrar, çok kez, defalarca'])
        # A word that only exists as another word's idiom keeps that gloss.
        self.assertEqual(read['yalnız deyim'], ['yalnızca bir deyim'])

    def test_page_validation_and_copy_versions(self):
        old = 'Omurları birbirine birleştiren ana madde'
        new = 'Omurlar arasındaki kıkırdak doku'
        copies = [('2007', {'disk': [old, 'Kaset']}),
                  ('2019-06-06', {'disk': [new, old]}),
                  ('2024-03-29', {'disk': [new + '.', old]})]
        pages = [('disk', '2016-04-20', page('disk (I)', old)),
                 ('disk', '2016-04-21', page('disk', old) | page('Disk', new)),
                 ('disk', '2016-04-22', page('Disk', new)),
                 ('disk', '2024-03-30', page('disk', old)),
                 ('disk', '2017-04-20', page('disk', new))]
        sightings = list(B.sighting_rows(copies, pages))
        # A page with the word in two cases ("disk (I)", "Disk (II)") is evidence for each of them.
        self.assertEqual([(w, d, json.loads(m), p) for w, d, m, p in sightings],
                         [('disk', '2016-04-20', [old], 1), ('disk', '2016-04-21', [old], 1),
                          ('Disk', '2016-04-21', [new], 0), ('Disk', '2016-04-22', [new], 0),
                          ('disk', '2017-04-20', [new], 0)])
        sightings = [s for s in sightings if s[0] == 'disk']
        a, b = sqlite3.connect(':memory:'), sqlite3.connect(':memory:')
        B.write_history(a, copies, [])
        B.write_history(b, copies, [], sightings)
        vs = b.execute('SELECT * FROM versions ORDER BY first').fetchall()
        self.assertEqual(vs, a.execute('SELECT * FROM versions ORDER BY first').fetchall())
        self.assertEqual(vs[-1][1:4], ('2019-06-06', '2024-03-29', 'copy 2019,copy 2024'))
        self.assertEqual(json.loads(vs[-1][4]), [new, old])

    def test_a_page_of_the_word_in_other_cases_counts_and_another_words_does_not(self):
        self.assertEqual(B.page_words('disk', page('disk (I)', 'a') | page('Disk (II)', 'b')), ['disk', 'Disk'])
        self.assertEqual(B.page_words('hala', page('hâlâ', 'a')), ['hâlâ'])
        self.assertEqual(B.page_words('disk', page('disk', 'a') | page('disket', 'b')), [])
        self.assertEqual(B.page_words('disk', {}), [])
        self.assertEqual(B.page_words('disk', {'disk': []}), [])

    def test_a_form_never_spans_a_copy_without_the_word(self):
        # The app reads a copy date no form covers as a copy that lacked the word (meta copies).
        gloss = ['Başlangıç']
        copies = [('2007', {'abece': gloss}), ('2019-06-06', {}), ('2023-07-23', {'abece': gloss}),
                  ('2024-03-29', {'abece': gloss})]
        rows = [r[1:4] for r in B.version_rows(copies)]
        self.assertEqual(rows, [('2007', '2007', 'copy 2007'),
                                ('2023-07-23', '2024-03-29', 'copy 2023,copy 2024')])
        out = sqlite3.connect(':memory:')
        B.write_history(out, copies, [])
        self.assertEqual(out.execute("SELECT value FROM meta WHERE key = 'copies'").fetchone()[0],
                         '2007, 2019-06-06, 2023-07-23, 2024-03-29')

    def test_laubali_page_and_list_evidence_only_narrows(self):
        old, new = 'lâubalî', 'laubali'
        gloss = 'Saygısız, çekinmesi olmayan'
        copies = [('2007', {old: [gloss]}), ('2019-06-06', {new: [gloss]}),
                  ('2024-03-29', {new: [gloss]})]
        rows = list(B.sighting_rows(copies, [
            (old, '2013-01-01', page(old, gloss)), (new, '2016-02-01', page(new, gloss)),
        ]))
        self.assertEqual(list(B.spelling_rows(copies)), [(old, new, '2007', '2019-06-06')])
        expected = [(old, new, '2013-01-01', '2016-02-01')]
        self.assertEqual(list(B.spelling_rows(copies, rows)), expected)
        # Missing from one list cannot decide existence, bounds, or pairing.
        lists = [('2015-01-01', set()), ('2020-01-01', {new}), ('2021-01-01', set())]
        self.assertEqual(list(B.spelling_rows(copies, rows, lists)), expected)
        # Positive contradictory list evidence can't move the bracket outward or delete a pair.
        self.assertEqual(list(B.spelling_rows(copies, rows, [('2020-01-01', {old})])),
                         list(B.spelling_rows(copies)))

    def test_spelling_rejection_checks_edges_and_capitalization(self):
        for a, b in [('-inti', 'inti'), ('-ın-', 'In'), ('-v', 'V'), ('-se', 'se'), ('-dü', 'dü'),
                     ('-tırt', 'tırt'), ('ahlât', 'Ahlat'), ('göl başı', 'Gölbaşı'), ('-çak', 'çak')]:
            with self.subTest(old=a, new=b):
                self.assertIsNotNone(B.spelling_rejection(a, b, ['Eş anlam'], ['Eş anlam']))
        self.assertIsNone(B.spelling_rejection('çâk', 'çak', ['Yırtık'], ['Yırtık']))
        self.assertIsNotNone(B.spelling_rejection('u borusu', 'U borusu', ['X'], ['Y']))
        self.assertIsNone(B.spelling_rejection('u borusu', 'U borusu', ['► U borusu'], ['Boru']))


if __name__ == '__main__':
    unittest.main()
