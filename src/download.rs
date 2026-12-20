//! The offline dictionary: TDK's full entries in the shape of `/gts-yeni`, as one SQLite file
//! ([`GTSY`], `gtsy.sqlite`), published by the crawl's server and kept current there. This module
//! asks the server what its newest snapshot is, downloads it, checks it and puts it in the app's
//! data folder.
//!
//! The work is split so that nothing blocks the window and no open file is replaced: [`run`] is
//! the worker (it asks, downloads and checks, and leaves a checked file as `gtsy.sqlite.new`), and
//! [`install_extra`] puts that file in place. The caller closes its own connection to
//! `gtsy.sqlite` first, because Windows does not rename a file SQLite holds open. A checked file
//! that could not be put in place waits as `gtsy.sqlite.new` and [`install_extra_pending`] puts it
//! in place at the next start, before the database is opened.
//!
//! The server also publishes two smaller databases, fetched after the dictionary in the same
//! worker: [`REPLACED`], the entries TDK replaced or removed since the crawl began, and [`HISTORY`],
//! the archive of how entries read in earlier years (built by `tools/build-history.py`). Whatever
//! goes wrong with either never fails or holds up the dictionary.
//! The opt-in [`OZEL`] snapshot is staged separately, after those three, with streaming unpacking.
//!
//! The old dictionary (`gts.sqlite`, TDK's `/gts`) is no longer published or read: [`remove_old`]
//! deletes what an older version left of it at every start.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

/// The crawl's server (through a Cloudflare tunnel): `status.json`, `gtsy.sqlite.gz`,
/// `replaced.sqlite.gz`, `history.sqlite.gz` and `ozel.sqlite.gz`.
pub const BASE: &str = "https://sozluk.kweb.ovh";
/// The most an unpacked specialised snapshot may be: a broken or hostile file stops here, not at a
/// full disk.
const MAX_UNPACKED: u64 = 1 << 30;
/// The most an unpacked replaced-entries or history database may be (the archive is about 25 MB).
const MAX_EXTRA: u64 = 256 << 20;

/// Every request carries the program's own name; the server answers nothing else.
pub fn user_agent() -> String {
    format!("Sozluk/{}", env!("CARGO_PKG_VERSION"))
}

/// One published snapshot of the dictionary: when it was written and the SHA-256 of the unpacked
/// `gtsy.sqlite`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub written: String,
    pub sha256: String,
}

/// What the worker reports, in order: `Checking`, then `UpToDate`, or `Progress` (bytes of the
/// download so far and in all, when the server said) until `Ready`; `Failed` at any point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Checking,
    UpToDate(Snapshot),
    Progress(u64, Option<u64>),
    /// Downloaded and checked: `gtsy.sqlite.new` waits for [`install_extra`].
    Ready(Snapshot),
    Failed(String),
}

/// Reads a `status.json`: the dictionary's snapshot is its `gtsy` block's checksum (a 64-digit
/// hex `sha256`), written when the block's `newest_fetch` says (as [`installed`] names the file
/// in place), else when the top-level `written` does (an empty one counts as none; with neither,
/// `written` is empty). `None` without that checksum. The top-level `sha256` and `counts` (the old
/// `gts.sqlite`'s) are not read.
pub fn parse_status(json: &str) -> Option<Snapshot> {
    let sha256 = parse_extra_status(json, &GTSY)?;
    let v: Value = serde_json::from_str(json).ok()?;
    let written = [&v["gtsy"]["newest_fetch"], &v["written"]]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|w| !w.is_empty())
        .unwrap_or("")
        .to_string();
    Some(Snapshot { written, sha256 })
}

/// The checksum of an extra database in a `status.json` (its `<key>.sha256`, of the unpacked
/// file). Older servers have none.
pub fn parse_extra_status(json: &str, x: &Extra) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    let sha256 = v
        .get(x.status_key)?
        .get("sha256")?
        .as_str()?
        .trim()
        .to_ascii_lowercase();
    (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha256)
}

/// The whole of `status.json`, which is a few hundred bytes.
const STATUS_DEADLINE: Duration = Duration::from_secs(60);
/// The whole of one download. The largest (`gtsy.sqlite.gz`) is about 30 MB: this is time for it
/// at 16 KB/s. A connection that stalls stops sooner, at the read timeout.
const FILE_DEADLINE: Duration = Duration::from_secs(30 * 60);

/// The server answers each file itself (no redirect), so none is followed: an answer that
/// sends the download elsewhere is an error, not a second request to somewhere unknown.
fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(&user_agent())
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .redirects(0)
        .build()
}

/// A download's body as [`open_download`] gives it.
type Body = Counting<Box<dyn Read + Send>, fn(u64) -> bool>;

/// Opens a download: the body (stopped at [`FILE_DEADLINE`]) and its length when the server
/// said.
fn open_download(name: &str) -> Result<(Body, Option<u64>), String> {
    let resp = agent()
        .get(&format!("{BASE}/{name}"))
        .call()
        .map_err(status_of)?;
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());
    let keep_going: fn(u64) -> bool = |_| true;
    Ok((
        Counting::new(Box::new(resp.into_reader()), keep_going),
        total,
    ))
}

pub(crate) fn status_of(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
        e => e.to_string(),
    }
}

/// Asks the server for its newest snapshot (blocking); gives the whole `status.json` too.
fn remote() -> Result<(Snapshot, String), String> {
    let body = agent()
        .get(&format!("{BASE}/status.json"))
        .timeout(STATUS_DEADLINE)
        .call()
        .map_err(status_of)?
        .into_string()
        .map_err(|e| e.to_string())?;
    let snap =
        parse_status(&body).ok_or_else(|| "the server's status is not readable".to_string())?;
    Ok((snap, body))
}

/// A download's body: counts the bytes read through it and tells `tell` (which says `false`
/// when nobody wants the download any more: the window is gone), and stops at its deadline.
pub(crate) struct Counting<R, F> {
    inner: R,
    read: u64,
    tell: F,
    deadline: Instant,
}

impl<R, F> Counting<R, F> {
    fn new(inner: R, tell: F) -> Self {
        Self::within(FILE_DEADLINE, inner, tell)
    }

    /// As [`Counting::new`], stopped after `time`.
    pub(crate) fn within(time: Duration, inner: R, tell: F) -> Self {
        Self {
            inner,
            read: 0,
            tell,
            deadline: Instant::now() + time,
        }
    }
}

/// Why a download stopped although the bytes so far were fine: the caller gave up.
const GIVEN_UP: &str = "the window was closed";

impl<R: Read, F: FnMut(u64) -> bool> Read for Counting<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if Instant::now() >= self.deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the download took too long",
            ));
        }
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        if !(self.tell)(self.read) {
            return Err(std::io::Error::other(GIVEN_UP));
        }
        Ok(n)
    }
}

/// Why a download did not become a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The bytes are wrong: not gzip, too large, another checksum, not the database. Asking
    /// again for the same published file gives the same bytes.
    Bad(String),
    /// The connection, the disk or the caller: the same file may come through next time.
    Retry(String),
}

impl Failure {
    pub(crate) fn why(self) -> String {
        match self {
            Self::Bad(why) | Self::Retry(why) => why,
        }
    }
}

impl From<Failure> for String {
    fn from(f: Failure) -> Self {
        f.why()
    }
}

/// Remembers whether a read error came from the download itself (the connection), not from the
/// gzip decoder reading it.
/// Also whether the download began as gzip does (its first two bytes, `1f 8b`).
struct Source<'a, R> {
    inner: R,
    seen: &'a std::cell::Cell<Seen>,
}

/// What [`Source`] saw of a download.
#[derive(Clone, Copy, Default)]
struct Seen {
    /// The download itself failed (the connection, or the caller gave up).
    failed: bool,
    /// The first bytes, as many as came (up to two).
    head: [u8; 2],
    len: usize,
}

impl Seen {
    fn gzip(self) -> bool {
        self.len == 2 && self.head == [0x1f, 0x8b]
    }
}

impl<R: Read> Read for Source<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut seen = self.seen.get();
        let result = self.inner.read(buf);
        match &result {
            Ok(n) => {
                for &b in &buf[..*n] {
                    if seen.len == 2 {
                        break;
                    }
                    seen.head[seen.len] = b;
                    seen.len += 1;
                }
            }
            Err(_) => seen.failed = true,
        }
        self.seen.set(seen);
        result
    }
}

/// Words a read error of an unpacking download: the connection's own, or the decoder's.
fn read_failure(e: &std::io::Error, seen: Seen) -> Failure {
    if seen.failed {
        if e.to_string() == GIVEN_UP {
            return Failure::Retry(GIVEN_UP.into());
        }
        Failure::Retry(format!("the download broke off: {e}"))
    } else if e.kind() == std::io::ErrorKind::UnexpectedEof && seen.gzip() {
        // A stream that ends in the middle: a connection closed early as much as a bad file.
        Failure::Retry(format!("the download ended early: {e}"))
    } else {
        Failure::Bad(format!("the file is not a valid gzip'd database: {e}"))
    }
}

/// Unpacks a gzip'd database from `gz` and checks that its SHA-256 is `sha256`. Gives the
/// database's bytes, or why not: the download broke off, not gzip, larger than `max`, or
/// another checksum.
pub fn unpack(gz: impl Read, sha256: &str, max: u64) -> Result<Vec<u8>, String> {
    let seen = std::cell::Cell::new(Seen::default());
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(Source {
        inner: gz,
        seen: &seen,
    })
    .take(max + 1)
    .read_to_end(&mut out)
    .map_err(|e| read_failure(&e, seen.get()).why())?;
    if out.len() as u64 > max {
        return Err("the file is larger than a dictionary can be".into());
    }
    if mdshared_app::update::sha256_hex(&out) != sha256 {
        return Err("the file's checksum is not the one published".into());
    }
    Ok(out)
}

