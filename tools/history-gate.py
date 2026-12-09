"""Offline release gate and corpus comparison. See README.md for inputs and usage."""

import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from functools import lru_cache
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import random
import re
import shutil
import sqlite3
import subprocess
import sys
import zlib

import history_legacy as legacy

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location('build_history', ROOT / 'tools/build-history.py')
B = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(B)
KINDS = ('added', 'undecided', 'redefined', 'reworded', 'removed', 'spelling')
# The kinds whose sample is drawn from entries with more than one sense: a lone sense then and now
# is the easy case, and the others are where the pairing can be wrong.
MULTI_SENSE = ('added', 'undecided', 'reworded')
SEED = 20261202
STOP = set('bir ve veya ile için olan olarak bu şey kimse gibi vb da de bk olma durumu işi biçimde'.split())
NOT_ADDED = {
    'madenî': [1], 'tanıtlanış': [1], 'köşeli ayraç': [1], 'barut rengi': [1], 'helecan': [1],
    'çalışkan': [1], 'disk': [3], 'konveyör': [1], 'güçlü': [3], 'kumral': [2], 'mayhoş': [2],
    'lastikçi': [2],
}
NO_REMOVAL = ['ehram', 'önel', 'bildirge', 'mirasçılık', 'Ay']
SPELL_YES = ['yeşil biber', 'yeşil fasulye', 'yeşil soğan', 'ek-fiil', 'hasır altı', 'ak zambak',
             'gök soğan', 'kükürtçiçeği', 'U borusu']
SPELL_NO = ['inti', 'In', 'V', 'se', 'dü', 'tırt', 'Ahlat', 'Gölbaşı']
UNCHANGED = ['ali', 'Ali', 'havaalanı', 'alfa', 'hâlâ']


def db(path):
    return sqlite3.connect(path.resolve().as_uri() + '?mode=ro', uri=True)


def build_dump():
    result = subprocess.run(['cargo', '+1.100.0', 'test', '--offline', '--no-run', '--bin', 'sozluk',
                             '--message-format=json'], check=True, cwd=ROOT, stdout=subprocess.PIPE)
    for line in result.stdout.splitlines():
        msg = json.loads(line)
        if msg.get('reason') == 'compiler-artifact' and msg['target']['name'] == 'sozluk' and msg.get('executable'):
            return msg['executable']
    raise RuntimeError('Cargo did not report the Sözlük test executable')


def dump(executable, dictionary, history, out, replaced=None):
    """Run the app's note code over every answer. `dictionary` is (gtsy, gts): the files as the app
    reads them, the new one first; either may be None (a client deletes gts.sqlite once gtsy is
    complete)."""
    gtsy, gts = dictionary
    env = dict(os.environ, SOZLUK_AUDIT_HISTORY=str(history.resolve()), SOZLUK_AUDIT_OUT=str(out.resolve()))
    env.pop('SOZLUK_AUDIT_GTSY', None)
    env.pop('SOZLUK_AUDIT_GTS', None)
    if gtsy:
        env['SOZLUK_AUDIT_GTSY'] = str(gtsy.resolve())
    if gts:
        env['SOZLUK_AUDIT_GTS'] = str(gts.resolve())
    if replaced:
        env['SOZLUK_AUDIT_DATA'] = str(replaced.resolve().parent)
    subprocess.run([executable, 'history::audit::dump_history', '--ignored', '--exact'],
                   check=True, cwd=ROOT, env=env)


def jsonl(path):
    with path.open(encoding='utf-8') as f:
        for line in f:
            yield json.loads(line)


def answers(gtsy, gts):
    """{word: (file, fetched)}: which file answers each word and its date, read here, apart from the
    app: gtsy.sqlite first, then gts.sqlite, the first whose row is 'ok' with entries."""
    out = {}
    for table, path in (('gtsy', gtsy), ('gts', gts)):
        if not path:
            continue
        with closing(db(path)) as c:
            for word, data, fetched in c.execute(f"SELECT word, data, fetched FROM {table} WHERE status = 'ok'"):
                if word in out:
                    continue
                try:
                    entries = json.loads(zlib.decompress(data))
                except (zlib.error, TypeError, ValueError):
                    continue
                if isinstance(entries, list) and entries:
                    out[word] = (table, fetched or '')
    return out


def dumped_answers(path):
    return {r['word']: (r.get('source'), r['observed']) for r in jsonl(path)}


def coverage(expected, dumped):
    """What the dump got wrong against the files: words left out or added, and words read from
    another file or dated otherwise than the app's lookup reads them."""
    missing = expected.keys() - dumped.keys()
    extra = dumped.keys() - expected.keys()
    other = {w for w in expected.keys() & dumped.keys() if expected[w] != dumped[w]}
    return missing, extra, other


def version_rows(conn):
    return conn.execute('SELECT word, first, last, sources, meanings FROM versions ORDER BY word, first, last').fetchall()


