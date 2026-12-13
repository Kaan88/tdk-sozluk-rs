r"""Build data/history.sqlite: how the entries of TDK's Güncel Türkçe Sözlük read in earlier years, for the
notes Sözlük shows under an entry. Full copies decide the changes; captures only give positive sightings.
The history is never mixed into gtsy.sqlite, which holds only TDK's current entries.

usage: python -I -X utf8 tools/build-history.py [--out PATH] [--cache DIR] [--no-wayback] [--rate R]
                                                [--per-year N] [--limit N]

Sources, each kept in --cache (default data/history-src/) once downloaded, so a run that stops goes on where
it left off:
  - Full copies of the dictionary:
      2007        TDK's 2007 edition (its desktop program's database, as SQLite), 73,707 headwords
      2019-06-06  the 11th edition as served online, 92,406 headwords
      2023-07-23  the dump Sözlük's own database was first seeded from, 98,714 headwords
      2024-03-29  the 12th edition as served online, 99,236 headwords
    The 2007, 2019 and 2024 copies are from github.com/ogun/guncel-turkce-sozluk, which was deleted; they are
    taken from the fork sonsuzus/guncel-turkce-sozluk at a fixed commit (Software Heritage also keeps the
    original: archive.softwareheritage.org, origin https://github.com/ogun/guncel-turkce-sozluk). The 2023
    copy is from anezih/guncel-turkce-sozluk-kindle-kobo-stardict. Each file is checked by SHA-256.
  - TDK's headword list (sozluk.gov.tr/autocomplete.json) as the Wayback Machine captured it, 2019 to 2026:
    only words, but it dates spelling changes more closely.
  - TDK's word pages as the Wayback Machine captured them: the 2009-2011 site (SozBul.aspx) and the
    2012-2019 site (index.php?option=com_gts), about 50,000 captures. At most --per-year captures of one
    word in one year are fetched (default 1; a capture that holds no entry does not count, and the next one is
    tried, up to 3 tries), at --rate requests a second (default 1; the Wayback Machine asks for gentle use). That part takes many hours; --no-wayback leaves it out, and --limit N stops after
    N pages (to try it).

The result (--out, default data/history.sqlite):
  versions(word, first, last, sources, meanings)  one row per form an entry had: the dates it was first and
      last seen in that form, where it was seen (comma-separated), and its meanings as a JSON list of the
       texts from its earliest copy, in TDK's order. Typography alone does not start a new form.
   sightings(word, date, meanings, partial)  validated page observations, never rows in versions.
   incomplete_glosses(word, date, meaning)  copy text flagged as incomplete, marked with an ellipsis.
  spellings(old, new, last_old, first_new)  a headword that disappeared while one written differently
      appeared (joined, split, hyphenated, a letter changed): "yeşilbiber" -> "yeşil biber".
  meta(key, value)  when it was built and from what.
Copy it next to gtsy.sqlite (%LOCALAPPDATA%\sozluk) for the app; Sözlük reads it read-only.
"""
import gzip, hashlib, html, json, os, re, sqlite3, sys, tarfile, time, unicodedata, urllib.parse
import urllib.error, urllib.request, zlib
from collections import Counter, defaultdict
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))

def opt(name, default):
    return type(default)(sys.argv[sys.argv.index(name) + 1]) if name in sys.argv else default
OUT = opt('--out', os.path.join(HERE, '..', 'data', 'history.sqlite'))
CACHE = opt('--cache', os.path.join(HERE, '..', 'data', 'history-src'))
RATE, PER_YEAR, LIMIT = opt('--rate', 1.0), opt('--per-year', 1), opt('--limit', 0)
WAYBACK = '--no-wayback' not in sys.argv
UA = 'Sozluk-history/1 (+https://github.com/Kaan88/tdk-sozluk-rs)'

