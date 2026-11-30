"""The audit must reject a changed note, not just a changed note count."""

import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1] / 'tools'
sys.path.insert(0, str(TOOLS))
SPEC = importlib.util.spec_from_file_location('history_gate', TOOLS / 'history-gate.py')
G = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(G)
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


if __name__ == '__main__':
    unittest.main()