def evidence_diff(baseline, candidate):
    """No change to kind, payload, order, number, grouping or visibility, only inward dates."""
    changes = Counter()
    for row_a, row_b in zip(jsonl(baseline), jsonl(candidate), strict=True):
        if any(row_a[k] != row_b[k] for k in ('word', 'entries', 'fetched')):
            raise ValueError(f'Rust input changed at {row_a["word"]}')
        for field in ('notes', 'visible'):
            a, b = row_a[field], row_b[field]
            if len(a) != len(b):
                raise ValueError(f'{row_a["word"]}: {field} count changed')
            for x, y in zip(a, b):
                # Rendered text is allowed to change in the date expression; old_rows contains
                # an edition label (source of quote), not the narrowed date, and must stay put.
                # `missing` names the copies without the entry inside the dates, so it moves with them.
                skip = {'lo', 'hi', 'tr', 'en', 'missing'}
                if {k: v for k, v in x.items() if k not in skip} != {k: v for k, v in y.items() if k not in skip}:
                    raise ValueError(f'{row_a["word"]}: {field} payload changed: {x} → {y}')
                if x['kind'] == 'more':
                    continue
                lo, hi = x['lo'], x['hi']
                if y['hi'] and y['hi'] < y['lo']:
                    raise ValueError(f'{row_a["word"]}: {field} bracket inverted: {y}')
                if y['lo'] < lo or (hi and (not y['hi'] or y['hi'] > hi)):
                    raise ValueError(f'{row_a["word"]}: {field} bracket expanded: {x} → {y}')
                if (lo, hi) != (y['lo'], y['hi']):
                    changes[field, x['kind']] += 1
    return changes


def fixture_variant(baseline, dest, copies):
    # Fictional dates; real glosses. The fixture isn't a reconstruction of the Wayback archive.
    raw = [
        ('laubali', '2016-01-01', {'laubali': copies[1][1]['laubali']}),
        ('al', '2021-01-01', {'al': ['Kanın rengi, kızıl, kırmızı', 'Aldatma, düzen, tuzak, hile']}),
        ('al', '2022-01-01', {'al': ['► kırmızı', '► hile']}),
    ]
    rows = list(B.sighting_rows(copies, raw))
    lists = [('2015-02-01', {'lâubalî'}), ('2016-02-01', {'laubali'}), ('2017-02-01', set())]
    shutil.copyfile(baseline, dest)
    with closing(sqlite3.connect(dest)) as conn:
        conn.executemany('INSERT INTO sightings VALUES (?,?,?,?)', rows)
        conn.executemany('UPDATE spellings SET last_old=?, first_new=? WHERE old=? AND new=?',
                         [(lo, hi, old, new) for old, new, lo, hi in B.spelling_rows(copies, rows, lists)])
        conn.commit()


