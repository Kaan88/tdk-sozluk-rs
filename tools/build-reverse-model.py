r"""Make the downloads of Sözlük's search by meaning: the model, its word pieces and the meanings' vectors, and ONNX Runtime.

usage: python -X utf8 tools/build-reverse-model.py model SIZE --gtsy gtsy.sqlite --out DIR [--ozel ozel.sqlite] [--src DIR]
       python -X utf8 tools/build-reverse-model.py runtime --out DIR

Needs: pip install numpy onnx onnxruntime tokenizers sympy

`model` (SIZE is small or medium) takes multilingual-e5-small or -base (MIT; pinned below) from Hugging Face, or from
--src/<size>/{model.onnx,tokenizer.json}, and writes to DIR
  anlamdan-<size>.onnx.gz   the model with only the word pieces Turkish text needs (those of every meaning, example and
                            headword of gtsy.sqlite, and of ozel.sqlite when given, plus single characters: about 31,000
                            of 250,000; the table of them is most of the original's size), weights as signed bytes;
  anlamdan-<size>.pack.gz   the word pieces with their scores, the projection to DIM numbers (principal components of
                            the meanings' vectors), and the vector of every meaning by the hash of its text.
`runtime` takes Microsoft's ONNX Runtime releases (MIT) and writes the one library of each system, gzip'd, and
  LICENSES.txt   docs/ANLAMDAN-LICENSES.md and ONNX Runtime's third-party notices, to be published beside the files.

The file format is in src/reverse/model.rs (`Pack`). Each run prints the lines for the tables in src/reverse/files.rs
(name, bytes of the download, bytes and SHA-256 of the unpacked file). The files go to a GitHub release of their own
(a pre-release, so that it is never the latest one); the program names that release in `files.rs`.

`model` ends with two checks: the app's way of splitting text (`Pieces` in src/reverse/model.rs, ported here) against the
model's own tokenizer on every meaning, and how near the stored vectors are to the model's.
"""
import gzip, hashlib, io, json, math, os, sqlite3, struct, sys, tarfile, time, unicodedata, urllib.request, zipfile, zlib

MODELS = {
    'small': ('intfloat/multilingual-e5-small', '614241f622f53c4eeff9890bdc4f31cfecc418b3'),
    'medium': ('intfloat/multilingual-e5-base', 'd128750597153bb5987e10b1c3493a34e5a4502a'),
}
DIM = 256
ORT = '1.32.0'
RUNTIMES = [  # (archive, its SHA-256 as GitHub gives it, the library in it, our name)
    (f'onnxruntime-win-x64-{ORT}.zip', 'aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127',
     f'onnxruntime-win-x64-{ORT}/lib/onnxruntime.dll', f'onnxruntime-{ORT}-windows-x86_64.dll'),
    (f'onnxruntime-linux-x64-{ORT}.tgz', 'bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503',
     f'onnxruntime-linux-x64-{ORT}/lib/libonnxruntime.so.{ORT}', f'onnxruntime-{ORT}-linux-x86_64.so'),
    (f'onnxruntime-osx-arm64-{ORT}.tgz', '8ddca23f532b9d4fbb279ba9b08dab6c0ac94fdc9aec2eb44a1db7049216c043',
     f'onnxruntime-osx-arm64-{ORT}/lib/libonnxruntime.{ORT}.dylib', f'onnxruntime-{ORT}-macos-aarch64.dylib'),
]
MAGIC = b'SZPACK1\0'
SPECIAL = 4  # <s>, <pad>, </s>, <unk>: the model counts positions by <pad> being 1
MAX_PIECES = 96

def opt(name, default=None):
    return sys.argv[sys.argv.index(name) + 1] if name in sys.argv else default

def get(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers={'User-Agent': 'sozluk-tools'}), timeout=600) as r:
        return r.read()

def write(out, name, data):
    """Writes name.gz and prints its line for files.rs."""
    gz = io.BytesIO()
    with gzip.GzipFile(filename='', mode='wb', fileobj=gz, compresslevel=9, mtime=0) as f:
        f.write(data)
    with open(os.path.join(out, name + '.gz'), 'wb') as f:
        f.write(gz.getvalue())
    print(f'    File {{\n        name: "{name}",\n        gz: {len(gz.getvalue())},\n        size: {len(data)},\n'
          f'        sha256: "{hashlib.sha256(data).hexdigest()}",\n    }},', flush=True)

# ---- the dictionary ---------------------------------------------------------------------------

def entries(path):
    db = sqlite3.connect(f'file:{path}?mode=ro', uri=True)
    for word, blob in db.execute("SELECT word, data FROM gtsy WHERE status = 'ok'"):
        try:
            es = json.loads(zlib.decompress(blob).decode('utf-8'))
        except (zlib.error, ValueError, TypeError):
            continue
        for e in es if isinstance(es, list) else []:
            yield word, e

