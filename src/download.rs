//! The offline dictionary: the full entries as one SQLite file (`gts.sqlite`), published by the
//! crawl's server and kept current there. This module asks the server what its newest snapshot
//! is, downloads it, checks it and puts it in the app's data folder, keeping the file before it
//! as `gts.sqlite.prev`.
//!
//! The work is split so that nothing blocks the window and no open file is replaced: [`run`] is
//! the worker (it asks, downloads and checks, and leaves a checked file as `gts.sqlite.new`), and
//! [`install`] puts that file in place. The caller closes its own connection to `gts.sqlite`
//! first, because Windows does not rename a file SQLite holds open. A checked file that could not
//! be put in place waits as `gts.sqlite.new` and [`install_pending`] puts it in place at the next
//! start, before the database is opened.
//!
//! The server also publishes two smaller databases, fetched after the main dictionary in the same
//! worker: [`REPLACED`], the entries TDK replaced or removed since the crawl began, and [`HISTORY`],
//! the archive of how entries read in earlier years (built by `tools/build-history.py`). Whatever
//! goes wrong with either never fails or holds up the main dictionary.
//! The opt-in [`OZEL`] snapshot is staged separately, after those three, with streaming unpacking.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

/// The crawl's server (through a Cloudflare tunnel): `status.json`, `gts.sqlite.gz` and
/// `replaced.sqlite.gz` and `history.sqlite.gz`.
pub const BASE: &str = "https://sozluk.kweb.ovh";
/// The most an unpacked snapshot may be: a broken or hostile file stops here, not at a full disk.
const MAX_UNPACKED: u64 = 1 << 30;
/// The most an unpacked replaced-entries or history database may be (the archive is about 25 MB).
const MAX_EXTRA: u64 = 256 << 20;

/// Every request carries the program's own name; the server answers nothing else.
pub fn user_agent() -> String {
    format!("Sozluk/{}", env!("CARGO_PKG_VERSION"))
}

/// One published snapshot: when it was written and the SHA-256 of the unpacked database.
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
    /// Downloaded and checked: `gts.sqlite.new` waits for [`install`].
    Ready(Snapshot),
    Failed(String),
}

/// Reads a `status.json`. `None` unless it has a `written` text and a 64-digit hex `sha256`.
pub fn parse_status(json: &str) -> Option<Snapshot> {
    let v: Value = serde_json::from_str(json).ok()?;
    let sha256 = v.get("sha256")?.as_str()?.trim().to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let written = v.get("written")?.as_str()?.to_string();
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

fn record(snap: &Snapshot) -> String {
    serde_json::json!({ "written": snap.written, "sha256": snap.sha256 }).to_string()
}

fn read_record(path: &Path) -> Option<Snapshot> {
    parse_status(&std::fs::read_to_string(path).ok()?)
}

fn paths(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    (
        dir.join("gts.sqlite"),
        dir.join("gts.sqlite.new"),
        dir.join("gts.sqlite.prev"),
    )
}

/// The snapshot in place, as recorded when it was installed (`gts-snapshot.json`).
pub fn installed(dir: &Path) -> Option<Snapshot> {
    dir.join("gts.sqlite")
        .is_file()
        .then(|| read_record(&dir.join("gts-snapshot.json")))?
}

/// A checked snapshot waiting as `gts.sqlite.new`, if there is one.
pub fn pending(dir: &Path) -> Option<Snapshot> {
    let (_, new, _) = paths(dir);
    new.is_file()
        .then(|| read_record(&dir.join("gts.sqlite.new.json")))?
}

/// Puts the waiting `gts.sqlite.new` in place: `gts.sqlite` becomes `gts.sqlite.prev` (the one
/// before is deleted) and the new file `gts.sqlite`. If the second step fails, the first is
/// undone. Nothing may hold `gts.sqlite` open.
pub fn install(dir: &Path) -> Result<Snapshot, String> {
    let snap = pending(dir).ok_or("no downloaded dictionary is waiting")?;
    let (db, new, prev) = paths(dir);
    if db.exists() {
        // `rename` replaces the old `.prev`, so a failed swap keeps it.
        std::fs::rename(&db, &prev).map_err(|e| e.to_string())?;
    }
    if let Err(e) = std::fs::rename(&new, &db) {
        if prev.exists() && !db.exists() {
            let _ = std::fs::rename(&prev, &db);
        }
        return Err(e.to_string());
    }
    let _ = std::fs::write(dir.join("gts-snapshot.json"), record(&snap));
    let _ = std::fs::remove_file(dir.join("gts.sqlite.new.json"));
    Ok(snap)
}

/// [`install`] for a file left waiting by an earlier run; call before opening the database.
pub fn install_pending(dir: &Path) -> Option<Snapshot> {
    pending(dir).and_then(|_| install(dir).ok())
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(&user_agent())
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .build()
}

fn status_of(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
        e => e.to_string(),
    }
}