def checked_cases(rows, archive, fixture):
    """Headword regressions over the real live answers; each assertion has a named gate result."""
    def check(name, ok):
        return name, bool(ok)

    def for_head(head):
        return [(r, n) for r in rows.values() for n in r['notes']
                if any(r['entries'][s['entry'] - 1][0] == head for s in n.get('senses', ()))]

    def current(r, s):
        return r['entries'][s['entry'] - 1][1][s['number'] - 1]

    def after(head, gloss, old):
        return any(s['old'] and s['old'][1] == old and current(r, s) == gloss
                   for r, n in for_head(head) if n['kind'] == 'reworded' and n in r['visible']
                   for s in n['senses'])

    for w, numbers in NOT_ADDED.items():
        r = rows.get(w)
        yield check(f'{w}: senses {numbers} not added', r and not any(
            s['number'] in numbers for n in r['notes'] if n['kind'] == 'added' for s in n['senses']))
    ay = rows['ay']
    months = [(i, j) for i, (_, ms) in enumerate(ay['entries'], 1) for j, t in enumerate(ms, 1)
              if any(k in t.lower() for k in ('aylık', 'zaman dilimi', 'bölümünden', 'günlük', 'yılın'))]
    yield check('ay: month senses not added', months and not any(
        (s['entry'], s['number']) in months for n in ay['notes'] if n['kind'] == 'added' for s in n['senses']))
    for head, gloss, old in [('al', '► kırmızı', 'Kanın rengi, kızıl, kırmızı'),
                             ('al', '► hile', 'Aldatma, düzen, tuzak, hile'),
                             ('el', '► sahiplik', 'Sahiplik, mülkiyet'),
                             ('el', '► yabancı', 'Yakınların dışında kalan kimse, yabancı')]:
        yield check(f'{head}: {gloss} ← {old}', after(head, gloss, old))
    yield check('el: no “Aracı, vasıta”', all('Aracı, vasıta' not in json.dumps(n, ensure_ascii=False)
                                           for n in rows['el']['notes']))
    # kesim 4 shares one word (“zaman”) with “Kesme zamanı”, which pairs nothing any more: it is
    # told as added or rewritten, never as added alone and never with another gloss's quote.
    yield check('kesim: 4 undecided, not added', {n['kind'] for n in rows['kesim']['notes']
                for s in n.get('senses', ()) if s['number'] == 4} == {'undecided'})
    for w, old, number in [('ikibuçukluk', 'Top toplayıcı', 1)]:
        yield check(f'{w}: {old}', any(
            s['number'] == number and s['old'] and s['old'][1] == old
            and (w != 'ikibuçukluk' or 'top toplay' in current(rows[w], s).lower())
            for n in rows[w]['visible'] if n['kind'] == 'reworded' for s in n['senses']))
    kinds = {n['kind'] for n in rows['örgü']['notes'] for s in n.get('senses', ()) if s['number'] == 7}
    yield check('örgü: 7 added or undecided, not paired with network', kinds in ({'added'}, {'undecided'}))
    for w in NO_REMOVAL:
        present = [r for r in rows.values() if any(h == w for h, _ in r['entries'])]
        yield check(f'{w}: no removal', present and not any(n['kind'] == 'removed' for r in present for n in r['notes']))
    yield check('bazen: no note', rows['bazen']['notes'] == [])
    for w in UNCHANGED:
        # The earlier review compared old/quick for these, not “no note”. Lock in their actual
        # surviving sense claims; don't preserve the old app's false addition of “► yüce”.
        out = list(for_head(w))
        if w == 'alfa':
            ok = ({current(r, s) for r, n in out if n['kind'] == 'added' for s in n['senses']}
                  == {rows[w]['entries'][1][1][0], 'Helyum atomunun çekirdeği'}
                  and any(s['old'] and 'Kuzey Afrika' in s['old'][1] for _, n in out for s in n['senses']))
        elif w == 'ali':
            # Both modern pointers name old synonyms; “yüce” is already an older wording.
            # Lowercase ali need not get a meaning note at all. The proper name is tested below.
            lower_entry = next(ms for h, ms in rows[w]['entries'] if h == w)
            ok = not out and set(lower_entry) == {'► yüce', '► yüksek'} and any(
                n['kind'] == 'spelling' and n['old'] == 'âli' and n['new'] == 'ali' for n in rows[w]['notes'])
        else:
            snippets = {'Ali': 'Ali Cengiz oyunu', 'havaalanı': 'Uçakların kalkıp inmesi', 'hâlâ': 'Şimdiye kadar'}
            ok = len(out) == 1 and out[0][1]['kind'] == 'reworded' and any(
                s['old'] and snippets[w] in s['old'][1] for s in out[0][1]['senses'])
        yield check(f'{w}: reviewed continuity', ok)
    for w in SPELL_YES:
        yield check(f'{w}: spelling present', w in rows and any(n.get('new') == w for n in rows[w]['notes']))
    for w in SPELL_NO:
        yield check(f'{w}: no false spelling', not archive.spellings.get(w)
                    and not any(n.get('new') == w for r in rows.values() for n in r['notes']))
    yield check('çak: çâk but not -çak', {o for o, _ in archive.spellings['çak']} == {'çâk'}
                and {n['old'] for n in rows['çak']['notes'] if n['kind'] == 'spelling'} == {'çâk'})
    yield check('laubali: 2016 in page fixture', any(n['kind'] == 'spelling' and
                n['old'] == 'lâubalî' and n['hi'][:4] == '2016' for n in fixture['laubali']['notes']))
    # The removal itself is withheld since the 2023 form is one rewritten gloss; the cleaning is what is checked.
    yield check('müsait: copies hold no <i> in the flört gloss', not any(
        '<i>' in t for v in archive.forms['müsait'] for t in v.texts) and any(
        'Flört etmeye' in t for v in archive.forms['müsait'] for t in v.texts))
    yield check('kök işareti: U+008D repaired', any('⁴√81' in t and '\x8d' not in t
                for n in rows['kök işareti']['notes'] for t in n['old_rows']))
    yield check('bademcik: imperfect source explicitly quoted with ellipsis', any('biçiminde…”' in t
                for n in rows['bademcik']['notes'] for t in n['old_rows']))


def gate_rows(path):
    """Only retain the handful of targeted answers, including alternate query spellings."""
    want = set(NOT_ADDED) | set(NO_REMOVAL) | set(SPELL_YES) | set(SPELL_NO) | set(UNCHANGED) | {
        'ay', 'al', 'el', 'kesim', 'ikibuçukluk', 'örgü', 'bazen', 'laubali', 'müsait', 'kök işareti', 'bademcik', 'çak',
    }
    return {r['word']: r for r in jsonl(path) if r['word'] in want or any(h in want for h, _ in r['entries'])}


@lru_cache(maxsize=50000)
def terms(text):
    return {t[:5] for t in B.plain(text).split() if len(t) >= 3 and t not in STOP}


def shares(t, u):
    a, b = terms(t), terms(u)
    return len(a & b) / max(1, min(len(a), len(b)))


def core(text):
    """The text without a leading “(marker)”, as the app counts shared words."""
    m = re.match(r'\s*\([^)]*\)\s*(.+)', text)
    return m.group(1) if m and B.plain(m.group(1)) else text