OGUN = 'https://raw.githubusercontent.com/sonsuzus/guncel-turkce-sozluk/b0fcfec6d3cb6fc9fe34b53e21cd11f84fc87fbe/'
DUMPS = [  # (date, file name, URL, SHA-256, kind)
    ('2007', 'gts-2007.sqlite', OGUN + 'sozluk/backup-2007/backup-2007.sqlite3.db',
     'fd28288df018550e44261b7c6512bf9123c1aa081dcc09d7e1cc88728469da59', 'tdk2007'),
    ('2019-06-06', 'gts-2019.json.tar.gz', OGUN + 'sozluk/v11/v11.gts.json.tar.gz',
     'bfa76f3653315f110e7e2b592b958838f84dd3b06ae83b344ebdf01adff0dc61', 'gts'),
    ('2023-07-23', 'gts-2023.json.tar.gz', 'https://raw.githubusercontent.com/anezih/'
     'guncel-turkce-sozluk-kindle-kobo-stardict/bc94987d1e3524a8acfcc245d84c31a95f2233f2/src/gts.json.tar.gz',
     '08a549ed5a4c8c116d0eac16e029c282593191abd9a5d2dcc2af598a3815090e', 'gts'),
    ('2024-03-29', 'gts-2024.json.tar.gz', OGUN + 'sozluk/v12/v12.gts.json.tar.gz',
     '6935628850a8827e51db6813ce8c702ea1a65f6b56258c8d9ad97547dae5b20d', 'gts'),
]

def log(*a):
    print(time.strftime('%H:%M:%S'), *a, flush=True)

# ---- text --------------------------------------------------------------------------------------------------

def lower(s):
    return s.replace('I', 'ı').replace('İ', 'i').lower()

def plain(s):
    """The app's comparison key: keep distinct Turkish letters distinct."""
    s = lower(s.replace('►', ' ').replace('bk.', ' ')).translate(CIRC)
    return ' '.join(re.sub(r'[\W_]+', ' ', s).split())

CIRC = str.maketrans('âîûô', 'aiuo')
TAG = re.compile(r'</?[A-Za-z][\w:-]*(?:\s+[^<>]*?)?\s*/?>')
CONTROL = re.compile(r'[\x00-\x1f\x7f-\x9f]')
INCOMPLETE = re.compile(r'(?:[,(]|\.\.\.)$')
# U+008D represents the radical in these three expressions, not a missing letter.
ROOT_2007 = (
    'Herhangi bir kuvvete üçüncü kuvvet diyelim, yükseltildiğinde örneğin "8 sayısını veren 2 sayısı '
    '8\'in üçüncü kuvvetten köküdür" denir; böylece, 4\x8d81 gibi bir ifadede 81 in dördüncü kuvvetten '
    'kökünü, yani 3 sayısını anlatır. Bir a sayısı verildiğinde a=b2 eşitliğini sağlayan b sayısına, '
    '"a\'nın kare kökü" veya "ikinci kuvvetten kökü", bu eşitlik a=b3 biçiminde olursa "a\'nın küp '
    'kökü" veya "üçüncü kuvvetten kökü" denir ve bunlar şöyle gösterilir:  2\x8da , 3\x8da  bu '
    'ifadelerde kullanılan kırık çizgi biçimindeki işarete kök işareti denir'
)
ROOT_FIXED = ROOT_2007.replace('4\x8d81', '⁴√81').replace('2\x8da , 3\x8da', '²√a, ³√a')

def clean_gloss(s, word=''):
    s = html.unescape(s)
    s = CONTROL.sub(lambda m: ' ' if m[0].isspace() else '', TAG.sub('', s))
    s = ' '.join(unicodedata.normalize('NFC', s).split())
    s = re.sub(r'^343 ', '► ', s)
    s = re.sub(r'`([^`]+)`', r'“\1”', s)
    # A few source-specific marks are not quote pairs: an apostrophe, arcminutes, and the ditto
    # mark. Don't turn an unclosed parenthesis into an invented ending.
    if word in ('Cl', 'Co', 'cüz'):
        s = s.replace('`', "'")
    elif word in ('yıldız poyraz', 'yıldız kara yel'):
        s = s.replace("`'", "′'")
    elif word == 'denden':
        s = s.replace('(`)', '(〃)')
    elif word == 'evet':
        s = s.replace('edelim`”', 'edelim”')
    elif word == 'ekarte':
        s = s.replace('saf dışı edilmek, konu dışında tutulmak`', '“saf dışı edilmek, konu dışında tutulmak”')
    elif word == 'cıyak cıyak':
        s = s.removeprefix('`')
    if word == 'sodyum sülfat' and s == 'Tekstil, kâğıt, cam sanayiinde kullanılan madde ((Na2SO4)':
        s = s.replace('((', '(')
    return s