/// The worker: asks for the newest snapshot and, unless it is the one installed (or already
/// waiting), downloads, checks and keeps it. Reports through `send`; stops early if `send` says
/// the window is gone (returns false). Returns the status body for a subsequent opt-in check.
pub fn run(dir: &Path, send: &dyn Fn(Event) -> bool) -> Result<String, String> {
    if !send(Event::Checking) {
        return Err("window closed".into());
    }
    let (snap, status) = match remote() {
        Ok(result) => result,
        Err(why) => {
            send(Event::Failed(why.clone()));
            return Err(why);
        }
    };
    let done = fetch(dir, send, snap, &status).unwrap_or_else(Event::Failed);
    if send(done) {
        Ok(status)
    } else {
        Err("window closed".into())
    }
}

fn fetch(
    dir: &Path,
    send: &dyn Fn(Event) -> bool,
    snap: Snapshot,
    status: &str,
) -> Result<Event, String> {
    // The dictionary's result is kept while the extras are tried: a failed dictionary download
    // does not stop the small databases (and theirs never touches it).
    let event = match fetch_gtsy(
        dir,
        status,
        |n, total| send(Event::Progress(n, total)),
        || open_download(&format!("{}.gz", GTSY.file)),
    ) {
        Ok(GtsyOutcome::Current) => Ok(Event::UpToDate(snap)),
        Ok(GtsyOutcome::Ready) => Ok(Event::Ready(snap)),
        // `parse_status` already asked for the block; a status without one is no snapshot.
        Ok(GtsyOutcome::Unpublished) => Err("the server publishes no dictionary".to_string()),
        Err(why) => Err(why),
    };
    for x in [&REPLACED, &HISTORY] {
        if let Some(sha256) = parse_extra_status(status, x) {
            // Whatever goes wrong here, the dictionary is as good as it was.
            let _ = fetch_extra(dir, x, &sha256);
        }
    }
    event
}

// ---- the extra databases ----------------------------------------------------------------------

/// A database the server publishes beside the dictionary: kept in the data folder as `file`,
/// fetched as `file.gz` when `status.json` names a new checksum under `status_key`.
pub struct Extra {
    /// `replaced.sqlite`
    pub file: &'static str,
    /// `replaced`: the name of its snapshot record (`replaced-snapshot.json`).
    stem: &'static str,
    status_key: &'static str,
    /// The tables a good file has.
    tables: &'static [(&'static str, &'static str)],
}

/// The entries TDK replaced or removed since the crawl began.
pub const REPLACED: Extra = Extra {
    file: "replaced.sqlite",
    stem: "replaced",
    status_key: "replaced",
    tables: &[("replaced", "word, data, fetched, replaced, now")],
};

/// How entries read in earlier years (`tools/build-history.py`).
pub const HISTORY: Extra = Extra {
    file: "history.sqlite",
    stem: "history",
    status_key: "history",
    tables: &[
        ("versions", "word, first, last, sources, meanings"),
        ("spellings", "old, new, last_old, first_new"),
    ],
};

pub const OZEL: Extra = Extra {
    file: "ozel.sqlite",
    stem: "ozel",
    status_key: "ozel",
    tables: &[
        ("ozel", "word, dictionary, status, data, fetched"),
        (
            "ozel_seed",
            "dictionary, headword, search_text, data, fetched",
        ),
        ("ozel_words", "word"),
    ],
};

/// TDK's `/gts-yeni` entries (see [`GtsySnapshot`]).
pub const GTSY: Extra = Extra {
    file: "gtsy.sqlite",
    stem: "gtsy",
    status_key: "gtsy",
    tables: &[("gtsy", "word, status, data, fetched")],
};

impl Extra {
    fn path(&self, dir: &Path, suffix: &str) -> PathBuf {
        dir.join(format!("{}{suffix}", self.file))
    }
}

fn extra_record(sha256: &str) -> String {
    serde_json::json!({ "sha256": sha256 }).to_string()
}

fn read_extra_record(path: &Path) -> Option<String> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    v.get("sha256")?.as_str().map(str::to_string)
}

/// The checksum of the file in place, as recorded when it was installed.
pub fn extra_installed(dir: &Path, x: &Extra) -> Option<String> {
    x.path(dir, "")
        .is_file()
        .then(|| read_extra_record(&dir.join(format!("{}-snapshot.json", x.stem))))?
}

/// The checksum of a checked `<file>.new` waiting to be put in place.
pub fn extra_pending(dir: &Path, x: &Extra) -> Option<String> {
    x.path(dir, ".new")
        .is_file()
        .then(|| read_extra_record(&x.path(dir, ".new.json")))?
}