def contained(text, olds, head):
    """Most of the words of `text` stand in one of `olds` (raw glosses), and not only the headword's own stem."""
    t = terms(core(text))
    own = terms(head)
    if len(t) < 2:
        return False
    for p in olds:
        o = terms(core(p))
        shared = o & t
        if len(o) >= len(t) and len(shared) * 5 >= len(t) * 3 and shared - own:
            return True
    return False


def bad_text(t):
    return {
        'markup': bool(B.TAG.search(t) or re.search(r'&(?:#\d+|#x[0-9a-fA-F]+|[a-zA-Z]+);', t)),
        'controls': bool(B.CONTROL.search(t) or '\ufffd' in t),
        '343 prefix': t.startswith('343 '),
        'unmarked cutoff': bool(B.INCOMPLETE.search(t) or t.count('(') > t.count(')') and not t.endswith('…')),
        'backtick': '`' in t,
        'double space': '  ' in t,
    }


def lineage_hit(archive, head, text, cut, heads):
    """a7.py proxy: any exact/similar path back to the very form said to lack the sense."""
    sample = legacy.plain(text)
    path = False
    for v in reversed([v for v in archive.chain(head, heads) if not v.wb_only]):
        if v.last < cut:
            break
        if sample not in v.plains:
            similar = [(legacy.dice(sample, p), p) for p in v.plains if legacy.alike(sample, p)]
            if not similar:
                return False
            _, sample = max(similar)
            path = True
        if v.last == cut:
            return path
    return False


def copy_readings(chain):
    """{(name, copy year): texts} of the forms from full copies: what each copy said."""
    out = {}
    for v in chain:
        for source in v.sources.split(','):
            source = source.strip()
            if source.startswith('copy '):
                out[v.word, source[5:9]] = v.texts
    return out


def ali_repair(old, new):
    """The 2007 “appears in the idioms below” gloss given the idioms it names."""
    return 'aşağıdaki' in old and old.rstrip('.').endswith('geçer') and new.startswith(
        old.rstrip('.').replace('aşağıdaki', 'şu') + ': ')


def clean_plain(t):
    return legacy.plain(B.clean_gloss(t))


def cleaned(old, new):
    """The same gloss, cleaned: markup, marks, spacing, or a cut-off text marked with an ellipsis."""
    p, q = legacy.plain(old), legacy.plain(new)
    if p == q:
        return True
    if new.endswith('…') and p.startswith(q):
        return True
    return legacy.plain(B.clean_gloss(old)) == q


def dropped_from(x, y):
    """`y` is `x` with some glosses left out, the rest in order (cleaned or not)."""
    rest = iter(x)
    return all(any(s == t or cleaned(s, t) for s in rest) for t in y)


def reading_change(a, b):
    """The approved class of the difference between two archives' readings of the same copies, or
    UNEXPLAINED: anything else changed what a copy says."""
    ra, rb = copy_readings(a), copy_readings(b)
    if ra.keys() != rb.keys():
        return 'UNEXPLAINED'
    classes = set()
    for key, x in ra.items():
        y = rb[key]
        if x == y:
            continue
        if len(x) == len(y) and all(s == t or cleaned(s, t) for s, t in zip(x, y)):
            classes.add('cleaning')
        elif sorted(map(clean_plain, x)) == sorted(map(clean_plain, y)):
            classes.add('edition ordering')
        elif len(x) == len(y) and all(s == t or cleaned(s, t) or ali_repair(s, t) for s, t in zip(x, y)):
            classes.add('Ali repair')
        elif key[1] == '2007' and len(y) < len(x) and dropped_from(x, y):
            classes.add("2007 idiom sub-entry no longer the headword's gloss")
        else:
            return 'UNEXPLAINED'
    if not classes:
        # The copies read the same; only how the forms group them differs.
        return 'grouping'
    return ', '.join(sorted(classes))


def difference_classes(old, new, old_archive, new_archive, row, heads):
    """Attribute legacy-renderer changes to the approved input changes, not new inference rules.

    The renderer is deterministic, so any difference has an input difference behind it; the check
    is whether that input difference is one of the reviewed kinds. A copy that reads differently in
    another way, or a copy that holds the word in one archive only, is UNEXPLAINED."""
    diff = (Counter(map(legacy.signature, old)) - Counter(map(legacy.signature, new))
            ) + (Counter(map(legacy.signature, new)) - Counter(map(legacy.signature, old)))
    changed = set()
    for signature in diff:
        kind, *rest = signature
        if kind == 'spelling':
            changed.add('spelling pair or bound rebuilt from copies')
            continue
        head = rest[0]
        a, b = old_archive.chain(head, heads), new_archive.chain(head, heads)
        if old_archive.spellings[head] != new_archive.spellings[head]:
            changed.add('different old-spelling forms')
            continue
        if any('Wayback' in v.sources for v in a):
            changed.add('page forms removed from inference')
        changed.add(reading_change(a, b))
    return changed


