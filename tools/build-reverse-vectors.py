r"""Make reverse-vectors.bin, the word vectors of Sözlük's reverse search, from a model2vec model and a gtsy.sqlite.

usage: python -X utf8 tools/build-reverse-vectors.py --gtsy gtsy.sqlite [--model NAME_OR_PATH] [--out PATH]
                                                     [--dim N] [--min-count N]
       python -I -X utf8 tools/build-reverse-vectors.py --gtsy gtsy.sqlite --fake-dim 8 --out PATH   (a test file)

--model is a model2vec model (pip install model2vec), by its Hugging Face name or a local folder; the default is
minishlab/potion-multilingual-128M (256 numbers a word). Every word of the dictionary's meanings, examples and
headwords is split and lower-cased as the app does (src/reverse.rs `words`, its stopwords read from that file),
and each form seen at least --min-count times (default 2) gets its own vector. Every five-letter stem (`~` and the
folded first five letters, as `stem` makes it) gets the mean of its forms' vectors, weighted by how often each is
seen, so a rare or new form is found by its stem. --dim keeps the first N principal components (default: the
model's own). Rows are stored as signed bytes with a scale each; the file's format is in src/reverse.rs
(`Vectors`). Copy the file into the app's data folder (next to gtsy.sqlite) as reverse-vectors.bin.

--fake-dim N makes vectors from a hash of each word instead of a model: only to try the file and the app's code.
Prints the number of forms and stems, the file's size and a few nearest words of sample queries (with a model).
"""
import collections, hashlib, json, os, re, sqlite3, struct, sys, zlib

HERE = os.path.dirname(os.path.abspath(__file__))
MAGIC = b'SZVEC1\n\0'

def opt(name, default=None):
    return sys.argv[sys.argv.index(name) + 1] if name in sys.argv else default

def turkish_lower(s):
    return s.replace('I', 'ı').replace('İ', 'i').lower()

FOLD = str.maketrans({'â': 'a', 'î': 'i', 'ı': 'i', 'û': 'u', 'ç': 'c', 'ğ': 'g', 'ö': 'o', 'ş': 's', 'ü': 'u'})

def search_key(s):
    return turkish_lower(s).translate(FOLD)

def stopwords():
    src = open(os.path.join(HERE, '..', 'src', 'reverse.rs'), encoding='utf-8').read()
    block = re.search(r'const STOPWORDS: &\[&str\] = &\[(.*?)\];', src, re.S).group(1)
    return set(re.findall(r'"([^"]*)"', block))

STOP = stopwords()

def words(text):
    """src/reverse.rs `words`: runs of letters and digits, Turkish lower case, two letters or more, no digits alone,
    no stopwords."""
    out, cur = [], []
    for c in turkish_lower(text) + ' ':
        if c.isalnum():
            cur.append(c)
            continue
        if cur:
            w = ''.join(cur)
            cur = []
            if len(w) >= 2 and not (w.isascii() and w.isdigit()) and w not in STOP:
                out.append(w)
    return out

def stem(w):
    return search_key(w)[:5]

def corpus(path):
    """How often each form is seen in the dictionary's meanings, examples and headwords."""
    db = sqlite3.connect(f'file:{path}?mode=ro', uri=True)
    seen = collections.Counter()
    for (blob,) in db.execute("SELECT data FROM gtsy WHERE status = 'ok'"):
        try:
            entries = json.loads(zlib.decompress(blob).decode('utf-8'))
        except (zlib.error, ValueError, TypeError):
            continue
        for e in entries if isinstance(entries, list) else []:
            texts = [e.get('madde') or '']
            for m in e.get('anlamlarListe') or []:
                texts.append(m.get('anlam') or '')
                texts += [x.get('ornek') or '' for x in m.get('orneklerListe') or []]
            for t in texts:
                seen.update(words(t))
    return seen

def fake_vectors(forms, dim):
    import numpy as np
    out = np.zeros((len(forms), dim), dtype=np.float32)
    for i, f in enumerate(forms):
        h = hashlib.sha256(f.encode('utf-8')).digest()
        out[i] = [(h[k % 32] - 127.5) / 127.5 for k in range(dim)]
    return out

def main():
    import numpy as np
    gtsy = opt('--gtsy')
    if not gtsy:
        sys.exit(__doc__)
    out_path = opt('--out', 'reverse-vectors.bin')
    min_count = int(opt('--min-count', '2'))
    seen = corpus(gtsy)
    forms = sorted(f for f, n in seen.items() if n >= min_count)
    if '--fake-dim' in sys.argv:
        vecs = fake_vectors(forms, int(opt('--fake-dim')))
        model = None
    else:
        from model2vec import StaticModel
        model = StaticModel.from_pretrained(opt('--model', 'minishlab/potion-multilingual-128M'))
        vecs = np.asarray(model.encode(forms), dtype=np.float32)
    # Stems: every form seen, weighted by how often.
    by_stem = collections.defaultdict(list)
    for f in forms:
        by_stem[stem(f)].append(f)
    index = {f: i for i, f in enumerate(forms)}
    stems = sorted(by_stem)
    stem_vecs = np.zeros((len(stems), vecs.shape[1]), dtype=np.float32)
    for i, s in enumerate(stems):
        fs = by_stem[s]
        w = np.array([seen[f] for f in fs], dtype=np.float32)
        stem_vecs[i] = (vecs[[index[f] for f in fs]] * w[:, None]).sum(0) / w.sum()
    names = forms + ['~' + s for s in stems]
    matrix = np.vstack([vecs, stem_vecs])
    dim = int(opt('--dim', matrix.shape[1]))
    if dim < matrix.shape[1]:
        mean = matrix.mean(0)
        _, _, vt = np.linalg.svd(matrix - mean, full_matrices=False)
        matrix = (matrix - mean) @ vt[:dim].T
    scale = np.abs(matrix).max(1)
    scale[scale == 0] = 1e-9
    q = np.round(matrix / scale[:, None] * 127).clip(-127, 127).astype(np.int8)
    with open(out_path + '.tmp', 'wb') as f:
        f.write(MAGIC + struct.pack('<II', dim, len(names)))
        for n in names:
            b = n.encode('utf-8')
            f.write(struct.pack('<H', len(b)) + b)
        f.write(q.tobytes())
        f.write((scale / 127).astype('<f4').tobytes())
    os.replace(out_path + '.tmp', out_path)
    size = os.path.getsize(out_path)
    print(f'{len(forms)} forms (seen {min_count}+ times of {len(seen)}), {len(stems)} stems, {dim} numbers each: '
          f'{out_path}, {size / 2**20:.1f} MB')
    if model is not None:
        unit = matrix / np.linalg.norm(matrix, axis=1, keepdims=True).clip(1e-9)
        for query in ['korku', 'kemik', 'deniz']:
            if query in index:
                near = np.argsort(-(unit @ unit[index[query]]))[:8]
                print(query, '->', ', '.join(names[i] for i in near))

if __name__ == '__main__':
    main()