/// Whether the file at `path` is a database SQLite can read with the tables `x` has.
pub fn check_extra(path: &Path, x: &Extra) -> Result<(), String> {
    use rusqlite::{Connection, OpenFlags};
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    let ok: String = c
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if ok != "ok" {
        return Err(format!("the database is damaged ({ok})"));
    }
    for (table, columns) in x.tables {
        c.query_row(
            &format!("SELECT COUNT(*) FROM (SELECT {columns} FROM {table} LIMIT 1)"),
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Keeps `bytes` (the unpacked database) as `<file>.new`, if it is one.
pub fn keep_extra(dir: &Path, x: &Extra, bytes: &[u8], sha256: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = x.path(dir, ".download");
    std::fs::write(&part, bytes).map_err(|e| e.to_string())?;
    if let Err(e) = check_extra(&part, x) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, x.path(dir, ".new")).map_err(|e| e.to_string())?;
    mdshared_app::settings::write_atomic(&x.path(dir, ".new.json"), &extra_record(sha256))
        .map_err(|e| e.to_string())
}

/// Puts the waiting `<file>.new` in place. Nothing may hold the file open.
pub fn install_extra(dir: &Path, x: &Extra) -> Result<String, String> {
    let sha256 = extra_pending(dir, x).ok_or("no downloaded file is waiting")?;
    let record = std::fs::read_to_string(x.path(dir, ".new.json")).map_err(|e| e.to_string())?;
    let (db, new, prev) = (x.path(dir, ""), x.path(dir, ".new"), x.path(dir, ".prev"));
    if db.exists() {
        std::fs::rename(&db, &prev).map_err(|e| e.to_string())?;
    }
    if let Err(e) = std::fs::rename(&new, &db) {
        if prev.exists() && !db.exists() {
            let _ = std::fs::rename(&prev, &db);
        }
        return Err(e.to_string());
    }
    let _ = std::fs::remove_file(&prev);
    let _ = mdshared_app::settings::write_atomic(
        &dir.join(format!("{}-snapshot.json", x.stem)),
        &record,
    );
    let _ = std::fs::remove_file(x.path(dir, ".new.json"));
    Ok(sha256)
}

/// [`install_extra`] for a file left waiting; call before opening the database.
pub fn install_extra_pending(dir: &Path, x: &Extra) -> Option<String> {
    extra_pending(dir, x).and_then(|_| install_extra(dir, x).ok())
}

/// Downloads the file unless it is the one in place (or waiting).
fn fetch_extra(dir: &Path, x: &Extra, sha256: &str) -> Result<(), String> {
    if extra_installed(dir, x).as_deref() == Some(sha256)
        || extra_pending(dir, x).as_deref() == Some(sha256)
    {
        return Ok(());
    }
    let (body, _) = open_download(&format!("{}.gz", x.file))?;
    let bytes = unpack(body, sha256, MAX_EXTRA)?;
    keep_extra(dir, x, &bytes, sha256)
}

// ---- the opt-in specialised snapshot ---------------------------------------------------------

// Unlike the small history files, this snapshot uses disk, not a Vec the size of the file.
const MAX_OZEL: u64 = MAX_UNPACKED;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OzelSnapshot {
    pub sha256: String,
    pub entries: Option<u64>,
    pub words_cached: Option<u64>,
    pub words_total: Option<u64>,
    pub seed: Option<Value>,
    pub written: String,
}

#[derive(Debug)]
pub enum OzelEvent {
    Checking,
    Progress(u64, Option<u64>),
    Ready,
    Current,
    Unpublished,
    Failed(String),
    Cancelled,
}

impl OzelSnapshot {
    fn parse(json: &str) -> Option<Self> {
        let sha256 = parse_extra_status(json, &OZEL)?;
        let v: Value = serde_json::from_str(json).ok()?;
        Some(Self::from_fields(sha256, &v["ozel"], &v["written"]))
    }

    fn from_fields(sha256: String, fields: &Value, written: &Value) -> Self {
        Self {
            sha256,
            entries: fields["entries"].as_u64(),
            words_cached: fields["words_cached"].as_u64(),
            words_total: fields["words_total"].as_u64(),
            seed: fields.get("seed").filter(|v| !v.is_null()).cloned(),
            written: written.as_str().unwrap_or("").to_string(),
        }
    }

    pub fn coverage(&self) -> Option<(u64, u64)> {
        self.words_cached.zip(self.words_total)
    }

    fn record(&self) -> String {
        serde_json::json!({
            "sha256": self.sha256,
            "entries": self.entries,
            "words_cached": self.words_cached,
            "words_total": self.words_total,
            "seed": self.seed,
            "written": self.written,
        })
        .to_string()
    }
}

pub fn ozel_installed(dir: &Path) -> Option<OzelSnapshot> {
    if !OZEL.path(dir, "").is_file() {
        return None;
    }
    read_ozel_record(&dir.join("ozel-snapshot.json"))
}

fn read_ozel_record(path: &Path) -> Option<OzelSnapshot> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    Some(OzelSnapshot::from_fields(
        v["sha256"].as_str()?.into(),
        &v,
        &v["written"],
    ))
}

/// Coverage may be corrected without changing the payload checksum. Don't re-fetch the file or
/// change its installation date just because the manifest gained counters.
fn refresh_ozel_record(
    path: &Path,
    mut previous: OzelSnapshot,
    next: &OzelSnapshot,
) -> Result<(), String> {
    let before = previous.clone();
    previous.entries = next.entries.or(previous.entries);
    previous.words_cached = next.words_cached.or(previous.words_cached);
    previous.words_total = next.words_total.or(previous.words_total);
    previous.seed = next.seed.clone().or(previous.seed);
    if previous != before {
        mdshared_app::settings::write_atomic(path, &previous.record())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The partial downloads a run may leave behind, one per file the worker fetches (and the old
/// dictionary's, which an older version fetched).
const PARTIALS: [&str; 5] = [
    "gts.sqlite.download",
    "gtsy.sqlite.download",
    "replaced.sqlite.download",
    "history.sqlite.download",
    "ozel.sqlite.download",
];

/// A partial younger than this may be one another Sözlük is writing right now (one started
/// with `--demo` shares the data folder, and an older version takes no lock): it is left alone.
/// A download writes as it goes, so a live one is never this old.
const PARTIAL_IDLE: Duration = Duration::from_secs(10 * 60);

/// Whether the partial at `path` is in use: another process holds the lock a download takes
/// while it writes, or it was written to within [`PARTIAL_IDLE`].
pub(crate) fn partial_in_use(path: &Path, now: std::time::SystemTime) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    if matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
        return true;
    }
    let _ = file.unlock();
    file.metadata()
        .and_then(|m| m.modified())
        .is_ok_and(|t| now.duration_since(t).map_or(true, |age| age < PARTIAL_IDLE))
}

/// Called once at start, before the databases are opened, even when the dictionaries are
/// switched off: deletes the partial downloads a crash or a closed window left, never one that
/// is being written ([`partial_in_use`]), and the specialised snapshot's `.prev` beside an
/// installed file.
pub fn clean_startup(dir: &Path) {
    let now = std::time::SystemTime::now();
    for name in PARTIALS {
        let path = dir.join(name);
        if path.is_file() && !partial_in_use(&path, now) {
            let _ = remove_if_present(&path);
        }
    }
    if OZEL.path(dir, "").is_file() {
        let _ = remove_if_present(&OZEL.path(dir, ".prev"));
    }
}

fn ozel_files(dir: &Path) -> std::io::Result<impl Iterator<Item = std::io::Result<PathBuf>>> {
    Ok(std::fs::read_dir(dir)?.filter_map(|entry| match entry {
        Ok(entry)
            if entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(OZEL.file.as_bytes()) =>
        {
            match entry.file_type() {
                Ok(kind) if kind.is_file() || kind.is_symlink() => Some(Ok(entry.path())),
                Ok(_) => None,
                Err(e) => Some(Err(e)),
            }
        }
        Ok(_) => None,
        Err(e) => Some(Err(e)),
    }))
}

pub fn has_ozel_files(dir: &Path) -> bool {
    ozel_files(dir).is_ok_and(|mut files| files.any(|file| file.is_ok()))
}

pub fn delete_ozel(dir: &Path) -> std::io::Result<()> {
    // Don't remove SQLite sidecars if the database itself is still locked.
    remove_if_present(&OZEL.path(dir, ""))?;
    match ozel_files(dir) {
        Ok(files) => {
            for file in files {
                remove_if_present(&file?)?;
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    remove_if_present(&dir.join("ozel-snapshot.json"))
}

/// Run last, with the status from the main worker, or by itself for the specialised card.
pub fn run_ozel(
    dir: &Path,
    enabled: &AtomicBool,
    status: Option<Result<String, String>>,
    send: &dyn Fn(OzelEvent) -> bool,
) {
    let allowed = || enabled.load(Ordering::Relaxed);
    if !allowed() || !send(OzelEvent::Checking) {
        send(OzelEvent::Cancelled);
        return;
    }
    let result = status
        .unwrap_or_else(|| remote().map(|(_, status)| status))
        .and_then(|status| {
            fetch_ozel(dir, &status, &allowed, send, || {
                open_download(&format!("{}.gz", OZEL.file))
            })
        });
    let event = if allowed() {
        result.unwrap_or_else(OzelEvent::Failed)
    } else {
        OzelEvent::Cancelled
    };
    send(event);
}

fn fetch_ozel<R: Read>(
    dir: &Path,
    status: &str,
    allowed: &dyn Fn() -> bool,
    tell: impl Fn(OzelEvent) -> bool,
    get: impl FnOnce() -> Result<(R, Option<u64>), String>,
) -> Result<OzelEvent, String> {
    if !allowed() {
        return Ok(OzelEvent::Cancelled);
    }
    let Some(snap) = OzelSnapshot::parse(status) else {
        return Ok(OzelEvent::Unpublished);
    };
    if let Some(previous) = ozel_installed(dir)
        && previous.sha256 == snap.sha256
    {
        refresh_ozel_record(&dir.join("ozel-snapshot.json"), previous, &snap)?;
        return Ok(OzelEvent::Current);
    }
    let note = OZEL.path(dir, ".new.json");
    if OZEL.path(dir, ".new").is_file()
        && let Some(previous) = read_ozel_record(&note)
        && previous.sha256 == snap.sha256
    {
        refresh_ozel_record(&note, previous, &snap)?;
        return Ok(OzelEvent::Ready);
    }
    let (gz, total) = get()?;
    let mut told = 0;
    if !tell(OzelEvent::Progress(0, total)) {
        return Ok(OzelEvent::Cancelled);
    }
    let gz = Counting::new(gz, |n| {
        if n >= told + (1 << 19) {
            told = n;
            return tell(OzelEvent::Progress(n, total));
        }
        true
    });
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = OZEL.path(dir, ".download");
    let unpacked = stream_unpack(gz, &part, &snap.sha256, MAX_OZEL, allowed);
    if matches!(&unpacked, Err(Failure::Retry(why)) if why == GIVEN_UP) {
        let _ = std::fs::remove_file(part);
        return Ok(OzelEvent::Cancelled);
    }
    let result = unpacked.map_err(Failure::why).and_then(|complete| {
        if !complete {
            return Ok(OzelEvent::Cancelled);
        }
        check_extra(&part, &OZEL)?;
        if !allowed() {
            return Ok(OzelEvent::Cancelled);
        }
        let new = OZEL.path(dir, ".new");
        // Don't leave a previous record beside different bytes on an interrupted replacement.
        if note.is_file() {
            std::fs::remove_file(&note).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&part, new).map_err(|e| e.to_string())?;
        mdshared_app::settings::write_atomic(&note, &snap.record()).map_err(|e| e.to_string())?;
        Ok(OzelEvent::Ready)
    });
    let _ = std::fs::remove_file(part);
    result
}

/// Unpacks `gz` to `path`, compared with the checksum `hex` as it goes. `Ok(false)` for
/// cancellation; a [`Failure::Bad`] only when the bytes themselves are wrong, a
/// [`Failure::Retry`] for the connection or the disk. The file is locked while it is written,
/// so that [`clean_startup`] in another Sözlük leaves it alone.
pub(crate) fn stream_unpack(
    gz: impl Read,
    path: &Path,
    hex: &str,
    max: u64,
    allowed: &dyn Fn() -> bool,
) -> Result<bool, Failure> {
    use std::io::{BufWriter, Write};
    let disk = |e: std::io::Error| Failure::Retry(format!("the file could not be written: {e}"));
    let file = std::fs::File::create(path).map_err(disk)?;
    // Advisory, and only for other processes' start-up cleaning: a failure is no reason to stop.
    let _ = file.try_lock();
    let mut out = BufWriter::new(file);
    let seen = std::cell::Cell::new(Seen::default());
    let mut gz = flate2::read::MultiGzDecoder::new(Source {
        inner: gz,
        seen: &seen,
    });
    let mut hash = mdshared_app::update::Sha256::new();
    let mut buf = [0; 64 * 1024];
    let mut size = 0;
    while allowed() {
        let n = gz
            .read(&mut buf)
            .map_err(|e| read_failure(&e, seen.get()))?;
        if n == 0 {
            let computed = hash
                .finish()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            if computed != hex {
                return Err(Failure::Bad(
                    "the file's checksum is not the one published".into(),
                ));
            }
            let file = out.into_inner().map_err(|e| disk(e.into_error()))?;
            file.sync_all().map_err(disk)?;
            // SQLite opens it next to check it; on Windows a held lock would keep it out.
            let _ = file.unlock();
            return Ok(true);
        }
        size += n as u64;
        if size > max {
            return Err(Failure::Bad(
                "the file is larger than a dictionary can be".into(),
            ));
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(disk)?;
    }
    Ok(false)
}

// ---- gtsy.sqlite: the dictionary, TDK's `/gts-yeni` --------------------------------------------

// A real one is larger than the old dictionary (its items are two to four times bigger: about
// 180 MiB unpacked, where the old one is 44 MiB). Room for three times that.
const MAX_GTSY: u64 = 512 << 20;

/// The checksums of downloads that failed in this run, with why: asking again for the same file
/// would only fail the same way and cost the full download each time.
static GTSY_FAILED: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// What `status.json`'s `gtsy` block says, and what is kept of it beside the installed file
/// (`gtsy-snapshot.json`): the file's checksum, how many entries it has, when the newest one was
/// fetched, and whether every word is in it (`complete`, which never goes back to false on the
/// server).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GtsySnapshot {
    pub sha256: String,
    pub entries: Option<u64>,
    /// How many words the server's crawl covers (`words`).
    pub words: Option<u64>,
    pub newest_fetch: Option<String>,
    pub complete: bool,
}

impl GtsySnapshot {
    /// The `gtsy` block of a `status.json`; `None` when there is none or it has no checksum.
    pub fn parse(status: &str) -> Option<Self> {
        let sha256 = parse_extra_status(status, &GTSY)?;
        let v: Value = serde_json::from_str(status).ok()?;
        Some(Self::from_fields(sha256, &v["gtsy"]))
    }

    fn from_fields(sha256: String, f: &Value) -> Self {
        Self {
            sha256,
            entries: f["entries"].as_u64(),
            words: f["words"].as_u64(),
            newest_fetch: f["newest_fetch"]
                .as_str()
                .filter(|w| !w.is_empty())
                .map(str::to_string),
            complete: f["complete"].as_bool().unwrap_or(false),
        }
    }

    fn record(&self) -> String {
        serde_json::json!({
            "sha256": self.sha256,
            "entries": self.entries,
            "words": self.words,
            "newest_fetch": self.newest_fetch,
            "complete": self.complete,
        })
        .to_string()
    }
}

fn read_gtsy_record(path: &Path) -> Option<GtsySnapshot> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    Some(GtsySnapshot::from_fields(v["sha256"].as_str()?.into(), &v))
}

/// The snapshot of the `gtsy.sqlite` in place, as recorded when it was installed.
pub fn gtsy_installed(dir: &Path) -> Option<GtsySnapshot> {
    GTSY.path(dir, "")
        .is_file()
        .then(|| read_gtsy_record(&dir.join("gtsy-snapshot.json")))?
}

/// The snapshot of a checked `gtsy.sqlite.new` waiting to be put in place.
pub fn gtsy_pending(dir: &Path) -> Option<GtsySnapshot> {
    GTSY.path(dir, ".new")
        .is_file()
        .then(|| read_gtsy_record(&GTSY.path(dir, ".new.json")))?
}

/// Rewrites a record whose file stays when the status says more of it now (`complete` turns true
/// without the checksum changing only if the server publishes it so; the counters change often).
fn refresh_gtsy_record(
    path: &Path,
    previous: &GtsySnapshot,
    next: &GtsySnapshot,
) -> Result<(), String> {
    let merged = GtsySnapshot {
        sha256: previous.sha256.clone(),
        entries: next.entries.or(previous.entries),
        words: next.words.or(previous.words),
        newest_fetch: next.newest_fetch.clone().or(previous.newest_fetch.clone()),
        // `complete` never goes back.
        complete: previous.complete || next.complete,
    };
    if &merged != previous {
        mdshared_app::settings::write_atomic(path, &merged.record()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// What the worker did about `gtsy.sqlite`.
#[derive(Debug, PartialEq, Eq)]
pub enum GtsyOutcome {
    /// The status has no `gtsy` block.
    Unpublished,
    /// The file in place is the published one.
    Current,
    /// A checked `gtsy.sqlite.new` waits for [`install_extra`].
    Ready,
}

/// Asks nothing of the network itself: `get` opens the download (and says how long it is). The
/// file is unpacked straight to disk (`gtsy.sqlite.download`), compared with the published
/// checksum, checked, and kept as `gtsy.sqlite.new` beside its record. Whatever goes wrong, only
/// `gtsy.sqlite.download` and the waiting `.new` are touched: never the file in place, and no
/// other database.
fn fetch_gtsy<R: Read>(
    dir: &Path,
    status: &str,
    tell: impl Fn(u64, Option<u64>) -> bool,
    get: impl FnOnce() -> Result<(R, Option<u64>), String>,
) -> Result<GtsyOutcome, String> {
    let Some(snap) = GtsySnapshot::parse(status) else {
        return Ok(GtsyOutcome::Unpublished);
    };
    // The record says it is the published file; a file that no longer reads is fetched again.
    if let Some(previous) = gtsy_installed(dir)
        && previous.sha256 == snap.sha256
        && check_gtsy_light(&GTSY.path(dir, "")).is_ok()
    {
        refresh_gtsy_record(&dir.join("gtsy-snapshot.json"), &previous, &snap)?;
        return Ok(GtsyOutcome::Current);
    }
    let note = GTSY.path(dir, ".new.json");
    if let Some(previous) = gtsy_pending(dir)
        && previous.sha256 == snap.sha256
    {
        refresh_gtsy_record(&note, &previous, &snap)?;
        return Ok(GtsyOutcome::Ready);
    }
    if let Some((_, why)) = GTSY_FAILED
        .lock()
        .ok()
        .and_then(|f| f.iter().find(|(s, _)| *s == snap.sha256).cloned())
    {
        return Err(why);
    }
    let (gz, total) = get()?;
    let mut told = 0;
    let gz = Counting::new(gz, |n| {
        // A report every half megabyte is plenty for a progress bar.
        if n >= told + (1 << 19) {
            told = n;
            return tell(n, total);
        }
        true
    });
    let retry = |e: std::io::Error| Failure::Retry(e.to_string());
    std::fs::create_dir_all(dir).map_err(retry)?;
    let part = GTSY.path(dir, ".download");
    let result = stream_unpack(gz, &part, &snap.sha256, MAX_GTSY, &|| true).and_then(|_| {
        // The bytes are the published ones: a file SQLite cannot read was published so.
        check_extra(&part, &GTSY).map_err(Failure::Bad)?;
        // Not a previous record beside different bytes if this is interrupted.
        if note.is_file() {
            std::fs::remove_file(&note).map_err(retry)?;
        }
        std::fs::rename(&part, GTSY.path(dir, ".new")).map_err(retry)?;
        mdshared_app::settings::write_atomic(&note, &snap.record()).map_err(retry)?;
        Ok(GtsyOutcome::Ready)
    });
    let _ = std::fs::remove_file(part);
    // Only a file that is wrong in itself is not asked for again in this run: a dropped
    // connection, a full disk or a closed window may well go through next time.
    if let Ok(mut failed) = GTSY_FAILED.lock() {
        failed.retain(|(s, _)| *s != snap.sha256);
        if let Err(Failure::Bad(why)) = &result {
            failed.push((snap.sha256.clone(), why.clone()));
        }
    }
    result.map_err(Failure::why)
}

/// A cheap look at an installed `gtsy.sqlite` before it is taken as the published one: it opens,
/// and [`crate::dict::gtsy_reads`] (as the store looks at it when it opens). The download was
/// compared with its checksum and `quick_check`ed before it was kept.
fn check_gtsy_light(path: &Path) -> Result<(), String> {
    use rusqlite::{Connection, OpenFlags};
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    crate::dict::gtsy_reads(&c)
}

/// What an older version left of the old dictionary (`gts.sqlite`, TDK's `/gts`) in the data
/// folder, the database first. Its partial download (`gts.sqlite.download`) is swept with the
/// others ([`clean_startup`]), never while another Sözlük may be writing it.
const OLD_FILES: [&str; 5] = [
    "gts.sqlite",
    "gts.sqlite.prev",
    "gts.sqlite.new",
    "gts.sqlite.new.json",
    "gts-snapshot.json",
];

/// Called once at start, before the databases are opened, whatever else the folder holds (even no
/// `gtsy.sqlite`: the app then has no offline dictionary until a check downloads one): deletes
/// what is left of the old dictionary, which nothing reads any more (an install of 0.10.0 that
/// never saw `gtsy.complete` still has the 40 MB file), and the old endpoint's answers in the cache
/// of live answers (`live-cache.sqlite`'s `gts` table). `replaced.sqlite` is not part of it.
/// Whether the old database was there and is gone.
pub fn remove_old(dir: &Path) -> bool {
    let db = dir.join(OLD_FILES[0]);
    let existed = db.exists();
    // The database first: if it cannot go (another Sözlük has it open), its records and the
    // cache's old table stay with it, and the next start tries again.
    if remove_if_present(&db).is_err() {
        return false;
    }
    drop_old_answers(&dir.join("live-cache.sqlite"));
    for f in &OLD_FILES[1..] {
        let _ = remove_if_present(&dir.join(f));
    }
    existed
}

/// 0.10.0 also read `gts.sqlite` beside the program (a copy put there by hand; it wrote nothing
/// there itself), so that one goes too, at start and outside `--demo`, as [`remove_old`]'s. Nothing
/// else is touched there: the folder is not the app's.
pub fn remove_old_beside_program() {
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.parent()
    {
        let _ = remove_if_present(&d.join(OLD_FILES[0]));
    }
}

/// Drops the table of the old endpoint's answers from a cache of live answers, if it has one.
/// A read-only look comes first, so that a cache without it (every start after the first) is not
/// opened for writing; and neither waits for a lock another process holds (the next start tries
/// again). The cache is a cache: whatever goes wrong leaves it as it was.
fn drop_old_answers(cache: &Path) {
    use rusqlite::{Connection, OpenFlags};
    if !cache.is_file() {
        return;
    }
    let open = |flags| {
        let c = Connection::open_with_flags(cache, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
        c.busy_timeout(Duration::ZERO).ok()?;
        Some(c)
    };
    let has_old = open(OpenFlags::SQLITE_OPEN_READ_ONLY).is_some_and(|c| {
        c.query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'gts'",
            [],
            |_| Ok(()),
        )
        .is_ok()
    });
    if has_old && let Some(c) = open(OpenFlags::SQLITE_OPEN_READ_WRITE) {
        let _ = c.execute_batch("DROP TABLE IF EXISTS gts");
    }
}

/// The dictionary in place, as recorded when it was installed: its checksum, written as the newest
/// fetch in it (empty when the record names none, as in [`parse_status`]).
pub fn installed(dir: &Path) -> Option<Snapshot> {
    let g = gtsy_installed(dir)?;
    Some(Snapshot {
        written: g.newest_fetch.unwrap_or_default(),
        sha256: g.sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sozluk-download-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    /// Writes `path` as a partial a crashed run left an hour ago.
    fn stale(path: &Path) {
        std::fs::write(path, b"partial").unwrap();
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
    }

    #[test]
    fn ozel_startup_cleans_partials_but_keeps_a_lone_previous_file() {
        let dir = temp("ozel-startup");
        let path = |suffix| OZEL.path(&dir, suffix);
        let write = |suffix| std::fs::write(path(suffix), b"fixture").unwrap();
        for suffix in [".prev", ".new", ".new.json"] {
            write(suffix);
        }
        stale(&path(".download"));
        clean_startup(&dir);
        assert!(!path(".download").exists());
        assert!(path(".prev").exists());
        write("");
        stale(&path(".download"));
        clean_startup(&dir);
        assert!(!path(".download").exists());
        assert!(!path(".prev").exists());
        for suffix in ["", ".new", ".new.json"] {
            assert!(path(suffix).exists());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn startup_sweeps_every_stale_partial_but_never_one_being_written() {
        let dir = temp("partials");
        for name in PARTIALS {
            stale(&dir.join(name));
        }
        // Another Sözlük (a `--demo` beside the real one) is downloading these two right now:
        // one holds the lock, the other was just written (an older version takes no lock).
        let locked = dir.join("gtsy.sqlite.download");
        let writer = std::fs::File::options().write(true).open(&locked).unwrap();
        writer.lock().unwrap();
        let fresh = dir.join("ozel.sqlite.download");
        std::fs::write(&fresh, b"being written").unwrap();
        // Finished files and other names are never partials.
        for keep in ["gtsy.sqlite", "gtsy.sqlite.new", "settings.ini.download"] {
            stale(&dir.join(keep));
        }
        // The lock is per open file, so a second handle in this process sees it as another
        // process would.
        clean_startup(&dir);
        let left: Vec<_> = PARTIALS.iter().filter(|n| dir.join(n).exists()).collect();
        assert_eq!(left, [&"gtsy.sqlite.download", &"ozel.sqlite.download"]);
        for keep in ["gtsy.sqlite", "gtsy.sqlite.new", "settings.ini.download"] {
            assert!(dir.join(keep).exists(), "{keep}");
        }
        // Once the writer is gone and the partial is old, it goes.
        drop(writer);
        stale(&locked);
        clean_startup(&dir);
        assert!(!locked.exists());
        assert!(fresh.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ozel_cancellation_stays_cancelled_even_if_the_switch_is_back_on() {
        let dir = temp("ozel-cancel");
        let bytes = gz(b"never installed");
        let status = serde_json::json!({
            "written": "2026-11-30 12:30:00",
            "ozel": {"sha256": sha(b"never installed")}
        });
        let switched_off = std::cell::Cell::new(false);
        let result = fetch_ozel(
            &dir,
            &status.to_string(),
            &|| !switched_off.replace(false),
            |event| {
                assert!(matches!(event, OzelEvent::Progress(0, _)));
                switched_off.set(true);
                true
            },
            || Ok((&bytes[..], None)),
        );
        assert!(
            !switched_off.get(),
            "stream observed the switch turning off"
        );
        assert!(matches!(result, Ok(OzelEvent::Cancelled)));
        assert!(!has_ozel_files(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ozel_skips_off_unpublished_and_unchanged_and_failed_download_is_isolated() {
        let d = temp("ozel");
        let status_for = |digest: &str, words_cached: u64| {
            serde_json::json!({
                "written": "2026-11-30 12:30:00",
                "ozel": {"sha256": digest, "entries": 2, "words_cached": words_cached,
                         "words_total": 451973, "seed": {"ads": 13603, "kisi-ad": 10686}}
            })
            .to_string()
        };
        let poll = |enabled, status: &str, content: Option<&[u8]>| {
            fetch_ozel(
                &d,
                status,
                &|| enabled,
                |_| true,
                || Ok((content.expect("must not fetch"), None)),
            )
        };
        let empty = status_for(&sha(b"bad"), 4);
        assert!(matches!(
            poll(false, &empty, None),
            Ok(OzelEvent::Cancelled)
        ));
        assert!(matches!(poll(true, "{}", None), Ok(OzelEvent::Unpublished)));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        for x in ["gts.sqlite", "replaced.sqlite", "history.sqlite"] {
            std::fs::write(d.join(x), x).unwrap();
            std::fs::write(d.join(format!("{x}.new")), format!("{x} pending")).unwrap();
        }
        let c = rusqlite::Connection::open(d.join("fixture.sqlite")).unwrap();
        c.execute_batch(
            "CREATE TABLE ozel(word TEXT, dictionary TEXT, status TEXT, data BLOB, fetched TEXT, PRIMARY KEY(word,dictionary));
             CREATE TABLE ozel_seed(dictionary, headword, search_text, data, fetched);
             CREATE TABLE ozel_words(word TEXT PRIMARY KEY);",
        ).unwrap();
        drop(c);
        let bytes = std::fs::read(d.join("fixture.sqlite")).unwrap();
        let good = status_for(&sha(&bytes), 4);
        let compressed = gz(&bytes);
        assert!(matches!(
            poll(true, &good, Some(&compressed)),
            Ok(OzelEvent::Ready)
        ));
        assert!(matches!(poll(true, &good, None), Ok(OzelEvent::Ready)));
        assert_eq!(install_extra(&d, &OZEL), Ok(sha(&bytes)));
        let installed = ozel_installed(&d).unwrap();
        assert_eq!(installed.entries, Some(2));
        assert_eq!(installed.coverage(), Some((4, 451_973)));
        assert_eq!(installed.seed.unwrap()["ads"], 13603);
        assert!(matches!(poll(true, &good, None), Ok(OzelEvent::Current)));
        let corrected = status_for(&sha(&bytes), 5);
        assert!(matches!(
            poll(true, &corrected, None),
            Ok(OzelEvent::Current)
        ));
        assert_eq!(ozel_installed(&d).unwrap().coverage(), Some((5, 451_973)));
        for wrong in [gz(b"bad"), compressed] {
            assert!(poll(true, &empty, Some(&wrong)).is_err());
        }
        assert_eq!(std::fs::read(d.join("ozel.sqlite")).unwrap(), bytes);
        assert!(!d.join("ozel.sqlite.download").exists());
        assert!(
            stream_unpack(
                &gz(b"abc")[..],
                &d.join("bounded"),
                &sha(b"abc"),
                2,
                &|| true
            )
            .is_err()
        );
        delete_ozel(&d).unwrap();
        for x in ["gts.sqlite", "replaced.sqlite", "history.sqlite"] {
            assert_eq!(std::fs::read_to_string(d.join(x)).unwrap(), x);
            assert_eq!(
                std::fs::read_to_string(d.join(format!("{x}.new"))).unwrap(),
                format!("{x} pending")
            );
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn ozel_streams_170_mib_to_disk_with_a_fixed_buffer() {
        const SIZE: u64 = 170 << 20;
        let d = temp("ozel-large");
        let gz_path = d.join("large.gz");
        let mut gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&gz_path).unwrap(),
            flate2::Compression::fast(),
        );
        let mut hash = mdshared_app::update::Sha256::new();
        let block = [0x5a; 64 * 1024];
        for _ in 0..(SIZE / block.len() as u64) {
            gz.write_all(&block).unwrap();
            hash.update(&block);
        }
        gz.finish().unwrap();
        let hex = hash
            .finish()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let out = d.join("large.sqlite.download");
        #[cfg(windows)]
        let before = working_set();
        assert!(
            stream_unpack(
                std::fs::File::open(&gz_path).unwrap(),
                &out,
                &hex,
                MAX_OZEL,
                &|| true,
            )
            .unwrap()
        );
        assert_eq!(std::fs::metadata(&out).unwrap().len(), SIZE);
        #[cfg(windows)]
        {
            let after = working_set();
            eprintln!(
                "170 MiB stream: Windows working set before={} B, after={} B, peak before={} B, peak after={} B",
                before.0, after.0, before.1, after.1
            );
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[cfg(windows)]
    fn working_set() -> (usize, usize) {
        use std::ffi::c_void;
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            len: u32,
            page_faults: u32,
            peak_working_set: usize,
            working_set: usize,
            remaining: [usize; 6],
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut c_void;
            fn K32GetProcessMemoryInfo(
                handle: *mut c_void,
                counters: *mut Counters,
                len: u32,
            ) -> i32;
        }
        let len = std::mem::size_of::<Counters>() as u32;
        let mut counters = Counters {
            len,
            ..Default::default()
        };
        // The process pseudo-handle is always valid. The buffer has the Win32 ABI's size/layout.
        assert_ne!(
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, len) },
            0
        );
        (counters.working_set, counters.peak_working_set)
    }

    fn sha(data: &[u8]) -> String {
        mdshared_app::update::sha256_hex(data)
    }

    #[test]
    fn a_status_is_read_from_its_gtsy_block_and_needs_no_old_checksum() {
        let digest = "AB".repeat(32);
        let with = |fields: &str| format!(r#"{{{fields}"gtsy":{{"sha256":"{digest}"}}}}"#);
        let snap = |written: &str| {
            Some(Snapshot {
                written: written.into(),
                sha256: "ab".repeat(32),
            })
        };
        // What the server publishes today: the old file's fields beside the block.
        let today = format!(
            r#"{{"written":"2026-12-12 04:00:00","sha256":"{}","counts":{{}},"gtsy":{{"sha256":"{digest}","newest_fetch":"2026-12-11 17:38:00","complete":true}}}}"#,
            "cd".repeat(32)
        );
        assert_eq!(parse_status(&today), snap("2026-12-11 17:38:00"));
        // Without them, as it may publish once no older version is in use.
        assert_eq!(parse_status(&with("")), snap(""));
        assert_eq!(
            parse_status(&with(r#""written":"2026-12-12 04:00:00","#)),
            snap("2026-12-12 04:00:00")
        );
        // An empty `newest_fetch` is none: the top-level `written` is used, else nothing.
        let empty = |fields: &str| {
            format!(r#"{{{fields}"gtsy":{{"sha256":"{digest}","newest_fetch":""}}}}"#)
        };
        assert_eq!(
            parse_status(&empty(r#""written":"2026-12-12 04:00:00","#)),
            snap("2026-12-12 04:00:00")
        );
        assert_eq!(parse_status(&empty(r#""written":"","#)), snap(""));
        assert_eq!(parse_status(&empty("")), snap(""));
        // The old file's checksum alone is no dictionary; nor is a block without a full checksum.
        for bad in [
            "",
            "[]",
            r#"{"written":"x"}"#,
            &format!(r#"{{"written":"x","sha256":"{}"}}"#, "ab".repeat(32)),
            r#"{"written":"x","gtsy":{"sha256":"abc"}}"#,
            &format!(r#"{{"gtsy":{{"sha256":"{}"}}}}"#, "zz".repeat(32)),
        ] {
            assert_eq!(parse_status(bad), None, "{bad}");
        }
    }

    #[test]
    fn unpacking_gives_the_bytes_only_when_the_checksum_and_size_are_right() {
        let data = b"SQLite format 3\0 and the rest".to_vec();
        assert_eq!(
            unpack(&gz(&data)[..], &sha(&data), 1 << 20),
            Ok(data.clone())
        );
        assert!(unpack(&gz(&data)[..], &sha(b"other"), 1 << 20).is_err());
        assert!(unpack(&gz(&data)[..], &sha(&data), 4).is_err());
        assert!(unpack(&data[..], &sha(&data), 1 << 20).is_err());
        assert!(unpack(&[][..], &sha(&data), 1 << 20).is_err());
    }

    fn replaced_db(path: &Path, rows: usize) -> Vec<u8> {
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch(
            "CREATE TABLE replaced(word TEXT, data BLOB, fetched TEXT, replaced TEXT, now TEXT,
                                   PRIMARY KEY(word, fetched))",
        )
        .unwrap();
        for i in 0..rows {
            c.execute(
                "INSERT INTO replaced VALUES (?1, x'00', 'dump 2024-03-29', '2026-12-01', 'ok')",
                [format!("w{i}")],
            )
            .unwrap();
        }
        drop(c);
        std::fs::read(path).unwrap()
    }

    fn history_db(path: &Path, rows: usize) -> Vec<u8> {
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch(
            "CREATE TABLE versions(word TEXT, first TEXT, last TEXT, sources TEXT, meanings TEXT);
             CREATE TABLE spellings(old TEXT, new TEXT, last_old TEXT, first_new TEXT);
             CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT);",
        )
        .unwrap();
        for i in 0..rows {
            c.execute(
                "INSERT INTO versions VALUES (?1, '2007', '2019', 'copy 2007', '[]')",
                [format!("w{i}")],
            )
            .unwrap();
        }
        drop(c);
        std::fs::read(path).unwrap()
    }

    #[test]
    fn the_status_names_the_extra_databases_when_the_server_has_them() {
        let (a, b) = ("ab".repeat(32), "cd".repeat(32));
        let with = format!(
            r#"{{"written":"x","replaced":{{"sha256":"{}","entries":6}},"history":{{"sha256":"{b}","entries":9}}}}"#,
            a.to_uppercase()
        );
        assert_eq!(parse_extra_status(&with, &REPLACED), Some(a));
        assert_eq!(parse_extra_status(&with, &HISTORY), Some(b.clone()));
        let only = format!(r#"{{"history":{{"sha256":"{b}"}}}}"#);
        assert_eq!(parse_extra_status(&only, &REPLACED), None);
        assert_eq!(parse_extra_status(&only, &HISTORY), Some(b));
        for none in [
            r#"{"written":"x"}"#,
            r#"{"history":{"entries":6}}"#,
            r#"{"history":{"sha256":"abc"}}"#,
            r#"{"history":"x"}"#,
            "",
        ] {
            assert_eq!(parse_extra_status(none, &HISTORY), None, "{none}");
        }
    }

    #[test]
    fn kept_extra_files_are_checked_and_put_in_place_beside_the_dictionary() {
        let d = temp("extra");
        let main = gtsy_bytes();
        std::fs::write(d.join("gtsy.sqlite"), &main).unwrap();
        for (x, make) in [
            (&REPLACED, replaced_db as fn(&Path, usize) -> Vec<u8>),
            (&HISTORY, history_db),
        ] {
            let first = make(&d.join("first.sqlite"), 2);
            let second = make(&d.join("second.sqlite"), 3);
            assert_eq!(extra_installed(&d, x), None);
            keep_extra(&d, x, &first, &sha(&first)).unwrap();
            assert_eq!(extra_pending(&d, x), Some(sha(&first)));
            assert_eq!(install_extra_pending(&d, x), Some(sha(&first)));
            assert_eq!(extra_installed(&d, x), Some(sha(&first)));
            assert_eq!(extra_pending(&d, x), None);

            keep_extra(&d, x, &second, &sha(&second)).unwrap();
            assert_eq!(install_extra(&d, x), Ok(sha(&second)));
            assert_eq!(std::fs::read(d.join(x.file)).unwrap(), second);
            assert!(!d.join(format!("{}.prev", x.file)).exists());
            assert_eq!(extra_installed(&d, x), Some(sha(&second)));
            assert!(install_extra(&d, x).is_err());
        }
        // Each has its own record, and the dictionary is not touched.
        assert_ne!(
            extra_installed(&d, &REPLACED),
            extra_installed(&d, &HISTORY)
        );
        assert_eq!(std::fs::read(d.join("gtsy.sqlite")).unwrap(), main);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_without_the_right_tables_is_not_kept() {
        let d = temp("extra-reject");
        let junk = b"not a database at all".to_vec();
        let crawl = gtsy_bytes();
        let replaced = replaced_db(&d.join("replaced.sqlite"), 1);
        let history = history_db(&d.join("history.sqlite"), 1);
        for (x, bad) in [
            (&REPLACED, &junk),
            (&REPLACED, &crawl),
            (&REPLACED, &history),
            (&HISTORY, &junk),
            (&HISTORY, &crawl),
            (&HISTORY, &replaced),
        ] {
            assert!(keep_extra(&d, x, bad, &sha(bad)).is_err());
            assert_eq!(extra_pending(&d, x), None);
        }
        assert!(
            !d.join("history.sqlite.new").exists() && !d.join("history.sqlite.download").exists()
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_user_agent_names_the_program_and_its_version() {
        assert_eq!(
            user_agent(),
            format!("Sozluk/{}", env!("CARGO_PKG_VERSION"))
        );
    }

    // ---- gtsy.sqlite ----------------------------------------------------------------------

    fn gtsy_bytes() -> Vec<u8> {
        std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("fixtures")
                .join("gtsy-sample.sqlite"),
        )
        .unwrap()
    }

    fn gtsy_status(digest: &str, complete: bool) -> String {
        serde_json::json!({
            "written": "2026-12-01 10:00:00",
            "gtsy": {"sha256": digest, "entries": 2, "words": 3,
                     "newest_fetch": "2026-11-30 15:30:00", "complete": complete,
                     "something_new": [1, 2]}
        })
        .to_string()
    }

    #[test]
    fn an_empty_newest_fetch_is_no_date_and_the_installed_file_then_has_none() {
        let d = temp("empty-newest");
        let digest = "ab".repeat(32);
        let status = format!(r#"{{"gtsy":{{"sha256":"{digest}","newest_fetch":""}}}}"#);
        assert_eq!(GtsySnapshot::parse(&status).unwrap().newest_fetch, None);
        std::fs::write(d.join("gtsy.sqlite"), gtsy_bytes()).unwrap();
        for record in [
            format!(r#"{{"sha256":"{digest}"}}"#),
            format!(r#"{{"sha256":"{digest}","newest_fetch":""}}"#),
        ] {
            std::fs::write(d.join("gtsy-snapshot.json"), record).unwrap();
            let snap = installed(&d).unwrap();
            assert_eq!((snap.written.as_str(), snap.sha256), ("", digest.clone()));
        }
        std::fs::write(
            d.join("gtsy-snapshot.json"),
            format!(r#"{{"sha256":"{digest}","newest_fetch":"2026-12-11 17:38:00"}}"#),
        )
        .unwrap();
        assert_eq!(installed(&d).unwrap().written, "2026-12-11 17:38:00");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_worker_names_the_dictionary_it_has_and_fails_on_a_status_without_one() {
        let d = temp("fetch-outcomes");
        let snap = Snapshot {
            written: "2026-11-30 15:30:00".into(),
            sha256: "ab".repeat(32),
        };
        let quiet = |_: Event| true;
        // No `gtsy` block (and no extras): nothing is downloaded, and the worker says why.
        assert_eq!(
            fetch(&d, &quiet, snap.clone(), "{}"),
            Err("the server publishes no dictionary".to_string())
        );
        // The published file is in place: up to date, with no download.
        let bytes = gtsy_bytes();
        let status = gtsy_status(&sha(&bytes), true);
        std::fs::write(d.join("gtsy.sqlite"), &bytes).unwrap();
        std::fs::write(
            d.join("gtsy-snapshot.json"),
            GtsySnapshot::parse(&status).unwrap().record(),
        )
        .unwrap();
        assert_eq!(
            fetch(&d, &quiet, snap.clone(), &status),
            Ok(Event::UpToDate(snap))
        );
        let _ = std::fs::remove_dir_all(d);
    }

    /// The data folder of a user with the old dictionary and its leftovers, and `replaced.sqlite`.
    fn old_folder(name: &str) -> PathBuf {
        let d = temp(name);
        for f in OLD_FILES {
            std::fs::write(d.join(f), f).unwrap();
        }
        std::fs::write(d.join("replaced.sqlite"), "replaced").unwrap();
        d
    }

    fn old_files_left(d: &Path) -> usize {
        OLD_FILES.iter().filter(|f| d.join(f).exists()).count()
    }

    /// Downloads (from memory) and installs the sample as `gtsy.sqlite`.
    fn install_gtsy(d: &Path, complete: bool) {
        let bytes = gtsy_bytes();
        let packed = gz(&bytes);
        let status = gtsy_status(&sha(&bytes), complete);
        let got = fetch_gtsy(d, &status, |_, _| true, || Ok((&packed[..], None)));
        assert_eq!(got, Ok(GtsyOutcome::Ready));
        assert_eq!(install_extra(d, &GTSY), Ok(sha(&bytes)));
    }

    #[test]
    fn the_status_has_a_gtsy_block_and_unknown_fields_in_it_do_not_matter() {
        let digest = "ab".repeat(32);
        let snap = GtsySnapshot::parse(&gtsy_status(&digest, true)).unwrap();
        assert_eq!(snap.sha256, digest);
        assert_eq!(snap.entries, Some(2));
        assert_eq!(snap.words, Some(3));
        assert_eq!(snap.newest_fetch.as_deref(), Some("2026-11-30 15:30:00"));
        assert!(snap.complete);
        assert!(
            !GtsySnapshot::parse(&gtsy_status(&digest, false))
                .unwrap()
                .complete
        );
        // No block, no checksum, a short checksum: not published.
        for none in [
            r#"{"written":"x"}"#,
            r#"{"gtsy":{"entries":1}}"#,
            r#"{"gtsy":{"sha256":"abc"}}"#,
            "",
        ] {
            assert_eq!(GtsySnapshot::parse(none), None, "{none}");
        }
        // `complete` missing is not complete.
        let bare = format!(r#"{{"gtsy":{{"sha256":"{digest}"}}}}"#);
        assert!(!GtsySnapshot::parse(&bare).unwrap().complete);
    }

    #[test]
    fn gtsy_is_downloaded_checked_and_swapped_in_without_touching_the_other_files() {
        let d = old_folder("gtsy-swap");
        let bytes = gtsy_bytes();
        let packed = gz(&bytes);
        let status = gtsy_status(&sha(&bytes), false);
        let fetches = std::cell::Cell::new(0);
        let get = || {
            fetches.set(fetches.get() + 1);
            Ok((&packed[..], Some(packed.len() as u64)))
        };
        // No block: nothing is asked.
        assert_eq!(
            fetch_gtsy(
                &d,
                "{}",
                |_, _| true,
                || -> Result<(&[u8], _), String> { panic!("must not fetch") }
            ),
            Ok(GtsyOutcome::Unpublished)
        );
        assert_eq!(
            fetch_gtsy(&d, &status, |_, _| true, get),
            Ok(GtsyOutcome::Ready)
        );
        assert_eq!(fetches.get(), 1);
        assert!(!d.join("gtsy.sqlite.download").exists());
        assert_eq!(gtsy_pending(&d).unwrap().sha256, sha(&bytes));
        // Waiting: not fetched again.
        assert_eq!(
            fetch_gtsy(
                &d,
                &status,
                |_, _| true,
                || -> Result<(&[u8], _), String> { panic!("must not fetch") }
            ),
            Ok(GtsyOutcome::Ready)
        );
        assert_eq!(install_extra(&d, &GTSY), Ok(sha(&bytes)));
        assert_eq!(std::fs::read(d.join("gtsy.sqlite")).unwrap(), bytes);
        let snap = gtsy_installed(&d).unwrap();
        assert!(!snap.complete);
        assert_eq!(snap.words, Some(3));
        // Installed: current, and a status that says more only rewrites its record.
        let more = gtsy_status(&sha(&bytes), true);
        assert_eq!(
            fetch_gtsy(
                &d,
                &more,
                |_, _| true,
                || -> Result<(&[u8], _), String> { panic!("must not fetch") }
            ),
            Ok(GtsyOutcome::Current)
        );
        assert!(gtsy_installed(&d).unwrap().complete);
        // The old dictionary and the others were never touched.
        assert_eq!(old_files_left(&d), OLD_FILES.len());
        assert_eq!(
            std::fs::read_to_string(d.join("replaced.sqlite")).unwrap(),
            "replaced"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_bad_gtsy_download_fails_alone() {
        let d = old_folder("gtsy-bad");
        install_gtsy(&d, false);
        let before = std::fs::read(d.join("gtsy.sqlite")).unwrap();
        let other = b"SQLite format 3 but not ours".to_vec();
        // The published checksum is another file's; the file is not a database; not gzip.
        let junk = gtsy_status(&sha(&other), false);
        for body in [gz(&gtsy_bytes()), gz(&other), other.clone()] {
            assert!(fetch_gtsy(&d, &junk, |_, _| true, || Ok((&body[..], None))).is_err());
        }
        let broken = gtsy_status(&sha(&gtsy_bytes()[..100]), false);
        let short = gz(&gtsy_bytes()[..100]);
        assert!(fetch_gtsy(&d, &broken, |_, _| true, || Ok((&short[..], None))).is_err());
        // A failed request is a failure too.
        assert!(
            fetch_gtsy(
                &d,
                &junk,
                |_, _| true,
                || -> Result<(&[u8], _), String> { Err("HTTP 429".into()) }
            )
            .is_err()
        );
        assert!(!d.join("gtsy.sqlite.download").exists() && !d.join("gtsy.sqlite.new").exists());
        assert_eq!(std::fs::read(d.join("gtsy.sqlite")).unwrap(), before);
        assert_eq!(old_files_left(&d), OLD_FILES.len());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn what_is_left_of_the_old_dictionary_goes_at_start_whatever_else_is_there() {
        // A 0.10.0 folder that never saw `gtsy.complete`: no new file at all, the old one and
        // its leftovers, the old endpoint's answers in the cache.
        let d = old_folder("remove-old");
        std::fs::write(d.join("gts.sqlite.download"), "partial").unwrap();
        let cache = d.join("live-cache.sqlite");
        let c = rusqlite::Connection::open(&cache).unwrap();
        c.execute_batch(
            "CREATE TABLE gts(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT);
             CREATE TABLE gtsy(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT);
             INSERT INTO gts VALUES ('eski', 'ok', '[]', 'x');
             INSERT INTO gtsy VALUES ('yeni', 'notfound', NULL, 'x');",
        )
        .unwrap();
        drop(c);
        assert!(remove_old(&d));
        assert_eq!(old_files_left(&d), 0);
        let c = rusqlite::Connection::open(&cache).unwrap();
        let tables: Vec<String> = c
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(tables, ["gtsy"]);
        let kept: i64 = c
            .query_row("SELECT COUNT(*) FROM gtsy", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1);
        drop(c);
        // `replaced.sqlite` stays; the partial is the start-up sweep's, as it may be in use.
        assert_eq!(
            std::fs::read_to_string(d.join("replaced.sqlite")).unwrap(),
            "replaced"
        );
        assert!(d.join("gts.sqlite.download").exists());
        // Again: nothing left to do, and no cache is made where there was none.
        assert!(!remove_old(&d));
        let empty = temp("remove-old-empty");
        assert!(!remove_old(&empty));
        assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
        // With the new dictionary in place, it stays.
        let with = old_folder("remove-old-gtsy");
        install_gtsy(&with, false);
        assert!(remove_old(&with));
        assert_eq!(old_files_left(&with), 0);
        assert_eq!(
            std::fs::read(with.join("gtsy.sqlite")).unwrap(),
            gtsy_bytes()
        );
        for dir in [d, empty, with] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn the_old_answers_wait_for_no_lock_and_a_cache_without_them_is_left_alone() {
        let d = temp("old-answers");
        let cache = d.join("live-cache.sqlite");
        let tables = |c: &rusqlite::Connection| -> Vec<String> {
            c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        let c = rusqlite::Connection::open(&cache).unwrap();
        c.execute_batch(
            "CREATE TABLE gts(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT);
             CREATE TABLE gtsy(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT);",
        )
        .unwrap();
        // Another Sözlük is writing the cache: the start does not wait for it, and drops the
        // table at a later start.
        c.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let t = Instant::now();
        drop_old_answers(&cache);
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
        c.execute_batch("COMMIT").unwrap();
        assert_eq!(tables(&c), ["gts", "gtsy"]);
        drop_old_answers(&cache);
        assert_eq!(tables(&c), ["gtsy"]);
        // Without the table, the cache is only read, even when another process writes it.
        c.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let t = Instant::now();
        drop_old_answers(&cache);
        assert!(t.elapsed() < Duration::from_secs(1));
        c.execute_batch("COMMIT").unwrap();
        // A cache that is not a database is left as it was.
        let junk = d.join("junk.sqlite");
        std::fs::write(&junk, "not a database").unwrap();
        drop_old_answers(&junk);
        assert_eq!(std::fs::read_to_string(&junk).unwrap(), "not a database");
        drop(c);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_worker_reports_the_dictionary_by_gtsy_alone() {
        let d = old_folder("worker");
        let bytes = gtsy_bytes();
        let status = gtsy_status(&sha(&bytes), true);
        let snap = parse_status(&status).unwrap();
        // A checked file waiting: ready to be put in place (nothing is downloaded).
        let packed = gz(&bytes);
        fetch_gtsy(&d, &status, |_, _| true, || Ok((&packed[..], None))).unwrap();
        assert_eq!(
            fetch(&d, &|_| true, snap.clone(), &status),
            Ok(Event::Ready(snap.clone()))
        );
        // In place: up to date, whatever the old file's fields say.
        assert_eq!(install_extra(&d, &GTSY), Ok(sha(&bytes)));
        assert_eq!(
            fetch(&d, &|_| true, snap.clone(), &status),
            Ok(Event::UpToDate(snap))
        );
        // The old files are not the worker's any more.
        assert_eq!(old_files_left(&d), OLD_FILES.len());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_store_never_opens_the_old_file() {
        use crate::dict::{Lookup, Store};
        let d = old_folder("store-no-old");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("fixtures")
                .join("gts-sample.sqlite"),
            d.join("gts.sqlite"),
        )
        .unwrap();
        // Not complete yet, and the old file has `ev`: still not read.
        install_gtsy(&d, false);
        let store = Store::open(Some(&d));
        assert!(matches!(store.lookup("ev"), Lookup::Missing));
        assert!(matches!(store.lookup("kalem"), Lookup::Found(_)));
        drop(store);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_complete_gtsy_that_no_longer_reads_is_fetched_again() {
        // Fix 1: the record matching the status is not enough when the file is damaged.
        let d = old_folder("gtsy-damaged");
        install_gtsy(&d, true);
        let bytes = gtsy_bytes();
        let status = gtsy_status(&sha(&bytes), true);
        let none = || -> Result<(&[u8], Option<u64>), String> { panic!("must not fetch") };
        assert_eq!(
            fetch_gtsy(&d, &status, |_, _| true, none),
            Ok(GtsyOutcome::Current)
        );
        std::fs::write(d.join("gtsy.sqlite"), b"damaged").unwrap();
        let packed = gz(&bytes);
        let asked = std::cell::Cell::new(false);
        let got = fetch_gtsy(
            &d,
            &status,
            |_, _| true,
            || {
                asked.set(true);
                Ok((&packed[..], None))
            },
        );
        assert!(asked.get(), "the damaged file was reported as current");
        assert_eq!(got, Ok(GtsyOutcome::Ready));
        assert_eq!(install_extra(&d, &GTSY), Ok(sha(&bytes)));
        assert!(check_gtsy_light(&d.join("gtsy.sqlite")).is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_gtsy_download_says_why_and_is_not_repeated_in_full() {
        // Fix 5: the error is returned (the worker sends it to the card), and the same
        // published file is not downloaded again in this run.
        let d = temp("gtsy-error");
        let wrong = b"the published checksum is of another file".to_vec();
        let status = gtsy_status(&sha(&wrong), false);
        let bytes = gtsy_bytes();
        let packed = gz(&bytes);
        let n = std::cell::Cell::new(0);
        let get = || {
            n.set(n.get() + 1);
            Ok((&packed[..], None))
        };
        let why = fetch_gtsy(&d, &status, |_, _| true, get).unwrap_err();
        assert!(why.contains("checksum"), "{why}");
        assert_eq!(n.get(), 1);
        let again = fetch_gtsy(&d, &status, |_, _| true, get);
        assert_eq!(again, Err(why));
        assert_eq!(n.get(), 1, "a second full download of the same file");
        // A request that fails (HTTP 404) says so too.
        let other = gtsy_status(&sha(b"never served"), false);
        let why = fetch_gtsy(
            &d,
            &other,
            |_, _| true,
            || -> Result<(&[u8], _), String> { Err("HTTP 404".into()) },
        )
        .unwrap_err();
        assert_eq!(why, "HTTP 404");
        // The cap is below the generic one and above the real file (about 180 MiB unpacked).
        assert!((200 << 20..=MAX_UNPACKED).contains(&MAX_GTSY));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A body that gives `good` and then fails the way a dropped connection does.
    struct Dropped<'a>(&'a [u8]);

    impl Read for Dropped<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionReset,
                    "connection reset by peer",
                ));
            }
            let n = buf.len().min(self.0.len()).min(4096);
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    #[test]
    fn only_a_bad_file_is_not_asked_for_again_a_broken_connection_is() {
        let d = temp("gtsy-retry");
        let bytes = gtsy_bytes();
        let packed = gz(&bytes);
        let status = gtsy_status(&sha(&bytes), false);
        let n = std::cell::Cell::new(0);
        // The connection drops halfway: worded as such, and the next check downloads again.
        let half = &packed[..packed.len() / 2];
        let why = fetch_gtsy(
            &d,
            &status,
            |_, _| true,
            || {
                n.set(n.get() + 1);
                Ok((Dropped(half), None))
            },
        )
        .unwrap_err();
        assert!(why.contains("broke off"), "{why}");
        assert!(!why.contains("gzip"), "{why}");
        // A stream cut short without an error from the connection: not latched either.
        let why = fetch_gtsy(
            &d,
            &status,
            |_, _| true,
            || {
                n.set(n.get() + 1);
                Ok((half, None))
            },
        )
        .unwrap_err();
        assert!(why.contains("ended early"), "{why}");
        // Then it comes through.
        let got = fetch_gtsy(
            &d,
            &status,
            |_, _| true,
            || {
                n.set(n.get() + 1);
                Ok((&packed[..], None))
            },
        );
        assert_eq!(got, Ok(GtsyOutcome::Ready));
        assert_eq!(n.get(), 3);
        // Not gzip at all: a bad file, worded so, and latched.
        let other = b"not gzip".to_vec();
        let junk = gtsy_status(&sha(&other), false);
        let why = fetch_gtsy(&d, &junk, |_, _| true, || Ok((&other[..], None))).unwrap_err();
        assert!(why.contains("not a valid gzip"), "{why}");
        let again = fetch_gtsy(
            &d,
            &junk,
            |_, _| true,
            || -> Result<(&[u8], _), String> { panic!("a bad file is fetched again") },
        );
        assert_eq!(again, Err(why));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_disk_error_is_not_taken_for_a_bad_file() {
        let d = temp("gtsy-disk");
        let bytes = gtsy_bytes();
        let packed = gz(&bytes);
        // The partial's place is taken by a folder: the file cannot be written.
        std::fs::create_dir_all(GTSY.path(&d, ".download")).unwrap();
        let status = gtsy_status(&sha(&bytes), false);
        let why = fetch_gtsy(&d, &status, |_, _| true, || Ok((&packed[..], None))).unwrap_err();
        assert!(why.contains("could not be written"), "{why}");
        std::fs::remove_dir_all(GTSY.path(&d, ".download")).unwrap();
        let got = fetch_gtsy(&d, &status, |_, _| true, || Ok((&packed[..], None)));
        assert_eq!(got, Ok(GtsyOutcome::Ready));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_download_stops_at_its_deadline_and_when_nobody_wants_it() {
        let data = vec![7u8; 1 << 16];
        let mut late = Counting::new(&data[..], |_| true);
        late.deadline = Instant::now() - Duration::from_secs(1);
        let e = late.read(&mut [0; 16]).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
        let mut closed = Counting::new(&data[..], |_| false);
        assert_eq!(closed.read(&mut [0; 16]).unwrap_err().to_string(), GIVEN_UP);
        let mut counted = Counting::new(&data[..], |_| true);
        let mut out = Vec::new();
        counted.read_to_end(&mut out).unwrap();
        assert_eq!(counted.read, data.len() as u64);
        // In memory too: a small database's download stops when the window is gone.
        let packed = gz(&data);
        let why = unpack(Counting::new(&packed[..], |_| false), &sha(&data), 1 << 20);
        assert_eq!(why, Err(GIVEN_UP.to_string()));
        assert!(
            unpack(&b"plain"[..], &sha(b"plain"), 1 << 20)
                .unwrap_err()
                .contains("not a valid gzip")
        );
        // A whole download has room for the largest file at a slow line; no redirect is
        // followed (the server answers each file itself).
        assert!(FILE_DEADLINE >= Duration::from_secs((30 << 20) / (20 << 10)));
    }

    #[test]
    fn sidecar_records_are_written_whole() {
        // write_atomic leaves no `.tmp` beside a record, and the record reads back.
        let d = temp("records");
        let bytes = replaced_db(&d.join("r.sqlite"), 1);
        keep_extra(&d, &REPLACED, &bytes, &sha(&bytes)).unwrap();
        install_extra(&d, &REPLACED).unwrap();
        assert_eq!(extra_installed(&d, &REPLACED), Some(sha(&bytes)));
        let leftovers = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_card_names_the_dictionary_by_its_newest_fetch() {
        let d = temp("installed");
        assert_eq!(installed(&d), None);
        // An old file and its record are not the dictionary.
        std::fs::write(d.join("gts.sqlite"), b"x").unwrap();
        std::fs::write(
            d.join("gts-snapshot.json"),
            format!(r#"{{"written":"old","sha256":"{}"}}"#, "ab".repeat(32)),
        )
        .unwrap();
        assert_eq!(installed(&d), None);
        install_gtsy(&d, true);
        let snap = installed(&d).unwrap();
        assert_eq!(snap.written, "2026-11-30 15:30:00");
        assert_eq!(snap.sha256, sha(&gtsy_bytes()));
        std::fs::remove_dir_all(d).unwrap();
    }
}