def form_before(archive, head, heads, lo):
    """The copy form a change is dated from: the last one of the chain seen by `lo`, under an old
    spelling too."""
    return max((v for v in archive.chain(head, heads) if not v.wb_only and v.last <= lo),
               key=lambda v: (v.last, v.first), default=None)


def measure(out, rows, old, quick, new, heads):
    counts = [Counter(), Counter()]
    legacy_diff, populations = Counter(), {k: [] for k in KINDS}
    validated = set()
    copy_siblings = defaultdict(list)
    for h in new.forms:
        copy_siblings[B.sibling_key(h)].append(h)
    with (out / 'old-app-diff.jsonl').open('w', encoding='utf-8') as changes:
        for row in jsonl(rows):
            w = row['word']
            o, q, n = (legacy.notes(a, row, heads) for a in (old, quick, new))
            fixed_spellings = legacy.notes(quick, row, heads, old.spellings)
            prev, after = counts
            for prefix, old_notes in [('published', o), ('quick', q)]:
                for item in old_notes:
                    prev[f'{prefix} total {item["kind"]}'] += 1
            categories = difference_classes(o, n, old, new, row, heads)
            legacy_diff.update(categories)
            if categories:
                changes.write(json.dumps({'word': w, 'classes': sorted(categories), 'published': o, 'candidate': n},
                                         ensure_ascii=False) + '\n')
            for item in row['visible']:
                if item['kind'] in populations:
                    populations[item['kind']].append((row['word'], item, row['entries']))
                    after['visible ' + item['kind']] += 1
            # Removal notes are hidden (SHOW_REMOVALS) and never in `visible`, but they still
            # need their human review before they come back: sample them from all notes.
            for item in row.get('notes', ()):
                if item['kind'] == 'removed' and item not in row['visible']:
                    populations['removed'].append((row['word'], item, row['entries']))
            if row['visible']:
                after['visible More'] += sum(x['kind'] == 'more' for x in row['visible'])
            before_rewrites = {(x['head'], x['entry'], x['number']) for x in fixed_spellings if x['kind'] == 'reworded'}
            competing = defaultdict(list)
            for item in o:
                if item['kind'] == 'reworded' and item['order_only']:
                    competing[item['head'], item['at']].append(item['old'])
            for item in o:
                typ = item['kind']
                if typ == 'spelling':
                    a, b = item['old'], item['new']
                    validated.add((a, b))
                    continue
                head = item['head']
                hist = old.chain(head, heads)
                v = hist[item['at']]
                if typ == 'added':
                    if contained(item['text'], v.texts, head):
                        prev['added: most of its words are in one gloss of the form before'] += 1
                    if lineage_hit(old, head, item['text'], v.last, heads):
                        prev['added: exact/similar lineage to allegedly missing form'] += 1
                    if len(v.texts) == sum(len(m) for h, m in row['entries'] if h == head) == 1:
                        prev['added: 1 sense then and now'] += 1
                    if (head, item['entry'], item['number']) in before_rewrites:
                        prev['added: copy-only changes this to a rewrite (legacy, spellings held fixed)'] += 1
                    siblings = [sv for s in copy_siblings[B.sibling_key(head)] if s != head
                                for sv in new.forms[s] if sv.first <= v.last]
                    p = legacy.plain(item['text'])
                    if any(p == q or legacy.alike(p, q) for s in siblings for q in s.plains):
                        prev['added: similar/exact sibling attested'] += 1
                elif typ == 'reworded' and item['order_only']:
                    prev['rewrite: paired just by order'] += 1
                    def support(gloss):
                        return max(shares(gloss, item['text']), legacy.dice(legacy.plain(gloss), legacy.plain(item['text'])))
                    own = support(item['old'])
                    if own < .2:
                        prev['rewrite: order-only with <20% textual support'] += 1
                    if own < .25 and any(t != item['old'] and support(t) >= .5 for t in competing[head, item['at']]):
                        prev['rewrite: order-only with a substantially better alternative'] += 1
                if typ == 'removed':
                    if any((p := legacy.plain(item['old'])) == q or legacy.alike(p, q)
                           for s in copy_siblings[B.sibling_key(head)] if s != head
                           for v2 in new.forms[s] if v2.last > v.last for q in v2.plains):
                        prev['removed: similar/exact sibling survives'] += 1
                    ts = terms(item['old'])
                    today = {t for h, ms in row['entries'] if h == head for m in ms for t in terms(m)}
                    if ts and len(ts & today) / len(ts) >= .6:
                        prev['removed: ≥60% of content words survive'] += 1
                if item.get('old'):
                    prev.update('old text: ' + k for k, yes in bad_text(item['old']).items() if yes)
            for item in row['notes']:
                typ = item['kind']
                if row['observed'] and typ != 'more' and not item['hi']:
                    after['undated: note with no upper year though the answer is dated'] += 1
                after[f'total {typ}'] += len(item.get('senses', [None]))
                for s in item.get('senses', []):
                    head, ms = row['entries'][s['entry'] - 1]
                    text = ms[s['number'] - 1]
                    # The form before the change, wherever the chain has it: under an old spelling
                    # too, and with the lower date narrowed by a page sighting.
                    before = form_before(new, head, heads, item['lo'])
                    if typ in ('added', 'undecided') and before and contained(text, before.texts, head):
                        after[f'{typ}: most of its words are in one gloss of the form before'] += 1
                    if typ == 'added':
                        if lineage_hit(new, head, text, item['lo'], heads):
                            after['added: exact/similar lineage to allegedly missing form'] += 1
                        if (sum(len(m) for h, m in row['entries'] if h == head) == 1
                                and before and len(before.texts) == 1):
                            after['added: 1 sense then and now'] += 1
                        sib = (v for h in copy_siblings[B.sibling_key(head)] if h != head
                               for v in new.forms[h] if v.first <= item['lo'])
                        p = legacy.plain(text)
                        if any(p == q or legacy.alike(p, q) for v in sib for q in v.plains):
                            after['added: similar/exact sibling attested'] += 1
                    if s['old']:
                        after.update('old text: ' + k for k, yes in bad_text(s['old'][1]).items() if yes)
                if typ == 'removed':
                    # Recover the exact head from the quoted source; removal lines have no number.
                    for h, ms in row['entries']:
                        if not any(v.last <= item['lo'] and any(legacy.plain(t) == legacy.plain(item['old'])
                                    for t in v.texts) for v in new.forms[h]):
                            continue
                        ts = terms(item['old'])
                        today = {t for m in ms for t in terms(m)}
                        if ts and len(ts & today) / len(ts) >= .6:
                            after['removed: ≥60% of content words survive'] += 1
                        p = legacy.plain(item['old'])
                        if any(p == q or legacy.alike(p, q) for s in copy_siblings[B.sibling_key(h)] if s != h
                               for v in new.forms[s] if v.last > item['lo'] for q in v.plains):
                            after['removed: similar/exact sibling survives'] += 1
                        break
                    after.update('old text: ' + k for k, yes in bad_text(item['old']).items() if yes)
    return counts, legacy_diff, populations, validated