def dictionary(path):
    """(every meaning's text once, every text whose word pieces are kept)."""
    meanings, texts = {}, []
    for word, e in entries(path):
        texts.append(word)
        for m in e.get('anlamlarListe') or []:
            t = (m.get('anlam') or '').strip()
            if t and not t.startswith('►'):
                meanings[t] = None
                texts.append(t)
            texts += [x.get('ornek') or '' for x in m.get('orneklerListe') or []]
    return list(meanings), texts

def strings(x):
    if isinstance(x, str):
        yield x
    elif isinstance(x, (list, dict)):
        for y in x.values() if isinstance(x, dict) else x:
            yield from strings(y)

def other_texts(path):
    db = sqlite3.connect(f'file:{path}?mode=ro', uri=True)
    out = [t for (t,) in db.execute('SELECT search_text FROM ozel_seed') if t]
    for (d,) in db.execute("SELECT data FROM ozel WHERE status = 'ok'"):
        try:
            out += strings(json.loads(zlib.decompress(d) if isinstance(d, bytes) else d))
        except (zlib.error, ValueError, TypeError):
            pass
    return out

def turkish_lower(s):
    return s.replace('I', 'ı').replace('İ', 'i').lower()

# ---- word pieces ------------------------------------------------------------------------------

LETTERS = set('abcçdefgğhıijklmnoöprsştuüvyzâîûqwx')

def wanted(tk, vocab, texts, others):
    import collections
    def count(ts):
        c = collections.Counter()
        for i in range(0, len(ts), 5000):
            for e in tk.encode_batch(ts[i:i + 5000]):
                c.update(e.ids)
        return c
    keep = set(count(texts)) | set(count([turkish_lower(t) for t in texts]))
    keep |= {i for i, n in count(others).items() if n > 1}
    for i, (p, _) in enumerate(vocab):
        c = p.lstrip('▁')
        if len(c) <= 1 and (c.isascii() or turkish_lower(c) in LETTERS):
            keep.add(i)
    keep = {i for i in keep if i < len(vocab)} | set(range(SPECIAL))
    return sorted(keep)

class Pieces:
    """src/reverse/model.rs `Pieces`: the best split of each word into the pieces kept (Viterbi over their scores)."""
    def __init__(self, pieces):
        self.ids = {p: (i, s) for i, (p, s) in enumerate(pieces) if i >= SPECIAL}
        self.longest = max(len(p) for p in self.ids)
        self.unknown = min(s for _, s in self.ids.values()) - 10.0

    def split(self, text):
        out = []
        for w in unicodedata.normalize('NFKC', text).split():
            w = '▁' + w
            best = [(0.0, 0, 0)] + [None] * len(w)
            for a in range(len(w)):
                at = best[a][0]
                single = False
                for b in range(a + 1, min(len(w), a + self.longest) + 1):
                    hit = self.ids.get(w[a:b])
                    if hit is None:
                        continue
                    single |= b == a + 1
                    if best[b] is None or at + hit[1] > best[b][0]:
                        best[b] = (at + hit[1], a, hit[0])
                if not single and (best[a + 1] is None or at + self.unknown > best[a + 1][0]):
                    best[a + 1] = (at + self.unknown, a, 3)
            part, b = [], len(w)
            while b:
                _, a, i = best[b]
                if not (i == 3 and part and part[-1] == 3):
                    part.append(i)
                b = a
            out += reversed(part)
        return [0] + out[:MAX_PIECES - 2] + [2]

# ---- model ------------------------------------------------------------------------------------

def embedder(path):
    import numpy as np, onnxruntime as ort
    s = ort.InferenceSession(path, providers=['CPUExecutionProvider'])
    names = [i.name for i in s.get_inputs()]
    def embed(split, batch=16):
        out = [None] * len(split)
        order = sorted(range(len(split)), key=lambda i: len(split[i]))
        for k in range(0, len(order), batch):
            ix = order[k:k + batch]
            n = max(len(split[i]) for i in ix)
            ids = np.array([split[i] + [1] * (n - len(split[i])) for i in ix], np.int64)
            mask = (ids != 1).astype(np.int64)
            feed = {'input_ids': ids, 'attention_mask': mask, 'token_type_ids': np.zeros_like(ids)}
            h = s.run(None, {x: feed[x] for x in names})[0]
            z = (h * mask[..., None]).sum(1)
            z /= np.linalg.norm(z, axis=1, keepdims=True)
            for i, v in zip(ix, z):
                out[i] = v
        return np.array(out, np.float32)
    return embed

def fnv(text):
    h = 0xcbf29ce484222325
    for b in text.encode('utf-8'):
        h = ((h ^ b) * 0x100000001b3) & 0xffffffffffffffff
    return h