def sibling_key(w):
    return lower(w).translate(CIRC)

def fold(w):
    """A headword as compared for spelling changes: no case, circumflex (only that mark: ö, ü, ç, ş and ğ
    are other letters), space, hyphen or apostrophe."""
    w = ''.join(c for c in unicodedata.normalize('NFD', lower(w)) if c != '̂')
    return re.sub(r"[\s\-'’]+", '', unicodedata.normalize('NFC', w))

def same_spelling(a, b):
    """Two headwords that only differ in spaces at the ends or in the apostrophe used (’ or ')."""
    return a.strip().replace('’', "'") == b.strip().replace('’', "'")

def same_form(a, b):
    # Order is evidence for the fallback alignment. Do not collapse reordered forms, and do not
    # keep an incomplete representative in place of a later complete one.
    return [(plain(t), t.endswith('…')) for t in a] == [(plain(t), t.endswith('…')) for t in b]

# ---- downloads ---------------------------------------------------------------------------------------------

def get(url, tries=8, gunzip=True, lenient=False):
    """The body of url. Waits and tries again on a refusal or a server that is down (the Wayback Machine
    answers 429 and 503 when it wants fewer requests, and is sometimes offline for a while). With gunzip,
    a gzip'd body is unpacked: the Wayback Machine gives some captures as they were sent. A file that is
    itself a .gz (the copies, checked by their SHA-256) is fetched with gunzip=False. With lenient (the
    Wayback Machine's pages and lists), any other 4xx, such as a blocked capture's 403, is like a 404: None,
    logged, and the caller goes on; without it, it stops the run."""
    wait = 30
    for k in range(tries):
        try:
            req = urllib.request.Request(url, headers={'User-Agent': UA})
            with urllib.request.urlopen(req, timeout=120) as r:
                body = r.read()
            if gunzip and body[:2] == b'\x1f\x8b':
                body = gzip.decompress(body)
            if b'Temporarily Offline' in body[:3000] and b'Internet Archive' in body[:3000]:
                raise OSError('the Wayback Machine is temporarily offline')
            return body
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            if lenient and 400 <= e.code < 500 and e.code != 429:
                log(f'  HTTP {e.code}: {url} skipped')
                return None
            if e.code not in (429, 500, 502, 503, 504):
                raise
            why = f'HTTP {e.code}'
        except OSError as e:
            why = str(e)
        if k == tries - 1:
            raise OSError(f'{url}: {why}')
        log(f'  {why}; waiting {wait} s')
        time.sleep(wait)
        wait = min(wait * 2, 900)