def sample_pool(populations, kind):
    if kind not in MULTI_SENSE:
        return populations[kind]
    return [x for x in populations[kind] if sum(len(ms) for _, ms in x[2]) > 1]


def write_sample(path, populations, archive):
    rng = random.Random(SEED)
    with path.open('w', encoding='utf-8') as f:
        f.write(f'# Review sample: 50 notes per kind (seed {SEED})\n\n')
        f.write('Sampling unit: a visible note line; grouped senses stay together. Removal notes are '
                'hidden in the app, so their section samples all of them, hidden lines included. Review the pairing, '
                'date bracket, label and wording. The sample is not a claim of correctness. '
                f'{" and ".join(MULTI_SENSE)} are drawn only from entries with more than one sense.\n')
        for kind in KINDS:
            pool = sample_pool(populations, kind)
            lines = 'lines, hidden in the app' if kind == 'removed' else 'visible lines'
            f.write(f'\n## {kind} ({len(pool)} {lines})\n')
            for i, (w, n, es) in enumerate(rng.sample(pool, min(50, len(pool))), 1):
                f.write(f'\n### {kind}-{i:02d} · {w}\n\n- [ ] {n["tr"]}\n- {n["en"]}\n')
                for old in n['old_rows']:
                    f.write(f'- Quote: {old}\n')
                if n['kind'] == 'removed':
                    f.write(f'- Full historical gloss: {n["old"]}\n')
                f.write(f'- Bounds (observations): {n["lo"]} … {n["hi"] or "current"}\n')
                names = {w}
                for j, (h, meanings) in enumerate(es, 1):
                    names.add(h)
                    f.write(f'- Current {j} · {h}: ' + ' | '.join(f'{k}. {t}' for k, t in enumerate(meanings, 1)) + '\n')
                if n['kind'] == 'spelling':
                    names.add(n['old'])
                names.update(o for head in tuple(names) for o, _ in archive.spellings[head])
                for name in sorted(names):
                    for v in archive.forms[name]:
                        f.write(f'- {v.first}–{v.last} · {name}: ' + ' | '.join(v.texts) + '\n')


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ('history', 'published', 'quick', 'cache', 'out'):
        p.add_argument('--' + name, required=True, type=Path)
    p.add_argument('--gtsy', type=Path, help="the app's gtsy.sqlite (a copy): the dictionary the app reads first")
    p.add_argument('--gts', type=Path, help="the old gts.sqlite (a copy), while clients still have it")
    p.add_argument('--replaced', type=Path, help="the app's replaced.sqlite (a copy), so the notes are rendered "
                                                  'as the app renders them when it is there')
    p.add_argument('--review', type=Path, help='human review JSON: {"sample_sha256": "...", "reviewer": "...", '
                                                '"accepted": ["added-01", ...]}')
    args = p.parse_args()
    if not args.gtsy and not args.gts:
        p.error('give --gtsy, --gts or both, as the app has them')
    dictionary = (args.gtsy, args.gts)
    args.out.mkdir(parents=True, exist_ok=True)
    outputs = args.out
    if any((outputs / name).resolve() in {*(d.resolve() for d in dictionary if d), args.history.resolve(),
                                         args.published.resolve(), args.quick.resolve()} for name in ('gate-copies.sqlite', 'gate-fixture.sqlite')):
        p.error('out must not overwrite an input database')
    copies, incomplete = B.load_copies(args.cache, offline=True)
    baseline, fixture = outputs / 'gate-copies.sqlite', outputs / 'gate-fixture.sqlite'
    baseline.unlink(missing_ok=True)  # generated output only
    with closing(sqlite3.connect(baseline)) as c:
        B.write_history(c, copies, incomplete)
        c.commit()
    fixture_variant(baseline, fixture, copies)
    files = {name: outputs / f'{name}.jsonl' for name in ('notes', 'no-evidence', 'fixture-notes')}
    executable = build_dump()
    with ThreadPoolExecutor(max_workers=3) as pool:
        jobs = [pool.submit(dump, executable, dictionary, source, files[name], args.replaced)
                for name, source in [('notes', args.history), ('no-evidence', baseline), ('fixture-notes', fixture)]]
        for job in jobs:
            job.result()
    with closing(db(args.history)) as c, closing(db(baseline)) as base, closing(db(args.published)) as old, closing(db(args.quick)) as q:
        vs_ok = version_rows(c) == version_rows(base)
        sightings = c.execute('SELECT count(*) FROM sightings').fetchone()[0]
        list_count = int(c.execute("SELECT value FROM meta WHERE key='headword_lists'").fetchone()[0])
        old, quick, new = legacy.Archive(old), legacy.Archive(q), legacy.Archive(c)
    checks = []
    lines = ['# Sözlük history release gate', '',
             *(f'`{d.name}` SHA-256: `{B.sha256_of(d)}`' for d in dictionary if d),
             f'`history.sqlite` SHA-256: `{B.sha256_of(args.history)}`', '']

    def check(name, ok, detail=''):
        checks.append(ok)
        lines.append(f'- {"PASS" if ok else "FAIL"} — {name}' + (f': {detail}' if detail else ''))

    expected = answers(*dictionary)
    missing, extra, other = coverage(expected, dumped_answers(files['notes']))
    check('1. Real Rust note code over every answer the app shows, from the file it reads',
          expected and not (missing or extra or other),
          f'{len(expected):,} answers ({sum(s == "gtsy" for s, _ in expected.values()):,} from gtsy.sqlite); '
          f'{len(missing)} left out, {len(extra)} extra, {len(other)} from another file or date'
          + (f' (e.g. {sorted(missing | extra | other)[:5]})' if missing or extra or other else ''))
    try:
        actual = evidence_diff(files['no-evidence'], files['notes'])
        synthetic = evidence_diff(files['no-evidence'], files['fixture-notes'])
        fixture_ok = synthetic['visible', 'spelling'] > 0 and synthetic['visible', 'reworded'] > 0
        check('2. Evidence only narrows dates', fixture_ok, f'candidate: {dict(actual)}; fixture: {dict(synthetic)}')
    except ValueError as e:
        check('2. Evidence only narrows dates', False, str(e))
    if not sightings or not list_count:
        lines.append(f'- NOT VERIFIED — real archive corpus ({sightings} pages, {list_count} lists); fixture only '
                     'for evidence sources absent from this build.')
    check('3. Versions reproducible from the four checksum-pinned copies', vs_ok)

    heads = {legacy.lower(l.strip()) for l in (ROOT / 'data/gts-headwords.txt').read_text(encoding='utf-8').splitlines()
             if l.strip() and not l.startswith('#')}
    counts, classes, populations, shown = measure(outputs, files['notes'], old, quick, new, heads)
    check('4. Old-app changes land in reviewed input classes', not classes['UNEXPLAINED'],
          f'{dict(classes)} (non-exclusive headword counts; full `old-app-diff.jsonl`)')
    candidates = {(o, n): (i, j) for o, n, i, j in B.copy_spelling_candidates(copies)}
    expected, denied = set(), {}
    for (o, n), (i, j) in candidates.items():
        why = B.spelling_rejection(o, n, copies[i][1][o], copies[j][1][n])
        if why:
            denied[o, n] = why
        else:
            expected.add((o, n))
    with (outputs / 'spelling-diff.tsv').open('w', encoding='utf-8') as f:
        f.write('old\tnew\treview class\told copies\tnew copies\n')
        for o, n in sorted(set(quick.pairs) - new.pairs.keys() | denied.keys()):
            why = denied.get((o, n))
            if not why:
                why = ('not a stable replacement in the endpoint copies'
                       if (o, n) not in candidates else 'UNEXPLAINED')
            before, after_ = (','.join(d for d, words in copies if w in words) for w in (o, n))
            f.write(f'{o}\t{n}\t{why}\t{before}\t{after_}\n')
    check('5. No copy-established pair silently lost or added', expected == new.pairs.keys(),
          f'{len(expected):,} pairs, {len(denied)} reviewed rule-based exclusions; '
          f'{len(expected - new.pairs.keys())} missing, {len(new.pairs.keys() - expected)} extra')
    issues = Counter()
    for forms in new.forms.values():
        for v in forms:
            for t in v.texts:
                issues.update(k for k, yes in bad_text(t).items() if yes)
    defects = Counter({k: n for k, n in counts[1].items() if k.startswith('old text: ')})
    cases = list(checked_cases(gate_rows(files['notes']), new, gate_rows(files['fixture-notes'])))
    check('6. Text scan and regression cases', not issues and not defects and all(ok for _, ok in cases),
          f'stored flags {dict(issues)}, quoted flags {dict(defects)}; '
          f'{sum(ok for _, ok in cases)}/{len(cases)} targeted cases')
    lines.extend(f'  - {"PASS" if ok else "FAIL"} — {name}' for name, ok in cases)
    check('8. No sense is called added when most of its words stand in one gloss of the form before it',
          counts[1]['added: most of its words are in one gloss of the form before'] == 0,
          f"{counts[1]['added: most of its words are in one gloss of the form before']} "
          f"(undecided, for review: {counts[1]['undecided: most of its words are in one gloss of the form before']})")
    check('9. A dated answer gives every note an upper year (the date path of the app, both databases held)',
          counts[1]['undated: note with no upper year though the answer is dated'] == 0,
          f"{counts[1]['undated: note with no upper year though the answer is dated']} undated"
          + ('; replaced.sqlite rendered' if args.replaced else '; replaced.sqlite NOT rendered'))
    sample = outputs / 'sample-50-per-kind.md'
    write_sample(sample, populations, new)
    sample_hash = hashlib.sha256(sample.read_bytes()).hexdigest()
    signoff = json.loads(args.review.read_text(encoding='utf-8')) if args.review else {}
    sample_ids = {f'{kind}-{i:02d}' for kind in KINDS for i in range(1, 51)}
    check('7. Fixed-seed sample and human review',
          all(len(sample_pool(populations, kind)) >= 50 for kind in KINDS) and signoff.get('sample_sha256') == sample_hash
          and bool(signoff.get('reviewer')) and set(signoff.get('accepted', ())) == sample_ids,
          f'50 per available kind with forms in `{sample.name}`, SHA-256 `{sample_hash}`; '
          + ('review supplied' if args.review else 'human sign-off pending'))

    prev, after = counts
    def possible_bad(a, b):
        lo = max((v.last for v in old.forms[a] if 'Wayback' in v.sources), default='')
        hi = min((v.first for v in old.forms[b] if 'Wayback' in v.sources and v.first > lo), default='')
        return hi[:4]
    prev['spelling: earlier new spelling in published archive metadata'] = sum(
        bool(h := possible_bad(a, b)) and h < old.pairs[a, b][1][:4] for a, b in shown)
    after['spelling: earlier new spelling in published archive metadata'] = sum(
        bool(h := possible_bad(a, b)) and h < bounds[1][:4] for (a, b), bounds in new.pairs.items()
        if (a, b) in shown)
    for label, pairs in [('before', shown), ('after', set(new.pairs))]:
        count = prev if label == 'before' else after
        count['spelling: affix boundary differs'] = sum(
            a.startswith('-') != b.startswith('-') or a.endswith('-') != b.endswith('-') for a, b in pairs)
        count['spelling: explicit false links'] = len(pairs & B.SPELLING_DENY.keys())
    lines.extend(['', '## Before/after on the same live answers', '',
                  'Counts below are diagnostic proxies, not a semantic census. Counts overlap. Legacy uses the former '
                  'case-insensitive index and pre-limit sense notes (two removals per headword); new is all real Rust '
                  'notes before box capping unless labeled visible. The date proxy reads the published archive metadata, '
                  'not verified page bodies; a broader **by** date is not a false **until** claim.', '',
                  '| Diagnostic | Published / old app | Candidate / new app |', '|---|---:|---:|'])
    diagnostics = sorted(k for k in prev.keys() | after.keys() if ': ' in k)
    for key in diagnostics:
        lines.append(f'| {key} | {prev[key]:,} | {after[key]:,} |')
    lines.extend(['', 'Totals:', '', '```', json.dumps({'old': dict(prev), 'new': dict(after)}, ensure_ascii=False, indent=2),
                  '```', '', f'**{"PASS" if all(checks) and sightings and list_count else "NOT RELEASE-CLEARED"}**', ''])
    (outputs / 'gate-report.md').write_text('\n'.join(lines), encoding='utf-8')
    print(outputs / 'gate-report.md')
    return 0 if all(checks) and sightings and list_count else 1


if __name__ == '__main__':
    sys.exit(main())