/// Asks the server for its newest snapshot (blocking); gives the whole `status.json` too.
fn remote() -> Result<(Snapshot, String), String> {
    let body = agent()
        .get(&format!("{BASE}/status.json"))
        .call()
        .map_err(status_of)?
        .into_string()
        .map_err(|e| e.to_string())?;
    let snap =
        parse_status(&body).ok_or_else(|| "the server's status is not readable".to_string())?;
    Ok((snap, body))
}

/// Counts the bytes read through it.
struct Counting<R, F> {
    inner: R,
    read: u64,
    tell: F,
}

impl<R: Read, F: FnMut(u64)> Read for Counting<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        (self.tell)(self.read);
        Ok(n)
    }
}

/// Unpacks a gzip'd database from `gz` and checks that its SHA-256 is `sha256`. Gives the
/// database's bytes, or why not: not gzip, larger than `max`, or another checksum.
pub fn unpack(gz: impl Read, sha256: &str, max: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(gz)
        .take(max + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("not a gzip'd file: {e}"))?;
    if out.len() as u64 > max {
        return Err("the file is larger than a dictionary can be".into());
    }
    if mdshared_app::update::sha256_hex(&out) != sha256 {
        return Err("the file's checksum is not the one published".into());
    }
    Ok(out)
}

/// Whether the file at `path` is a crawl database SQLite can read: `quick_check` passes and its
/// `gts` table has found entries.
pub fn check_db(path: &Path) -> Result<(), String> {
    use rusqlite::{Connection, OpenFlags};
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    let ok: String = c
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if ok != "ok" {
        return Err(format!("the database is damaged ({ok})"));
    }
    let found: i64 = c
        .query_row("SELECT COUNT(*) FROM gts WHERE status = 'ok'", [], |r| {
            r.get(0)
        })
        .map_err(|e| e.to_string())?;
    if found == 0 {
        return Err("the database has no entries".into());
    }
    Ok(())
}

/// Keeps `bytes` (a checked database) as `gts.sqlite.new` beside a record of `snap`, written
/// under another name and renamed, so a half-written file is never taken for a finished one.
pub fn keep(dir: &Path, bytes: &[u8], snap: &Snapshot) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (_, new, _) = paths(dir);
    let part = dir.join("gts.sqlite.download");
    std::fs::write(&part, bytes).map_err(|e| e.to_string())?;
    if let Err(e) = check_db(&part) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &new).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("gts.sqlite.new.json"), record(snap)).map_err(|e| e.to_string())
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
    // The main result is kept while the extras are tried: a failed dictionary download does not
    // stop the small databases (and theirs never touches it).
    let event = fetch_main(dir, send, snap);
    for x in [&REPLACED, &HISTORY] {
        if let Some(sha256) = parse_extra_status(status, x) {
            // Whatever goes wrong here, the dictionary is as good as it was.
            let _ = fetch_extra(dir, x, &sha256);
        }
    }
    event
}