def sha256_of(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for block in iter(lambda: f.read(1 << 20), b''):
            h.update(block)
    return h.hexdigest()

def fetch_file(cache, name, url, sha, offline=False):
    path = os.path.join(cache, name)
    if offline:
        if not os.path.exists(path) or sha256_of(path) != sha:
            raise ValueError(f'{path}: missing or wrong SHA-256')
        return path
    if os.path.exists(path) and sha256_of(path) != sha:
        log(name, 'in the cache is not the copy this script expects; downloading it again')
        os.remove(path)
    if not os.path.exists(path):
        log('downloading', name)
        body = get(url, gunzip=False)
        if body is None:
            sys.exit(f'{url}: not found (the source repository may be gone; see the header for Software Heritage)')
        if hashlib.sha256(body).hexdigest() != sha:
            sys.exit(f'{url}: SHA-256 differs from the one this script expects; not used')
        with open(path + '.tmp', 'wb') as f:
            f.write(body)
        os.replace(path + '.tmp', path)
    return path

# ---- full copies -------------------------------------------------------------------------------------------

def read_gts(path):
    """{headword: [meaning, ...]} from a JSON list or JSON Lines of TDK /gts entries, in a .tar.gz."""
    with tarfile.open(path) as t:
        raw = t.extractfile(next(m for m in t.getmembers() if m.isfile())).read().decode('utf-8').strip()
    items = json.loads(raw) if raw.startswith('[') else (json.loads(l) for l in raw.splitlines() if l.strip())
    out = {}
    for e in sorted(items, key=lambda e: (number(e, 'kac'), number(e, 'madde_id'))):
        w = (e.get('madde') or '').strip()
        if w:
            ms = sorted(e.get('anlamlarListe') or [], key=lambda m: number(m, 'anlam_sira'))
            out.setdefault(w, []).extend(m['anlam'].strip() for m in ms if m.get('anlam'))
    return out

def number(row, key):
    try:
        return int(row.get(key) or 0)
    except (ValueError, TypeError):
        return 0

def read_2007(path):
    db = sqlite3.connect(Path(path).resolve().as_uri() + '?mode=ro', uri=True)
    rows = db.execute(
        'SELECT m.WORD_ID, m.MULT_NO, m.HEAD_MULT, s.MEANING FROM WORDMULT m LEFT JOIN SENSES s '
        'ON s.WORD_ID = m.WORD_ID AND s.MULT_NO = m.MULT_NO '
        'ORDER BY CAST(m.WORD_ID AS INTEGER), CAST(m.MULT_NO AS INTEGER), CAST(s.SENSE_NO AS INTEGER)').fetchall()
    db.close()
    # An entry's idioms and compounds (MULT_NO > 0) with their first meaning, for a main meaning that
    # only points to them ("Kişi adı olarak aşağıdaki deyimlerde geçer", Ali): the later editions name
    # them in the meaning itself, and without them the 2007 text says nothing.
    subs = {}
    for wid, mult, w, meaning in rows:
        if mult != '0' and w and meaning and meaning.strip():
            m = re.fullmatch(r'"(.+)" anlamında kullanılır', meaning.strip())
            subs.setdefault(wid, {}).setdefault(w.strip(), m.group(1) if m else meaning.strip())
    # A headword with its own entry (MULT_NO 0) is not also the idiom sub-entry of another word:
    # "sağlı sollu" is word 43625 and sub-entry 12 of word 43534, whose gloss is that word's own.
    own = {(w or '').strip() for _, mult, w, _ in rows if mult == '0'}
    out = {}
    for wid, mult, w, meaning in rows:
        w = (w or '').strip()
        if w:
            out.setdefault(w, [])
            if mult != '0' and w in own:
                continue
            if meaning and meaning.strip():
                meaning = meaning.strip()
                if w == 'kök işareti' and meaning == ROOT_2007:
                    meaning = ROOT_FIXED
                if mult == '0' and 'aşağıdaki' in meaning and meaning.endswith('geçer') and subs.get(wid):
                    meaning = meaning.replace('aşağıdaki', 'şu') + ': ' + '; '.join(
                        f'{k} ("{v}")' for k, v in subs[wid].items())
                out[w].append(meaning)
    return out

def load_copies(cache, offline=False):
    """All versions and spelling candidates originate from these checksum-pinned editions."""
    copies, incomplete = [], []
    for date, name, url, sha, kind in DUMPS:
        path = fetch_file(cache, name, url, sha, offline)
        d = read_2007(path) if kind == 'tdk2007' else read_gts(path)
        for w, ms in d.items():
            cleaned = []
            for raw in ms:
                t = clean_gloss(raw, w)
                if INCOMPLETE.search(t) or t.endswith('…') or t.count('(') > t.count(')'):
                    incomplete.append((w, date, t))
                    t = INCOMPLETE.sub('', t).rstrip() + '…' if not t.endswith('…') else t
                if t:
                    cleaned.append(t)
            d[w] = cleaned
        log(f'{date}: {len(d)} headwords')
        copies.append((date, d))
    return copies, incomplete

# ---- the Wayback Machine -----------------------------------------------------------------------------------

CDX = 'https://web.archive.org/cdx/search/cdx?'
MAX_TRIES = 3  # captures of one word in one year that may turn out to hold no entry, before it is given up

def cdx(params):
    body = get(CDX + urllib.parse.urlencode(params, doseq=True))
    return [l.split(' ') for l in (body or b'').decode('utf-8', 'replace').splitlines() if l.strip()]

def headword_lists():
    """[(date, {headword})] from the captures of sozluk.gov.tr/autocomplete.json."""
    out = []
    for ts, digest in cdx({'url': 'sozluk.gov.tr/autocomplete.json', 'fl': 'timestamp,digest',
                           'filter': 'statuscode:200', 'collapse': 'digest'}):
        path = os.path.join(CACHE, f'autocomplete-{ts}.json')
        if not os.path.exists(path):
            body = get(f'https://web.archive.org/web/{ts}id_/https://sozluk.gov.tr/autocomplete.json',
                       lenient=True)
            time.sleep(1 / RATE)
            if not body:
                continue  # not there (or refused): not cached, so a later run asks again
            with open(path + '.tmp', 'wb') as f:
                f.write(body)
            os.replace(path + '.tmp', path)
        try:
            raw = open(path, 'rb').read()
            raw = gzip.decompress(raw) if raw[:2] == b'\x1f\x8b' else raw
            words = {x['madde'].strip() for x in json.loads(raw.decode('utf-8')) if x.get('madde')}
        except (ValueError, TypeError, KeyError, AttributeError):
            continue  # a capture that is not the list (an error page)
        if len(words) > 50000:
            out.append((f'{ts[:4]}-{ts[4:6]}-{ts[6:8]}', words))
    return out

def page_groups():
    """[[(timestamp, url, word)]]: the captures of each word in each year, oldest first."""
    rows = []
    for params, era in (
            ({'url': 'tdk.gov.tr/index.php', 'matchType': 'prefix', 'filter': ['statuscode:200', 'original:.*com_gts.*']},
             'gts'),
            ({'url': 'tdk.gov.tr/TR/Genel/SozBul.aspx', 'matchType': 'prefix', 'filter': 'statuscode:200'}, 'sozbul')):
        params = dict(params, fl='timestamp,original', to='2019')
        for ts, url in cdx(params):
            q = urllib.parse.parse_qs(urllib.parse.urlsplit(html.unescape(url)).query.replace('%20', '+'))
            k = {key.strip().lower(): v for key, v in q.items()}
            word = (k.get('kelime') or k.get('amp;kelime') or [''])[0].strip()
            if word:
                rows.append((ts, url, word))
    groups = {}
    for ts, url, word in sorted(rows):
        groups.setdefault((lower(word), ts[:4]), []).append((ts, url, word))
    return list(groups.values())

def text(fragment):
    t = re.sub(r'(?is)<[^>]+>', ' ', fragment)
    return ' '.join(html.unescape(t).replace('\xa0', ' ').split())

def headword(fragment):
    """A page's headword, without the number a homograph has after it: "zira (I)" is "zira"."""
    return re.sub(r'\s*\([IVX]+\)$', '', text(fragment))

def meaning(fragment):
    """A meaning's text, without the colon that leads into its example."""
    return text(fragment).rstrip(':').strip()

def parse_page(body):
    """{headword: [meaning, ...]} from one captured word page of either site, or {} when it holds none (the
    2009-2010 site loaded some answers by script, so their captures hold only the search form)."""
    t = body.decode('utf-8', 'replace')
    out = {}
    # 2012-2019: one table id='hor-minimalist-a' an entry; the headword in <thead>, a meaning a row.
    for table in re.findall(r"(?is)<table[^>]*id=['\"]?hor-minimalist-a['\"]?[^>]*>(.*?)</table>", t):
        head = re.search(r'(?is)<thead>.*?<b>(.*?)</b>', table)
        if not head:
            continue
        w = headword(head.group(1))
        if not w:
            continue
        out.setdefault(w, [])
        body_ = table[head.end():]
        for cell in re.findall(r'(?is)<td>(.*?)</td>', body_):
            first = re.split(r'(?i)<br\s*/?>', cell, maxsplit=1)[0]
            first = re.sub(r'(?is)^\s*\d+\.\s*', '', first)
            first = re.sub(r'(?is)^\s*<i>.*?</i>', '', first)  # the word class
            m = meaning(first)
            if m:
                out.setdefault(w, []).append(m)
    if out:
        return out
    # 2009-2011, in div SorguSonucu. An entry is a centred paragraph (the headword in red; a homograph's
    # number and the inflection in dark blue tags around it) and a table after it, a meaning a cell.
    res = re.search(r'(?is)<div id="ctl00_ContentPlaceHolder1_SorguSonucu">(.*?)</div>', t)
    if res:
        part = re.sub(r'(?is)<FONT color=DarkBlue>.*?</FONT>', '', res.group(1))
        for block in re.split(r'(?i)<P ALIGN=center>', part)[1:]:
            head = re.search(r'(?is)<FONT color=crimson>(.*?)</FONT>', block)
            if not head:
                continue
            w = headword(head.group(1))
            if w:
                out.setdefault(w, [])
            for cell in re.findall(r'(?is)<TD>(.*?)</TD>', block):
                first = re.split(r'(?i)<br\s*/?>', cell, maxsplit=1)[0]
                first = re.sub(r'(?is)<B>.*?</B>', '', first, count=1).replace('&nbsp;', ' ')
                first = re.sub(r'(?is)^\s*(<I>.*?</I>\s*)+', '', first)  # the word class: "sıfat, mecaz"
                m = meaning(first)
                if w and m:
                    out.setdefault(w, []).append(m)
    return out

def wayback_pages(cache):
    """Yield parsed pages with the original query, fetching what the cache lacks."""
    cache.execute('CREATE TABLE IF NOT EXISTS pages(ts TEXT, url TEXT, word TEXT, body BLOB, PRIMARY KEY(ts, url))')
    done = {(ts, u) for ts, u in cache.execute('SELECT ts, url FROM pages')}
    groups = page_groups()
    log(f'word pages: {len(done)} in the cache, {len(groups)} words in a year, at most {PER_YEAR} each '
        f'(a capture that holds no entry does not count; {MAX_TRIES} tries), at {RATE}/s')
    fetched = 0
    for g in groups:
        if LIMIT and fetched >= LIMIT:
            break
        got = tries = 0
        for ts, url, word in g:
            if got >= PER_YEAR or tries >= MAX_TRIES or (LIMIT and fetched >= LIMIT):
                break
            if (ts, url) in done:
                body = zlib.decompress(cache.execute('SELECT body FROM pages WHERE ts = ? AND url = ?',
                                                     (ts, url)).fetchone()[0])
            else:
                body = get(f'https://web.archive.org/web/{ts}id_/{url}', lenient=True) or b''
                cache.execute('INSERT OR REPLACE INTO pages VALUES (?,?,?,?)', (ts, url, word, zlib.compress(body, 9)))
                done.add((ts, url))
                fetched += 1
                if fetched % 50 == 0:
                    cache.commit()
                    log(f'  {fetched} fetched')
                time.sleep(1 / RATE)
            if page_words(word, parse_page(body)):
                got += 1
            else:
                tries += 1
    cache.commit()
    log(f'word pages: {fetched} fetched')
    pages, found = 0, 0
    for ts, word, body in cache.execute('SELECT ts, word, body FROM pages ORDER BY ts, url'):
        pages += 1
        got = parse_page(zlib.decompress(body))
        found += bool(got)
        yield word, f'{ts[:4]}-{ts[4:6]}-{ts[6:8]}', got
    log(f'word pages: {pages} in the cache, {found} with an entry')

# ---- build -------------------------------------------------------------------------------------------------

def version_rows(copies):
    seen = defaultdict(list)
    for date, entries in copies:
        for w, ms in entries.items():
            seen[w].append((date, ms))
    dates = [d for d, _ in copies]
    for w, rows in seen.items():
        forms = []  # [first, last, sources, meanings]
        for date, ms in rows:
            if not ms:
                continue
            source = f'copy {date[:4]}'
            if (forms and dates[dates.index(date) - 1] == forms[-1][1]
                    and same_form(forms[-1][3], ms)):
                forms[-1][1] = date
                forms[-1][2].append(source)
            else:
                forms.append([date, date, [source], ms])
        for first, last, sources, ms in forms:
            yield w, first, last, ','.join(sources), json.dumps(ms, ensure_ascii=False)

def page_words(word, got):
    """The headwords of a captured page that are the asked word's, when the page is about it: every
    entry on it is the word spelled with other case or circumflexes ("disk (I)" and "Disk (II)"), and
    one has meanings. Otherwise none (another word's page, a search form)."""
    key = sibling_key(word)
    if not got or any(sibling_key(w) != key for w in got):
        return []
    return [w for w in got if got[w]]

def sighting_rows(copies, pages):
    for asked, date, got in pages:
        interval = next(((a, b) for (lo, a), (hi, b) in zip(copies, copies[1:]) if lo < date < hi), None)
        if interval is None:
            continue
        for w in page_words(asked, got):
            ms = [t for raw in got[w] if (t := clean_gloss(raw, w)) and '\ufffd' not in t
                  and not INCOMPLETE.search(t) and not t.endswith('…')]
            if not ms:
                continue
            observed = Counter(map(plain, ms))
            partial = all(observed < Counter(map(plain, d.get(w, []))) for d in interval)
            yield w, date, json.dumps(ms, ensure_ascii=False), int(partial)

# Reviewed rejections beyond the structural hyphen and case checks. Keep reasons with the pairs.
SPELLING_DENY = {
    ('ahlât', 'Ahlat'): 'wild pear vs. place name',
    ('göl başı', 'Gölbaşı'): 'lakeside vs. place name',
}

def spelling_rejection(old, new, before, after):
    if (old, new) in SPELLING_DENY:
        return SPELLING_DENY[old, new]
    if old.startswith('-') != new.startswith('-') or old.endswith('-') != new.endswith('-'):
        return 'affix boundary differs'
    if old[0].isupper() != new[0].isupper():
        def points(ms, word):
            return any(fold(re.sub(r'\s*\([IVX]+\)$', '', m[1:].strip())) == fold(word)
                       for m in ms if m.startswith('►'))
        if not (set(map(plain, before)) & set(map(plain, after))
                or points(before, new) or points(after, old)):
            return 'case change without a shared or cross-referring gloss'
    return None

def copy_spelling_candidates(copies):
    """The old spelling disappears from the editions, the new one is present and stays."""
    present = defaultdict(list)
    for i, (_, d) in enumerate(copies):
        for w in d:
            present[w].append(i)
    newest = len(copies) - 1
    by_fold = defaultdict(list)
    for w in copies[-1][1]:
        by_fold[fold(w)].append(w)
    for old, seen in present.items():
        last = seen[-1]
        if last == newest:
            continue
        for new in by_fold[fold(old)]:
            if same_spelling(old, new) or not fold(old):
                continue
            # A pre-existing spelling that survived is not, by itself, a replacement.
            first = next((i for i in present[new] if i > last), None)
            if first is None or present[new] != list(range(first, newest + 1)):
                continue
            yield old, new, last, first

def spelling_rows(copies, sightings=(), lists=()):
    candidates = list(copy_spelling_candidates(copies))
    wanted = {w for old, new, _, _ in candidates for w in (old, new)}
    dates = defaultdict(set)
    for w, date, _, _ in sightings:
        if w in wanted:
            dates[w].add(date)
    for date, words in lists:
        for w in words & wanted:
            dates[w].add(date)
    for old, new, last, first in candidates:
        lo, before = copies[last]
        hi, after = copies[first]
        if spelling_rejection(old, new, before[old], after[new]):
            continue
        # Positive evidence can only tighten. A late old sighting contradicts the apparent
        # succession; keep the copy bracket rather than moving it or deleting a copy pair.
        if not any(d >= hi for d in dates[old]):
            old_seen = max((d for d in dates[old] if lo < d < hi), default=lo)
            new_seen = min((d for d in dates[new] if old_seen < d < hi), default=hi)
            lo, hi = old_seen, new_seen
        yield old, new, lo, hi

def write_history(out, copies, incomplete, sightings=(), lists=(), wayback=False):
    sightings = list(sightings)
    pairs = sorted(spelling_rows(copies, sightings, lists))
    out.executescript('''
        CREATE TABLE versions(word TEXT NOT NULL, first TEXT NOT NULL, last TEXT NOT NULL, sources TEXT NOT NULL,
                              meanings TEXT NOT NULL);
        CREATE INDEX versions_word ON versions(word);
        CREATE TABLE spellings(old TEXT NOT NULL, new TEXT NOT NULL, last_old TEXT NOT NULL, first_new TEXT NOT NULL);
        CREATE INDEX spellings_old ON spellings(old);
        CREATE INDEX spellings_new ON spellings(new);
        CREATE TABLE sightings(word TEXT NOT NULL, date TEXT NOT NULL, meanings TEXT NOT NULL, partial INTEGER NOT NULL,
                               PRIMARY KEY(word, date, meanings));
        CREATE TABLE incomplete_glosses(word TEXT NOT NULL, date TEXT NOT NULL, meaning TEXT NOT NULL);
        CREATE TABLE siblings(key TEXT NOT NULL, word TEXT NOT NULL, PRIMARY KEY(key, word));
        CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT);
    ''')
    out.executemany('INSERT INTO versions VALUES (?,?,?,?,?)', version_rows(copies))
    out.executemany('INSERT INTO spellings VALUES (?,?,?,?)', pairs)
    out.executemany('INSERT OR IGNORE INTO sightings VALUES (?,?,?,?)', sightings)
    out.executemany('INSERT INTO incomplete_glosses VALUES (?,?,?)', incomplete)
    out.executemany('INSERT INTO siblings VALUES (?,?)', (
        (sibling_key(w), w) for w in sorted({w for _, d in copies for w in d})
    ))
    meta = {'built': time.strftime('%Y-%m-%d %H:%M:%S'), 'copies': ', '.join(d for d, _ in copies),
            'headword_lists': str(len(lists)), 'wayback': 'yes' if wayback else 'no', 'lineage': '1'}
    out.executemany('INSERT INTO meta VALUES (?,?)', meta.items())
    return len(pairs)

def main():
    if '--offline' in sys.argv and WAYBACK:
        sys.exit('--offline requires --no-wayback')
    os.makedirs(CACHE, exist_ok=True)
    copies, incomplete = load_copies(CACHE, offline='--offline' in sys.argv)
    lists, sightings = [], []
    if WAYBACK:
        lists = headword_lists()
        log(f'headword lists: {len(lists)} dated captures')
        with sqlite3.connect(os.path.join(CACHE, 'wayback.sqlite')) as cache:
            sightings = list(sighting_rows(copies, wayback_pages(cache)))

    if os.path.exists(OUT + '.tmp'):
        os.remove(OUT + '.tmp')
    out = sqlite3.connect(OUT + '.tmp')
    n_pairs = write_history(out, copies, incomplete, sightings, lists, WAYBACK)
    n_versions, n_words = out.execute('SELECT COUNT(*), COUNT(DISTINCT word) FROM versions').fetchone()
    out.commit()
    out.execute('VACUUM')
    out.close()
    os.replace(OUT + '.tmp', OUT)
    log(f'{OUT}: {n_words} headwords, {n_versions} versions, {n_pairs} spelling changes, '
        f'{len(sightings)} sightings, {len(incomplete)} incomplete gloss occurrences '
        f'({os.path.getsize(OUT) / 1e6:.1f} MB)')

if __name__ == '__main__':
    main()
