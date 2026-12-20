r"""Rewrite data/gts-headwords.txt, the headword list built into Sözlük, from TDK's current list.

usage: python -I -X utf8 tools/refresh-headwords.py [--json FILE | --gtsy FILE] [--out PATH] [--date YYYY-MM-DD]

With no source the list is fetched from sozluk.gov.tr/autocomplete.json, else /data/autocomplete.json (the site's own
search list, a JSON list of {"madde": ...}). --json reads a saved copy of that file instead (gzip'd or not). --gtsy takes the words of a
gtsy.sqlite (the server's /gts-yeni crawl) that TDK answered with entries (status 'ok'), for when the site's list
cannot be fetched. Words are trimmed, empty ones and repeats dropped; the order is the source's. The header line keeps
the form the program reads ("fetched <date>,"). Prints how many words were added and dropped against the old list.
"""
import gzip, json, os, sqlite3, sys, time, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
# The list has been at both addresses (the Wayback Machine's captures and the 2026-11-27 list); the first that answers.
URLS = ['https://sozluk.gov.tr/autocomplete.json', 'https://sozluk.gov.tr/data/autocomplete.json']

def opt(name, default=None):
    return sys.argv[sys.argv.index(name) + 1] if name in sys.argv else default

OUT = opt('--out', os.path.join(HERE, '..', 'data', 'gts-headwords.txt'))
DATE = opt('--date', time.strftime('%Y-%m-%d'))

def unique(words):
    seen, out = set(), []
    for w in words:
        w = (w or '').strip()
        if w and w not in seen:
            seen.add(w)
            out.append(w)
    return out

def from_json(raw):
    raw = gzip.decompress(raw) if raw[:2] == b'\x1f\x8b' else raw
    return unique(x.get('madde') for x in json.loads(raw.decode('utf-8')) if isinstance(x, dict))

def read_list(path):
    if not os.path.exists(path):
        return []
    return [l.rstrip('\n') for l in open(path, encoding='utf-8') if l.strip() and not l.startswith('#')]

def main():
    if opt('--gtsy'):
        db = sqlite3.connect(f'file:{opt("--gtsy")}?mode=ro', uri=True)
        words = unique(w for (w,) in db.execute("SELECT word FROM gtsy WHERE status = 'ok' ORDER BY rowid"))
        source = 'gtsy.sqlite (/gts-yeni, status ok)'
    else:
        source = 'sozluk.gov.tr/autocomplete.json'
        if opt('--json'):
            raw = open(opt('--json'), 'rb').read()
        else:
            raw, errors = None, []
            for url in URLS:
                req = urllib.request.Request(url, headers={'User-Agent': 'Mozilla/5.0', 'Accept': 'application/json'})
                try:
                    with urllib.request.urlopen(req, timeout=120) as r:
                        raw = r.read()
                    from_json(raw)
                    source = url.split('//', 1)[1]
                    break
                except (OSError, ValueError, TypeError, AttributeError) as e:
                    errors.append(f'{url}: {e}')
                    raw = None
            if raw is None:
                sys.exit('; '.join(errors))
        words = from_json(raw)
    if len(words) < 50000:
        sys.exit(f'only {len(words)} words: not the whole list, nothing written')
    old = read_list(OUT)
    with open(OUT + '.tmp', 'w', encoding='utf-8', newline='\n') as f:
        f.write(f'# TDK Güncel Türkçe Sözlük headwords, {source}, fetched {DATE}, {len(words)} entries\n')
        f.write('\n'.join(words) + '\n')
    os.replace(OUT + '.tmp', OUT)
    before, after = set(old), set(words)
    print(f'{len(words)} headwords ({len(after - before)} added, {len(before - after)} dropped) -> {OUT}')

if __name__ == '__main__':
    main()