def model(size, out):
    import numpy as np, onnx
    from onnx import numpy_helper
    from onnxruntime.quantization import QuantType, quantize_dynamic
    from tokenizers import Tokenizer
    repo, rev = MODELS[size]
    src = opt('--src')
    work = os.path.join(src or os.path.join(out, 'work'), size)
    os.makedirs(work, exist_ok=True)
    for name, remote in [('model.onnx', 'onnx/model.onnx'), ('tokenizer.json', 'tokenizer.json')]:
        p = os.path.join(work, name)
        if not os.path.exists(p):
            data = get(f'https://huggingface.co/{repo}/resolve/{rev}/{remote}')
            with open(p, 'wb') as f:
                f.write(data)
    meanings, texts = dictionary(opt('--gtsy'))
    tk = Tokenizer.from_file(os.path.join(work, 'tokenizer.json'))
    vocab = json.load(open(os.path.join(work, 'tokenizer.json'), encoding='utf-8'))['model']['vocab']
    ids = wanted(tk, vocab, texts, other_texts(opt('--ozel')) if opt('--ozel') else [])
    pieces = [(vocab[i][0], vocab[i][1]) for i in ids]
    print(f'{len(meanings)} meanings, {len(ids)} of {len(vocab)} word pieces kept', flush=True)

    m = onnx.load(os.path.join(work, 'model.onnx'))
    table = next(t for t in m.graph.initializer if t.name.endswith('word_embeddings.weight'))
    table.CopyFrom(numpy_helper.from_array(numpy_helper.to_array(table)[ids], table.name))
    cut, small = os.path.join(work, 'cut.onnx'), os.path.join(work, 'int8.onnx')
    onnx.save(m, cut)
    quantize_dynamic(cut, small, weight_type=QuantType.QInt8, per_channel=True, reduce_range=True)
    write(out, f'anlamdan-{size}.onnx', open(small, 'rb').read())

    p = Pieces(pieces)
    embed = embedder(small)
    t = time.time()
    split = [p.split('passage: ' + x) for x in meanings]
    vecs = embed(split)
    took = time.time() - t
    mean = vecs.mean(0)
    _, _, vt = np.linalg.svd(vecs[::3] - mean, full_matrices=False)
    proj = vt[:DIM].T.astype(np.float32)  # model's numbers x DIM
    low = (vecs - mean) @ proj
    low /= np.linalg.norm(low, axis=1, keepdims=True)
    scale = np.abs(low).max(1) / 127
    rows = np.round(low / scale[:, None]).astype(np.int8)
    b = bytearray(MAGIC)
    b += struct.pack('<IIII', len(pieces), vecs.shape[1], DIM, len(meanings))
    for piece, score in pieces:
        e = piece.encode('utf-8')
        b += struct.pack('<Hf', len(e), score) + e
    b += mean.astype('<f4').tobytes() + proj.astype('<f4').tobytes()
    order = sorted(range(len(meanings)), key=lambda i: fnv(meanings[i]))
    hashes = [fnv(meanings[i]) for i in order]
    assert len(set(hashes)) == len(hashes)
    b += struct.pack(f'<{len(hashes)}Q', *hashes) + scale[order].astype('<f4').tobytes() + rows[order].tobytes()
    write(out, f'anlamdan-{size}.pack', bytes(b))

    back = {i: k for k, i in enumerate(ids)}
    differ = sum([back.get(i, 3) for i in e.ids][:MAX_PIECES] != s
                 for e, s in zip(tk.encode_batch(['passage: ' + x for x in meanings]), split) if len(s) < MAX_PIECES)
    cos = (rows * scale[:, None] * low).sum(1)
    print(f'split otherwise than the model\'s tokenizer: {differ} of {len(meanings)}; stored vectors: least cosine '
          f'{cos.min():.4f}; {took:.0f} s for every meaning')

def runtime(out):
    for archive, sha, member, name in RUNTIMES:
        data = get(f'https://github.com/microsoft/onnxruntime/releases/download/v{ORT}/{archive}')
        if hashlib.sha256(data).hexdigest() != sha:
            sys.exit(f'{archive}: not the published checksum')
        if archive.endswith('.zip'):
            lib = zipfile.ZipFile(io.BytesIO(data)).read(member)
        else:
            lib = tarfile.open(fileobj=io.BytesIO(data)).extractfile(member)
            lib = lib.read()
            # The same notices are in each archive.
            notices = tarfile.open(fileobj=io.BytesIO(data)).extractfile(
                archive.removesuffix('.tgz') + '/ThirdPartyNotices.txt').read()
        write(out, name, lib)
    ours = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'docs', 'ANLAMDAN-LICENSES.md')
    with open(os.path.join(out, 'LICENSES.txt'), 'wb') as f:
        f.write(open(ours, 'rb').read().replace(b'\r\n', b'\n') + b'\n\n' + notices)

def main():
    out = opt('--out')
    if len(sys.argv) < 2 or not out:
        sys.exit(__doc__)
    os.makedirs(out, exist_ok=True)
    if sys.argv[1] == 'runtime':
        runtime(out)
    elif sys.argv[1] == 'model' and sys.argv[2:3] and sys.argv[2] in MODELS and opt('--gtsy'):
        model(sys.argv[2], out)
    else:
        sys.exit(__doc__)

if __name__ == '__main__':
    main()