fn fetch_main(dir: &Path, send: &dyn Fn(Event) -> bool, snap: Snapshot) -> Result<Event, String> {
    if installed(dir).as_ref() == Some(&snap) {
        return Ok(Event::UpToDate(snap));
    }
    if pending(dir).as_ref() == Some(&snap) {
        return Ok(Event::Ready(snap));
    }
    let resp = agent()
        .get(&format!("{BASE}/gts.sqlite.gz"))
        .call()
        .map_err(status_of)?;
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());
    let mut told = 0u64;
    let counting = Counting {
        inner: resp.into_reader(),
        read: 0,
        tell: |n: u64| {
            // A report every half megabyte is plenty for a progress bar.
            if n >= told + (1 << 19) {
                told = n;
                send(Event::Progress(n, total));
            }
        },
    };
    let bytes = unpack(counting, &snap.sha256, MAX_UNPACKED)?;
    keep(dir, &bytes, &snap)?;
    Ok(Event::Ready(snap))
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
    std::fs::write(x.path(dir, ".new.json"), extra_record(sha256)).map_err(|e| e.to_string())
}

/// Puts the waiting `<file>.new` in place. Nothing may hold the file open.
pub fn install_extra(dir: &Path, x: &Extra) -> Result<String, String> {
    let sha256 = extra_pending(dir, x).ok_or("no downloaded file is waiting")?;
    let record = std::fs::read(x.path(dir, ".new.json")).map_err(|e| e.to_string())?;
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
    let _ = std::fs::write(dir.join(format!("{}-snapshot.json", x.stem)), record);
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
    let resp = agent()
        .get(&format!("{BASE}/{}.gz", x.file))
        .call()
        .map_err(status_of)?;
    let bytes = unpack(resp.into_reader(), sha256, MAX_EXTRA)?;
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

/// Called once before opening the snapshot, even when the dictionaries are switched off.
pub fn clean_ozel_startup(dir: &Path) {
    let _ = remove_if_present(&OZEL.path(dir, ".download"));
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
            fetch_ozel(
                dir,
                &status,
                &allowed,
                |progress| {
                    send(progress);
                },
                || {
                    let response = agent()
                        .get(&format!("{BASE}/{}.gz", OZEL.file))
                        .call()
                        .map_err(status_of)?;
                    let len = response
                        .header("Content-Length")
                        .and_then(|v| v.parse().ok());
                    Ok((response.into_reader(), len))
                },
            )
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
    tell: impl Fn(OzelEvent),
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
    tell(OzelEvent::Progress(0, total));
    let gz = Counting {
        inner: gz,
        read: 0,
        tell: |n| {
            if n >= told + (1 << 19) {
                told = n;
                tell(OzelEvent::Progress(n, total));
            }
        },
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = OZEL.path(dir, ".download");
    let result = stream_ozel(gz, &part, &snap.sha256, MAX_OZEL, allowed).and_then(|complete| {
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

/// Returns false for cancellation, separately from I/O or validation failures.
fn stream_ozel(
    gz: impl Read,
    path: &Path,
    hex: &str,
    max: u64,
    allowed: &dyn Fn() -> bool,
) -> Result<bool, String> {
    use std::io::{BufWriter, Write};
    let mut out = BufWriter::new(std::fs::File::create(path).map_err(|e| e.to_string())?);
    let mut gz = flate2::read::MultiGzDecoder::new(gz);
    let mut hash = mdshared_app::update::Sha256::new();
    let mut buf = [0; 64 * 1024];
    let mut size = 0;
    while allowed() {
        let n = gz
            .read(&mut buf)
            .map_err(|e| format!("not a gzip'd file: {e}"))?;
        if n == 0 {
            let computed = hash
                .finish()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            if computed != hex {
                return Err("the file's checksum is not the one published".into());
            }
            return out
                .into_inner()
                .map_err(|e| e.to_string())?
                .sync_all()
                .map(|()| true)
                .map_err(|e| e.to_string());
        }
        size += n as u64;
        if size > max {
            return Err("the file is larger than a dictionary can be".into());
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    Ok(false)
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

    #[test]
    fn ozel_startup_cleans_partials_but_keeps_a_lone_previous_file() {
        let dir = temp("ozel-startup");
        let path = |suffix| OZEL.path(&dir, suffix);
        let write = |suffix| std::fs::write(path(suffix), b"fixture").unwrap();
        for suffix in [".download", ".prev", ".new", ".new.json"] {
            write(suffix);
        }
        clean_ozel_startup(&dir);
        assert!(!path(".download").exists());
        assert!(path(".prev").exists());
        write("");
        write(".download");
        clean_ozel_startup(&dir);
        assert!(!path(".download").exists());
        assert!(!path(".prev").exists());
        for suffix in ["", ".new", ".new.json"] {
            assert!(path(suffix).exists());
        }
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
                |_| {},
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
            stream_ozel(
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
            stream_ozel(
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

    fn crawl_db(path: &Path, words: &[&str]) -> Vec<u8> {
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch(
            "CREATE TABLE gts(word TEXT PRIMARY KEY, status TEXT, data BLOB, fetched TEXT)",
        )
        .unwrap();
        for w in words {
            c.execute("INSERT INTO gts VALUES (?1, 'ok', x'00', 'dump')", [w])
                .unwrap();
        }
        drop(c);
        std::fs::read(path).unwrap()
    }

    #[test]
    fn a_status_needs_a_written_time_and_a_full_hex_checksum() {
        let good = format!(
            r#"{{"written":"2026-11-28 04:35:54","sha256":"{}","counts":{{}}}}"#,
            "AB".repeat(32)
        );
        assert_eq!(
            parse_status(&good),
            Some(Snapshot {
                written: "2026-11-28 04:35:54".into(),
                sha256: "ab".repeat(32)
            })
        );
        for bad in [
            "",
            "[]",
            r#"{"written":"x"}"#,
            r#"{"written":"x","sha256":"abc"}"#,
            &format!(r#"{{"written":"x","sha256":"{}"}}"#, "zz".repeat(32)),
            &format!(r#"{{"sha256":"{}"}}"#, "ab".repeat(32)),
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

    #[test]
    fn a_kept_download_is_checked_installed_and_the_old_file_kept_once() {
        let d = temp("install");
        let first = crawl_db(&d.join("first.sqlite"), &["ev"]);
        let second = crawl_db(&d.join("second.sqlite"), &["ev", "kitap"]);
        let s1 = Snapshot {
            written: "1".into(),
            sha256: sha(&first),
        };
        let s2 = Snapshot {
            written: "2".into(),
            sha256: sha(&second),
        };

        assert_eq!(installed(&d), None);
        keep(&d, &first, &s1).unwrap();
        assert_eq!(pending(&d), Some(s1.clone()));
        assert_eq!(install(&d), Ok(s1.clone()));
        assert_eq!(installed(&d), Some(s1.clone()));
        assert_eq!(pending(&d), None);
        assert!(!d.join("gts.sqlite.prev").exists());

        keep(&d, &second, &s2).unwrap();
        assert_eq!(install_pending(&d), Some(s2.clone()));
        assert_eq!(std::fs::read(d.join("gts.sqlite")).unwrap(), second);
        assert_eq!(std::fs::read(d.join("gts.sqlite.prev")).unwrap(), first);
        assert_eq!(installed(&d), Some(s2));
        assert_eq!(
            install(&d),
            Err("no downloaded dictionary is waiting".into())
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_that_is_not_a_crawl_database_is_not_kept() {
        let d = temp("reject");
        let junk = b"not a database at all".to_vec();
        let s = Snapshot {
            written: "1".into(),
            sha256: sha(&junk),
        };
        assert!(keep(&d, &junk, &s).is_err());
        let empty = crawl_db(&d.join("empty.sqlite"), &[]);
        assert!(
            keep(
                &d,
                &empty,
                &Snapshot {
                    written: "1".into(),
                    sha256: sha(&empty)
                }
            )
            .is_err()
        );
        assert_eq!(pending(&d), None);
        assert!(!d.join("gts.sqlite.new").exists() && !d.join("gts.sqlite.download").exists());
        let _ = std::fs::remove_dir_all(&d);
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
        let main = crawl_db(&d.join("gts.sqlite"), &["ev"]);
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
        assert_eq!(std::fs::read(d.join("gts.sqlite")).unwrap(), main);
        assert_eq!(installed(&d), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_without_the_right_tables_is_not_kept() {
        let d = temp("extra-reject");
        let junk = b"not a database at all".to_vec();
        let crawl = crawl_db(&d.join("crawl.sqlite"), &["ev"]);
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
}
