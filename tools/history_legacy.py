"""Offline simulation of the pre-lineage app, for the history release gate only.

Sense-level notes before the box limit (as in the Fable audit), with provenance
and the order-only pair flag retained for diagnostics. Not used by the app.
"""

from collections import Counter, defaultdict
from functools import lru_cache
import json


def lower(s):
    return s.replace('I', 'ı').replace('İ', 'i').lower()


@lru_cache(maxsize=300_000)
def plain(s):
    s = lower(s.replace('►', ' ').replace('bk.', ' ')).translate(str.maketrans('âîûô', 'aiuo'))
    return ' '.join(''.join(c if c.isalnum() else ' ' for c in s).split())


@lru_cache(maxsize=100_000)
def bigrams(s):
    return Counter(zip(s, s[1:]))


@lru_cache(maxsize=200_000)
def dice(a, b):
    total = len(a) + len(b) - 2 if a and b else max(len(a), len(b)) - 1
    return 2 * (bigrams(a) & bigrams(b)).total() / total if total > 0 else 0


def alike(a, b):
    short, long = sorted((a, b), key=lambda s: len(s.encode('utf-8')))
    return (len(short.encode('utf-8')) >= 4 and long.startswith(short + ' ')) or dice(a, b) >= .6


class Form:
    def __init__(self, word, first, last, sources, json_text):
        self.word, self.first, self.last, self.sources = word, first, last, sources
        self.texts = json.loads(json_text)
        self.plains = [plain(t) for t in self.texts]
        self.wb_only = all(s.strip() == 'Wayback' for s in sources.split(','))


class Archive:
    def __init__(self, db):
        self.forms = defaultdict(list)
        self.spellings = defaultdict(list)
        self.pairs = {}
        for row in db.execute('SELECT word, first, last, sources, meanings FROM versions ORDER BY rowid'):
            self.forms[row[0]].append(Form(*row))
        for old, new, lo, hi in db.execute('SELECT old,new,last_old,first_new FROM spellings ORDER BY first_new, rowid'):
            self.pairs[old, new] = lo, hi
            self.spellings[new].append((old, hi))

    def chain(self, head, heads, spellings=None):
        spellings = self.spellings if spellings is None else spellings
        names = [head] + [o for o, _ in spellings.get(head, ()) if lower(o) not in heads]
        return sorted((v for n in names for v in self.forms.get(n, ())), key=lambda v: v.last)


def notes(h, row, heads, spellings=None):
    spellings = h.spellings if spellings is None else spellings
    es, w = row['entries'], row['word']
    found, told = [], set()
    for n in dict.fromkeys([w] + [head for head, _ in es]):
        for old, when in spellings.get(n, ()):
            if lower(old) not in heads and old not in told:
                found.append(dict(kind='spelling', old=old, new=n, year=when[:4]))
                told.add(old)
    groups = defaultdict(list)
    for e, (head, meanings) in enumerate(es, 1):
        groups[head].extend((e, i, t, plain(t)) for i, t in enumerate(meanings, 1))
    for head, cur in groups.items():
        hist = h.chain(head, heads, spellings)
        if not hist:
            continue
        changed = []
        for i, (e, n, text, p) in enumerate(cur):
            if not p:
                continue
            others = {q for j, (_, _, _, q) in enumerate(cur) if j != i}
            eligible = lambda q: q == p or q not in others
            hits = [2 if p in v.plains else 1 if any(eligible(q) and alike(p, q) for q in v.plains) else 0
                    for v in hist]
            at = next((k for k in reversed(range(len(hist))) if not hist[k].wb_only and hits[k] == 0), None)
            old = None
            kind = 'added'
            if at is None:
                at = next((k for k in reversed(range(len(hist))) if not hist[k].wb_only and hits[k] == 1), None)
                if at is None or 2 in hits[:at]:
                    continue
                form = hist[at]
                candidates = [(dice(p, q), j, t) for j, (q, t) in enumerate(zip(form.plains, form.texts))
                              if eligible(q) and alike(p, q)]
                old = max(candidates)[2].replace('►', '').strip() if candidates else None
                kind = 'reworded'
            changed.append(dict(kind=kind, head=head, entry=e, number=n, text=text, old=old,
                                year=hist[at].last[:4], at=at, order_only=False))
        removals = []
        for at in reversed(range(len(hist))):
            form = hist[at]
            if form.wb_only:
                continue
            for p, t in zip(form.plains, form.texts):
                if not p:
                    continue
                if any((q == p or q not in form.plains) and (p == q or alike(p, q))
                       for q in [q for *_, q in cur] + [q for v in hist[at+1:] for q in v.plains]):
                    continue
                candidate = next((c for c in changed if c['kind'] == 'added' and c['at'] == at), None)
                if candidate:
                    candidate.update(kind='reworded', old=t.replace('►', '').strip(), order_only=True)
                elif len(removals) < 2:
                    removals.append(dict(kind='removed', head=head, old=t, year=form.last[:4], at=at))
        found.extend(changed)
        found.extend(removals)
    return found


def identity(n):
    kind = n['kind']
    if kind == 'spelling':
        return kind, n['old'], n['new']
    if kind == 'removed':
        return kind, n['head'], n['old']
    return kind, n['head'], n['entry'], n['number'], n['old']


def signature(n):
    return identity(n) + (n['year'],)
